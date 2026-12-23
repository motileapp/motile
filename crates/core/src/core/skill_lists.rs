//! The skills of the servers' projects that the composers offer: at once as this device last heard
//! them, even from before a restart, while the server is asked for them again behind the answer.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use motile_protocol::wire::{AccountSkills, Message, Request, bot_of_project};
use serde_json::Value;

use super::{Core, Input, error_text, unexpected};
use crate::api::Event;

/// The first protocol whose servers list the skills of their projects.
const SKILLS_PROTOCOL: u32 = 28;
/// How long the skills a server listed are offered before it is asked again behind them.
const SKILLS_FRESH: Duration = Duration::from_secs(1);

type Answer = Box<dyn FnOnce(&[Vec<AccountSkills>]) -> Value + Send>;

/// A project's skills asked of its server: the server, the project, and the account they are
/// waited for, or without one every account.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Asked {
    server_id: String,
    project_id: String,
    account: Option<String>,
}

/// A command that waits for skills this device never heard.
struct Waiting {
    id: u64,
    server_id: String,
    projects: Vec<String>,
    account: Option<String>,
    missing: HashSet<String>,
    answer: Answer,
}

#[derive(Default)]
pub(super) struct SkillLists {
    /// What each server last listed of each project, read from the cache once it is wanted.
    lists: HashMap<(String, String), Option<Vec<AccountSkills>>>,
    asked_at: HashMap<(String, String), Instant>,
    /// What the servers are being asked for, and whether they sent newer skills meanwhile.
    asking: HashMap<Asked, bool>,
    waiting: Vec<Waiting>,
}

fn has(list: Option<&Vec<AccountSkills>>, account: Option<&str>) -> bool {
    list.is_some_and(|list| account.is_none_or(|account| list.iter().any(|listed| listed.account == account)))
}

/// `list` with the accounts `answered` has as they are there.
fn merged(mut list: Vec<AccountSkills>, answered: Vec<AccountSkills>) -> Vec<AccountSkills> {
    for skills in answered {
        match list.iter_mut().find(|listed| listed.account == skills.account) {
            Some(listed) => *listed = skills,
            None => list.push(skills),
        }
    }
    list
}

impl Core {
    /// Answers with what `answer` makes of the skills listed for each of `projects`, as they were
    /// last heard, and asks the server again behind the answer. Only skills never heard are waited
    /// for: those of `account`, or without one a project's at all. A server too old to list them
    /// has none, as has a bot's chat on a server too old to list a bot's.
    pub(super) fn answer_with_listings(
        &mut self,
        id: u64,
        server_id: String,
        projects: Vec<String>,
        account: Option<String>,
        answer: impl FnOnce(&[Vec<AccountSkills>]) -> Value + Send + 'static,
    ) {
        let server = self.servers.iter().find(|server| server.device.public_key == server_id);
        let protocol = server.and_then(|server| server.info.as_ref()).map_or(0, |info| info.protocol);
        let link = self.link(&server_id);
        if link.is_ok() && protocol < SKILLS_PROTOCOL {
            return self.reply(id, Ok(answer(&vec![Vec::new(); projects.len()])));
        }
        let mut missing = HashSet::new();
        for project_id in &projects {
            let known = has(self.skill_list(&server_id, project_id), account.as_deref());
            let asked_at = self.skills.asked_at.get(&(server_id.clone(), project_id.clone()));
            if !known || asked_at.is_none_or(|at| at.elapsed() >= SKILLS_FRESH) {
                self.ask_skills(&server_id, project_id, account.clone());
            }
            if !known {
                missing.insert(project_id.clone());
            }
        }
        let waiting = Waiting { id, server_id, projects, account, missing, answer: Box::new(answer) };
        match link {
            _ if waiting.missing.is_empty() => self.answer_waiting(waiting),
            Ok(_) => self.skills.waiting.push(waiting),
            Err(error) => self.reply(id, Err(error)),
        }
    }

    /// Asks the server for the project's skills, unless it is being asked for them already.
    pub(super) fn ask_skills(&mut self, server_id: &str, project_id: &str, account: Option<String>) {
        let Ok(link) = self.link(server_id) else { return };
        let asked = Asked { server_id: server_id.to_string(), project_id: project_id.to_string(), account };
        if self.skills.asking.contains_key(&asked) {
            return;
        }
        self.skills.asking.insert(asked.clone(), false);
        self.skills.asked_at.insert((asked.server_id.clone(), asked.project_id.clone()), Instant::now());
        let inputs = self.inputs.clone();
        tokio::spawn(async move {
            let request = Request::Skills { project_id: asked.project_id.clone(), account: asked.account.clone() };
            let result = match link.request(&request).await {
                Ok(Message::Skills { accounts }) => Ok(accounts),
                Ok(other) => Err(unexpected(&other)),
                Err(error) => Err(error_text(error)),
            };
            let _ = inputs.send(Input::SkillsListed { asked, result });
        });
    }

    /// The server answered what it was `asked`, or couldn't.
    pub(super) fn skills_listed(&mut self, asked: Asked, result: Result<Vec<AccountSkills>, String>) {
        let overtaken = self.skills.asking.remove(&asked).unwrap_or_default();
        let Asked { server_id, project_id, account } = asked;
        let error = match result {
            Ok(_) if overtaken => None,
            // An answer that waited for one account may lack others.
            Ok(accounts) if account.is_some() => {
                let known = self.skill_list(&server_id, &project_id).cloned().unwrap_or_default();
                self.keep_skills(&server_id, &project_id, merged(known, accounts));
                None
            }
            Ok(accounts) => {
                self.keep_skills(&server_id, &project_id, accounts);
                None
            }
            Err(error) => Some(error),
        };
        // The server had its say about that account: without skills listed for it, it has none.
        for mut waiting in self.take_waiting(&server_id, &project_id, |waiting| waiting.account == account) {
            match &error {
                Some(error) if bot_of_project(&project_id).is_none() => self.reply(waiting.id, Err(error.clone())),
                _ => {
                    waiting.missing.remove(&project_id);
                    self.answer_or_wait(waiting);
                }
            }
        }
    }

    /// The server sent the project's skills as they are now, once they changed.
    pub(super) fn skills_sent(&mut self, server_id: &str, project_id: &str, accounts: Vec<AccountSkills>) {
        for (asked, overtaken) in &mut self.skills.asking {
            *overtaken |= asked.server_id == server_id && asked.project_id == project_id;
        }
        self.keep_skills(server_id, project_id, accounts);
    }

    /// Keeps what the server lists of the project, tells the client when it changed, and answers
    /// what waited for it.
    fn keep_skills(&mut self, server_id: &str, project_id: &str, accounts: Vec<AccountSkills>) {
        if !self.servers.iter().any(|server| server.device.public_key == server_id) {
            return;
        }
        let before = self.skill_list(server_id, project_id).cloned();
        if before.as_ref() == Some(&accounts) {
            return;
        }
        self.cache.set_skills(server_id, project_id, &accounts);
        self.skills.lists.insert((server_id.to_string(), project_id.to_string()), Some(accounts.clone()));
        if before.is_some() {
            self.emit(Event::SkillsChanged { server_id: server_id.to_string(), project_id: project_id.to_string() });
        }
        let heard = |waiting: &Waiting| has(Some(&accounts), waiting.account.as_deref());
        for mut waiting in self.take_waiting(server_id, project_id, heard) {
            waiting.missing.remove(project_id);
            self.answer_or_wait(waiting);
        }
    }

    /// Forgets the skills of a server's projects, which its cached copy goes with.
    pub(super) fn forget_skills(&mut self, server_id: &str) {
        self.skills.lists.retain(|(listed, _), _| listed != server_id);
        self.skills.asked_at.retain(|(asked, _), _| asked != server_id);
    }

    fn skill_list(&mut self, server_id: &str, project_id: &str) -> Option<&Vec<AccountSkills>> {
        let key = (server_id.to_string(), project_id.to_string());
        self.skills.lists.entry(key).or_insert_with(|| self.cache.skills(server_id, project_id)).as_ref()
    }

    /// Takes the commands that wait for the project's skills and are `ready`.
    fn take_waiting(&mut self, server_id: &str, project_id: &str, ready: impl Fn(&Waiting) -> bool) -> Vec<Waiting> {
        let waits = |waiting: &mut Waiting| {
            waiting.server_id == server_id && waiting.missing.contains(project_id) && ready(waiting)
        };
        self.skills.waiting.extract_if(.., waits).collect()
    }

    fn answer_or_wait(&mut self, waiting: Waiting) {
        match waiting.missing.is_empty() {
            true => self.answer_waiting(waiting),
            false => self.skills.waiting.push(waiting),
        }
    }

    fn answer_waiting(&mut self, waiting: Waiting) {
        let Waiting { id, server_id, projects, answer, .. } = waiting;
        let lists: Vec<Vec<AccountSkills>> = projects
            .iter()
            .map(|project_id| self.skill_list(&server_id, project_id).cloned().unwrap_or_default())
            .collect();
        self.reply(id, Ok(answer(&lists)));
    }
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::{Skill, SkillSource};

    use super::*;

    fn listed(account: &str, names: &[&str]) -> AccountSkills {
        let skill = |name: &&str| Skill {
            name: name.to_string(),
            label: name.to_string(),
            description: String::new(),
            source: SkillSource::Project,
        };
        AccountSkills { account: account.into(), skills: names.iter().map(skill).collect() }
    }

    #[test]
    fn an_answer_for_one_account_keeps_what_is_known_of_the_others() {
        let known = vec![listed("claude", &["review"]), listed("codex", &["imagegen"])];
        let answered = vec![listed("claude", &["review", "ship-it"]), listed("work", &["docs"])];
        let expected =
            [listed("claude", &["review", "ship-it"]), listed("codex", &["imagegen"]), listed("work", &["docs"])];
        assert_eq!(merged(known, answered), expected);
    }
}
