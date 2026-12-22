//! The skills an agent's account can run in a project, as its CLI lists them, which spends no
//! tokens: Claude Code answers `initialize` with its commands, where its own are `builtin`, and
//! `codex app-server` answers `skills/list`, beside which Codex's `compact` is offered.
//! `opencode/account.rs` asks OpenCode. A message starts one by its `$name`; Codex reads that
//! itself, Claude Code only runs a command that starts the last part of the message, and OpenCode is
//! told them beside it.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use motile_protocol::skills::mentions;
use motile_protocol::wire::{Agent, Skill, SkillMention, SkillSource};
use serde::Deserialize;
use serde_json::{Value, json};

use super::ask;
use super::environment::Environment;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeCommand {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    builtin: bool,
}

/// What Claude Code lists in `folder`, its own commands as built in. `None` when it doesn't answer.
pub async fn claude_skills(environment: &Environment, folder: &Path) -> Option<Vec<Skill>> {
    let arguments = ["--strict-mcp-config"];
    let mut answers = ask::claude_in(environment, folder, &arguments, &["initialize"]).await.ok()?;
    let commands = answers.remove("initialize")?.ok()?["commands"].take();
    let commands: Vec<ClaudeCommand> = serde_json::from_value(commands).ok()?;
    Some(commands.into_iter().filter_map(claude_skill).collect())
}

/// A command as the composer offers it, by the shortest name it answers to.
fn claude_skill(command: ClaudeCommand) -> Option<Skill> {
    let (description, source) = match command.builtin {
        true => (command.description.trim(), SkillSource::System),
        false => claude_source(&command.description),
    };
    let description = description.to_string();
    let name = [command.name].into_iter().chain(command.aliases).min_by_key(String::len)?;
    Some(Skill { label: name.clone(), description, source, name })
}

/// Claude Code ends a description with where the command comes from: "(user)", "(project)" or
/// the plugin's name, or starts it with the plugin's name.
fn claude_source(description: &str) -> (&str, SkillSource) {
    let trimmed = description.trim();
    let Some((description, from)) = trimmed.strip_suffix(')').and_then(|rest| rest.rsplit_once('(')) else {
        let unprefixed = trimmed.strip_prefix('(').and_then(|rest| rest.split_once(") ")).map(|(_, rest)| rest);
        return (unprefixed.unwrap_or(trimmed), SkillSource::Plugin);
    };
    let source = match from {
        "user" => SkillSource::Personal,
        "project" => SkillSource::Project,
        _ => SkillSource::Plugin,
    };
    (description.trim_end(), source)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexSkill {
    name: String,
    #[serde(default)]
    description: String,
    short_description: Option<String>,
    interface: Option<CodexInterface>,
    scope: Option<String>,
    #[serde(default = "enabled")]
    enabled: bool,
    plugin_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexInterface {
    display_name: Option<String>,
    short_description: Option<String>,
}

fn enabled() -> bool {
    true
}

/// What Codex offers in `folder`, leaving out what its config turned off. `None` when it doesn't
/// answer.
pub async fn codex_skills(environment: &Environment, folder: &Path) -> Option<Vec<Skill>> {
    let requests = [("skills/list", json!({"cwds": [folder]}))];
    let mut answers = ask::codex(environment, &requests).await.ok()?;
    let listed = answers.remove("skills/list")?.ok()?;
    let skills: Vec<CodexSkill> = serde_json::from_value(listed["data"][0]["skills"].clone()).ok()?;
    let listed = skills.into_iter().filter(|skill| skill.enabled).map(codex_skill);
    Some(listed.chain([compact_command()]).collect())
}

/// Codex and OpenCode list only their skills; compacting, which the server asks of it, is offered beside them.
pub(super) fn compact_command() -> Skill {
    Skill {
        name: "compact".to_string(),
        label: "compact".to_string(),
        description: "Free up context by summarizing the conversation so far".to_string(),
        source: SkillSource::System,
    }
}

fn codex_skill(skill: CodexSkill) -> Skill {
    let source = match skill.scope.as_deref() {
        _ if skill.plugin_id.is_some() => SkillSource::Plugin,
        Some("repo") => SkillSource::Project,
        Some("user") => SkillSource::Personal,
        _ => SkillSource::System,
    };
    let (display_name, interface_description) =
        skill.interface.map(|interface| (interface.display_name, interface.short_description)).unwrap_or_default();
    let short = skill.short_description.or(interface_description);
    Skill {
        label: display_name.unwrap_or_else(|| skill.name.clone()),
        description: short.unwrap_or(skill.description),
        name: skill.name,
        source,
    }
}

/// What changes when a skill is added, removed or edited where the agents find them: those
/// folders, what is in them and each one's `SKILL.md`, by path and time.
pub fn folders_stamp(agents: &[(Agent, Environment)], project: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut folders: Vec<PathBuf> =
        agents.iter().flat_map(|(agent, environment)| skill_folders(*agent, environment, project)).collect();
    folders.sort();
    folders.dedup();
    for folder in folders {
        stamp(&folder, &mut hasher);
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        for entry in entries {
            stamp(&entry, &mut hasher);
            stamp(&entry.join("SKILL.md"), &mut hasher);
        }
    }
    hasher.finish()
}

fn stamp(path: &Path, hasher: &mut DefaultHasher) {
    path.hash(hasher);
    std::fs::metadata(path).and_then(|metadata| metadata.modified()).ok().hash(hasher);
}

/// Where `agent` finds its skills and commands in `project`, its own and the project's, and what
/// turns its plugins on.
pub fn skill_folders(agent: Agent, environment: &Environment, project: &Path) -> Vec<PathBuf> {
    let home = PathBuf::from(environment.variables.get("HOME").cloned().unwrap_or_default());
    let folder = |variable: &str, usual: &str| {
        let set = environment.variables.get(variable).filter(|folder| !folder.is_empty());
        set.map(PathBuf::from).unwrap_or_else(|| home.join(usual))
    };
    let (own, in_project) = match agent {
        Agent::Claude => {
            let config = folder("CLAUDE_CONFIG_DIR", ".claude");
            let own = ["skills", "commands", "plugins", "settings.json"].map(|name| config.join(name));
            (own.to_vec(), [".claude/skills", ".claude/commands"])
        }
        Agent::Codex => {
            let config = folder("CODEX_HOME", ".codex");
            let own = [config.join("skills"), config.join("config.toml"), home.join(".agents/skills")];
            (own.to_vec(), [".agents/skills", ".codex/skills"])
        }
        Agent::Antigravity => return Vec::new(),
        Agent::OpenCode => {
            let config = folder("XDG_CONFIG_HOME", ".config").join("opencode");
            let named = ["skill", "skills", "opencode.json", "opencode.jsonc"].map(|name| config.join(name));
            let own = named.into_iter().chain([".claude/skills", ".agents/skills"].map(|name| home.join(name)));
            let in_project = [".opencode/skill", ".opencode/skills", ".claude/skills", ".agents/skills"];
            let around = project.ancestors().flat_map(|folder| in_project.map(|inside| folder.join(inside)));
            return own.chain(around).collect();
        }
    };
    let around = project.ancestors().flat_map(|folder| in_project.map(|inside| folder.join(inside)));
    own.into_iter().chain(around).collect()
}

/// The skills of `skills` that `text` starts, in the order it names them, each once.
pub fn mentioned(text: &str, skills: &[Skill]) -> Vec<SkillMention> {
    let mut found: Vec<SkillMention> = Vec::new();
    for (_, name) in mentions(text) {
        let Some(skill) = skills.iter().find(|skill| skill.name == name) else { continue };
        if found.iter().all(|mention| mention.name != name) {
            found.push(SkillMention { name: skill.name.clone(), label: skill.label.clone() });
        }
    }
    found
}

/// What Claude Code is given for `prompt`: the last skill it names starts the last part, as the
/// command Claude Code runs with the rest as its arguments, and the ones before are named as
/// commands for the model to run.
pub fn claude_content(prompt: &str, skills: &[SkillMention]) -> Value {
    let named: Vec<_> =
        mentions(prompt).into_iter().filter(|(_, name)| skills.iter().any(|skill| skill.name == *name)).collect();
    let Some((last, _)) = named.last() else { return json!(prompt) };
    let mut before = prompt[..last.start].to_string();
    for (range, _) in named.iter().rev().skip(1) {
        before.replace_range(range.start..range.start + 1, "/");
    }
    let command = format!("/{}", &prompt[last.start + 1..]);
    let before = before.trim();
    let blocks = [before, command.trim()].into_iter().filter(|text| !text.is_empty());
    Value::Array(blocks.map(|text| json!({"type": "text", "text": text})).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str) -> Skill {
        Skill { name: name.into(), label: name.into(), description: String::new(), source: SkillSource::Project }
    }

    fn mention(name: &str) -> SkillMention {
        SkillMention { name: name.into(), label: name.into() }
    }

    #[test]
    fn the_stamp_changes_when_a_skill_is_added_or_edited_and_only_then() {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join("project");
        std::fs::create_dir_all(project.join(".claude/skills/review")).unwrap();
        std::fs::write(project.join(".claude/skills/review/SKILL.md"), "Review").unwrap();
        let variables = [("HOME".to_string(), home.path().display().to_string())].into();
        let agents = [(Agent::Claude, Environment::fixed(variables, Default::default()))];
        let first = folders_stamp(&agents, &project);
        assert_eq!(folders_stamp(&agents, &project), first);

        let skill = home.path().join(".claude/skills/ship-it");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "Ship").unwrap();
        let added = folders_stamp(&agents, &project);
        assert_ne!(added, first, "a skill of the account");

        let edited = std::fs::File::options().write(true).open(project.join(".claude/skills/review/SKILL.md")).unwrap();
        edited.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
        assert_ne!(folders_stamp(&agents, &project), added, "a skill of the project");
    }

    #[test]
    fn a_message_starts_the_skills_it_names_that_the_agent_has() {
        let skills = [skill("ship-it"), skill("review")];
        let found = mentioned("$review then $ship-it, not $HOME, and $review again", &skills);
        assert_eq!(found.iter().map(|mention| mention.name.as_str()).collect::<Vec<_>>(), ["review", "ship-it"]);
    }

    #[test]
    fn claude_code_runs_the_last_skill_with_the_rest_and_is_told_of_the_others() {
        let skills = [mention("review"), mention("ship-it")];
        assert_eq!(
            claude_content("first $review this, then $ship-it all of it", &skills),
            json!([{"type": "text", "text": "first /review this, then"}, {"type": "text", "text": "/ship-it all of it"}])
        );
        assert_eq!(claude_content("$ship-it", &skills), json!([{"type": "text", "text": "/ship-it"}]));
        assert_eq!(claude_content("costs $HOME", &skills), json!("costs $HOME"));
        let printing = [mention("3dprint")];
        assert_eq!(
            claude_content("$3dprint a mount", &printing),
            json!([{"type": "text", "text": "/3dprint a mount"}])
        );
    }

    #[test]
    fn claude_code_says_where_a_skill_comes_from_at_the_end_of_its_description() {
        assert_eq!(claude_source("Commit and push (project)"), ("Commit and push", SkillSource::Project));
        assert_eq!(claude_source("Mine (user)"), ("Mine", SkillSource::Personal));
        assert_eq!(claude_source("Edit documents (claude.ai sync)"), ("Edit documents", SkillSource::Plugin));
        assert_eq!(claude_source("Plain"), ("Plain", SkillSource::Plugin));
        assert_eq!(claude_source("(claude-security) Scan code"), ("Scan code", SkillSource::Plugin));
    }

    #[test]
    fn claude_code_s_commands_are_offered_by_their_shortest_name() {
        let listed = json!([
            {"name": "claude-security:claude-security", "description": "(claude-security) Scan code", "aliases": ["claude-security"]},
            {"name": "claude-security:scan", "description": "Scan pipeline (dynamic workflow)"},
            {"name": "mine", "description": "My own workflow (dynamic workflow)"},
            {"name": "docs", "description": "Edit docs (claude.ai sync)", "aliases": ["anthropic-skills:docs"]},
            {"name": "clear", "description": "Start over", "aliases": ["new"], "builtin": true},
        ]);
        let commands: Vec<ClaudeCommand> = serde_json::from_value(listed).unwrap();
        let offered: Vec<_> = commands
            .into_iter()
            .filter_map(claude_skill)
            .map(|skill| (skill.name, skill.description, skill.source))
            .collect();
        let offer = |name: &str, description: &str, source| (name.to_string(), description.to_string(), source);
        assert_eq!(
            offered,
            [
                offer("claude-security", "Scan code", SkillSource::Plugin),
                offer("claude-security:scan", "Scan pipeline", SkillSource::Plugin),
                offer("mine", "My own workflow", SkillSource::Plugin),
                offer("docs", "Edit docs", SkillSource::Plugin),
                offer("new", "Start over", SkillSource::System),
            ]
        );
    }

    #[test]
    fn codex_s_skills_are_named_and_placed_as_it_shows_them() {
        let listed = json!([
            {"name": "imagegen", "description": "Long", "interface": {"displayName": "Image Gen", "shortDescription": "Make images"},
             "scope": "system", "enabled": true, "pluginId": null},
            {"name": "deploy", "description": "Deploys", "interface": null, "scope": "repo", "enabled": true},
            {"name": "off", "description": "Off", "scope": "user", "enabled": false},
            {"name": "browser", "description": "Browses", "scope": "user", "enabled": true, "pluginId": "browser@openai"},
        ]);
        let skills: Vec<CodexSkill> = serde_json::from_value(listed).unwrap();
        let skills: Vec<Skill> = skills.into_iter().filter(|skill| skill.enabled).map(codex_skill).collect();
        let shown: Vec<_> =
            skills.iter().map(|skill| (skill.label.as_str(), skill.description.as_str(), skill.source)).collect();
        assert_eq!(
            shown,
            [
                ("Image Gen", "Make images", SkillSource::System),
                ("deploy", "Deploys", SkillSource::Project),
                ("browser", "Browses", SkillSource::Plugin),
            ]
        );
    }
}
