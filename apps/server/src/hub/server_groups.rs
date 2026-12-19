//! The account's server groups for the agents: their members command each other, list_servers
//! says which servers each has, and start_agent and create_thread given a group start on the member
//! that runs the fewest threads, as a client starts a thread from one.

use std::sync::Arc;

use motile_protocol::link::{LinkReply, LinkRequest, RemoteCaller};
use motile_protocol::server_groups::{self, ServerGroup};
use motile_protocol::wire::{Access, Agent};
use serde_json::{Value, json};

use super::Hub;
use crate::links::Links;

/// The internal link tool that says how many threads a server runs, for placing on a group.
pub(super) const RUNNING_THREADS: &str = "running_threads";

/// Where a group's thread starts: the member, `None` for this server, and the group.
pub struct Placed {
    pub server: Option<String>,
    pub group: String,
}

impl Hub {
    /// Tells the links the account's groups, whose members command each other.
    pub(super) fn share_groups(&self) {
        let Some(links) = self.links() else { return };
        links.access.set_groups(server_groups::of_account(&self.preferences(), |_| true));
    }

    /// The account's server groups of its servers, with what each is called.
    pub(super) async fn account_groups(&self, links: &Links) -> Vec<(ServerGroup, String)> {
        let servers = links.access.account_servers().await;
        let groups = server_groups::of_account(&self.preferences(), |id| servers.contains_key(id));
        let name_of = |id: &str| servers.get(id).map(|server| server.name.clone()).unwrap_or_default();
        groups
            .into_iter()
            .map(|group| {
                let label = server_groups::label(&group, name_of);
                (group, label)
            })
            .collect()
    }

    /// The groups as list_servers lists them, with their members by name.
    pub(super) async fn groups_json(&self, links: &Links) -> Vec<Value> {
        let servers = links.access.account_servers().await;
        let name_of = |id: &String| servers.get(id).map(|server| server.name.clone()).unwrap_or_default();
        let groups = self.account_groups(links).await;
        groups
            .into_iter()
            .map(|(group, label)| {
                let members: Vec<String> = group.members.iter().map(name_of).collect();
                json!({"id": group.id, "name": label, "members": members})
            })
            .collect()
    }

    /// The member of the group `named` names that a new thread starts on: of those this server
    /// controls that answer, the one running the fewest threads. `None` when it names no group, as a
    /// server's name or key; a server keeps its name when a group is called the same.
    pub async fn place_on_group(self: &Arc<Self>, named: Option<&str>) -> anyhow::Result<Option<Placed>> {
        let Some(named) = named.map(str::trim).filter(|named| !named.is_empty()) else { return Ok(None) };
        let Some(links) = self.links() else { return Ok(None) };
        let servers = links.access.account_servers().await;
        if servers.contains_key(named) || servers.values().any(|server| server.name.eq_ignore_ascii_case(named)) {
            return Ok(None);
        }
        let groups = self.account_groups(&links).await;
        let found = groups.iter().find(|(group, label)| group.id == named || label.eq_ignore_ascii_case(named));
        let Some((group, label)) = found else { return Ok(None) };
        let me = links.me().to_string();
        let mut controlled = Vec::new();
        for member in &group.members {
            if *member == me || links.access.links_to(&me, member).await {
                controlled.push(member.clone());
            }
        }
        let Some(first) = group.members.first() else { return Ok(None) };
        if controlled.is_empty() {
            // Starting there asks the user to link this server to it first.
            return Ok(Some(Placed { server: Some(first.clone()), group: group.id.clone() }));
        }
        let mut asking = tokio::task::JoinSet::new();
        for member in controlled {
            let (hub, links, me) = (self.clone(), links.clone(), me.clone());
            asking.spawn(async move {
                let running = match member == me {
                    true => Some(hub.running_threads().await),
                    false => running_on(&links, &member).await,
                };
                (member, running)
            });
        }
        let counted: Vec<(String, usize)> =
            asking.join_all().await.into_iter().filter_map(|(member, running)| Some((member, running?))).collect();
        let candidates: Vec<(&str, usize)> =
            counted.iter().map(|(member, running)| (member.as_str(), *running)).collect();
        let Some(picked) = server_groups::pick(&candidates, None) else {
            anyhow::bail!("None of {label}'s servers can be reached now. Try again later or use another server.");
        };
        Ok(Some(Placed { server: (picked != me).then(|| picked.to_string()), group: group.id.clone() }))
    }

    /// How many of this server's threads work now.
    pub(super) async fn running_threads(&self) -> usize {
        self.each_thread(|live| live.works().then_some(())).await.len()
    }
}

/// How many threads `server` runs, or `None` when it doesn't answer. A server from before the
/// count answers that it has no such tool, and is placed on after those that count.
async fn running_on(links: &Links, server: &str) -> Option<usize> {
    let caller = RemoteCaller {
        thread_id: String::new(),
        title: String::new(),
        agent: Agent::Claude,
        account: String::new(),
        model: String::new(),
        effort: None,
        access: Access::Supervised,
        origin: None,
        routine: true,
        bot: None,
    };
    let request = LinkRequest::Tool { caller, tool: RUNNING_THREADS.to_string(), arguments: json!({}) };
    let asked = tokio::time::timeout(std::time::Duration::from_secs(5), links.request(server, &request)).await;
    match asked {
        Ok(Ok(LinkReply::Tool { result })) => Some(result["running"].as_u64().unwrap_or_default() as usize),
        Ok(Ok(LinkReply::Error { .. })) => Some(usize::MAX),
        _ => None,
    }
}
