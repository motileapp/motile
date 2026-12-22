//! OpenCode's tool calls as the rows the clients know: its tools under the names of Claude Code's
//! that they are like, with their inputs, and the MCP servers under the names the thread gave them.

use std::path::Path;

use anyhow::{Context, bail, ensure};
use base64::Engine;
use motile_protocol::paths;
use motile_protocol::wire::{Access, QUESTION_TOOL};
use reqwest::Method;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::link::Request;
use super::server::{Server as OpenCode, refusal};
use crate::agents::ToolImage;
use crate::mcp::{self, McpAccess};
use crate::{computer_use, platform};

/// How the names of the MCP servers that Motile gives OpenCode start. A server's tools are offered
/// to every session in its folder, so each thread's have names of their own, which the rules of
/// the other threads' sessions deny.
const OURS: &str = "motile-";
/// What the computer use driver's tools take of every request, in tokens.
const DRIVER_TOKENS: u64 = 28_000;

/// The MCP servers of a thread, as OpenCode is given them.
#[derive(Default, Clone)]
pub struct McpServers {
    /// The name of the motile server, and how the names of the thread's others start.
    own: String,
    others: String,
    servers: Vec<Server>,
}

#[derive(Clone)]
struct Server {
    name: String,
    /// What the agents and the clients call it.
    slug: String,
    config: Value,
}

impl Server {
    fn is_driver(&self) -> bool {
        self.slug == computer_use::SERVER_NAME
    }

    fn added(&self, folder: &str) -> Request {
        let request = Request::new(&format!("mcp:{}", self.slug), "PUT", path(&self.name, folder));
        request.with(json!({ "config": self.config }))
    }

    /// Whether OpenCode is connected to it, or why not.
    async fn status(&self, opencode: &OpenCode, folder: &str) -> anyhow::Result<Value> {
        let added = opencode.get(&format!("/api/mcp?{}", super::location(folder))).await?;
        let own = added.as_array().and_then(|added| added.iter().find(|server| server["name"] == self.name.as_str()));
        Ok(own.map(|server| server["status"].clone()).unwrap_or_default())
    }
}

impl McpServers {
    pub fn of(mcp: Option<&McpAccess>, thread_id: &str) -> Self {
        let hash = hex::encode(Sha256::digest(thread_id));
        let (own, others) = (format!("{OURS}{}", &hash[..16]), format!("{OURS}{}-", &hash[..8]));
        let Some(mcp) = mcp else { return Self { own, others, servers: vec![] } };
        let timeout = json!({ "execution": mcp::TOOL_TIMEOUT_SECS * 1000 });
        let remote = |url: &str, in_code: bool| {
            let mut config = json!({
                "type": "remote",
                "url": url,
                "headers": {"Authorization": format!("Bearer {}", mcp.token)},
                "oauth": false,
                "timeout": timeout,
            });
            // Its tools are called by themselves, not from a program that calls several.
            if !in_code {
                config["codemode"] = json!(false);
            }
            config
        };
        let mut servers =
            vec![Server { name: own.clone(), slug: mcp::SERVER_NAME.to_string(), config: remote(&mcp.url, false) }];
        let other = |slug: &str, config: Value| Server { name: format!("{others}{slug}"), slug: slug.into(), config };
        servers.extend(mcp.mcp_servers.iter().map(|(slug, url)| other(slug, remote(url, true))));
        servers.extend(mcp.computer_use.as_ref().map(|driver| {
            let config = match &driver.through {
                Some(url) => remote(url, false),
                None => {
                    let command: Vec<String> = std::iter::once(driver.command.to_string_lossy().into_owned())
                        .chain(driver.arguments.iter().cloned())
                        .collect();
                    let variables: Map<String, Value> =
                        driver.variables.iter().map(|(name, value)| (name.clone(), json!(value))).collect();
                    json!({"type": "local", "command": command, "environment": variables, "codemode": false,
                        "timeout": timeout})
                }
            };
            other(computer_use::SERVER_NAME, config)
        }));
        Self { own, others, servers }
    }

    /// Adds the servers, all but the computer use driver.
    pub fn added(&self, folder: &str) -> Vec<Request> {
        self.servers.iter().filter(|server| !server.is_driver()).map(|server| server.added(folder)).collect()
    }

    pub fn driver_added(&self, folder: &str) -> Option<Request> {
        self.servers.iter().find(|server| server.is_driver()).map(|server| server.added(folder))
    }

    /// Has OpenCode load the computer use driver's tools while a turn runs, unless it has them, and
    /// says how their names start. They are in the next request of the thread's sessions.
    pub async fn load_driver(&self, opencode: &OpenCode, folder: &str) -> anyhow::Result<String> {
        let driver = self.servers.iter().find(|server| server.is_driver());
        let driver = driver.context("Computer use is off on this server.")?;
        let names = format!("{}_", driver.name);
        if driver.status(opencode, folder).await?["status"] == "connected" {
            return Ok(names);
        }
        let config = json!({ "config": driver.config });
        // It answers once it has connected to the driver, or failed to.
        let (status, answer) = opencode.ask(Method::PUT, &path(&driver.name, folder), Some(&config)).await?;
        ensure!(status < 400, "{}", refusal(status, &answer));
        let loaded = driver.status(opencode, folder).await?;
        if loaded["status"] != "connected" {
            let error = loaded["error"].as_str().unwrap_or_default();
            bail!("{}", format!("The cua-driver tools couldn't be loaded. {error}").trim_end());
        }
        Ok(names)
    }

    pub fn removed(&self, folder: &str) -> Vec<Request> {
        self.servers.iter().map(|server| Request::new("removed", "DELETE", path(&server.name, folder))).collect()
    }

    /// What the thread's sessions may do without asking, may ask for and may not, of which the last
    /// rule that matches counts. `kept` are the folders its own agent may use, and `attachments`
    /// where the files the user attached are.
    pub fn rules(&self, access: Access, kept: &[Value], attachments: &str) -> Vec<Value> {
        let rule = |action: &str, resource: &str, effect: &str| json!({"action": action, "resource": resource, "effect": effect});
        let mut rules = Vec::new();
        if access == Access::Full {
            rules.push(rule("*", "*", "allow"));
        } else {
            let edits = if access == Access::Supervised { "ask" } else { "allow" };
            rules.extend([rule("shell", "*", "ask"), rule("edit", "*", edits), rule("external_directory", "*", "ask")]);
            rules.extend(kept.iter().cloned());
            rules.push(rule("external_directory", &format!("{attachments}/*"), "allow"));
        }
        let others = if matches!(access, Access::Full | Access::Auto) { "allow" } else { "ask" };
        rules.extend([
            rule(&format!("{OURS}*"), "*", "deny"),
            rule(&format!("{}*", self.others), "*", others),
            rule(&format!("{}_*", self.own), "*", "allow"),
            // Its other sessions are the user's own and other threads', and what it schedules
            // would run with nobody watching.
            rule("opencode_session_*", "*", "deny"),
            rule("automation_*", "*", "deny"),
            rule("opencode_list_mcp_resources", &format!("{OURS}*"), "deny"),
            rule("opencode_read_mcp_resource", &format!("{OURS}*"), "deny"),
        ]);
        let driver = |tool: &str| format!("{}{}_{tool}", self.others, computer_use::SERVER_NAME);
        rules.extend(computer_use::LOOKING_TOOLS.iter().map(|tool| rule(&driver(tool), "*", "allow")));
        rules.extend(computer_use::HIDDEN_TOOLS.iter().map(|tool| rule(&driver(tool), "*", "deny")));
        rules
    }

    /// `mcp__motile__list_threads` for the tool of one of the thread's MCP servers. A thread that
    /// was started from another keeps calls of that one's motile server.
    fn mcp_tool(&self, name: &str) -> Option<String> {
        let called = |server: &Server| {
            let tool = name.strip_prefix(&server.name)?.strip_prefix('_')?;
            Some((server.name.len(), format!("mcp__{}__{tool}", server.slug)))
        };
        // One server's name can start another's.
        let longest = self.servers.iter().filter_map(called).max_by_key(|(length, _)| *length);
        longest.map(|(_, tool)| tool).or_else(|| {
            let (hash, tool) = name.strip_prefix(OURS)?.split_once('_')?;
            let motile = hash.len() == 16 && hash.chars().all(|digit| digit.is_ascii_hexdigit());
            motile.then(|| format!("mcp__{}__{tool}", mcp::SERVER_NAME))
        })
    }

    /// The name and the input a tool call shows with.
    pub fn shown(&self, name: &str, input: &Value, folder: &str) -> (String, Value) {
        let text = |key: &str| input[key].as_str().unwrap_or_default();
        let path = |key: &str| absolute(text(key), folder);
        let given = || given(input);
        let (name, input) = match name {
            "shell" => ("Bash", given()),
            "read" => ("Read", json!({"file_path": path("path"), "offset": input["offset"], "limit": input["limit"]})),
            "write" => ("Write", json!({"file_path": path("path"), "content": input["content"]})),
            "edit" => (
                "Edit",
                json!({"file_path": path("path"), "old_string": input["oldString"], "new_string": input["newString"]}),
            ),
            "patch" => ("Edit", patched(text("patchText"), folder)),
            "glob" => ("Glob", given()),
            "grep" => ("Grep", given()),
            "todowrite" => ("TodoWrite", given()),
            "websearch" => ("WebSearch", given()),
            "webfetch" => ("WebFetch", given()),
            "skill" => ("Skill", json!({ "skill": input["id"] })),
            "subagent" => {
                let mut shown = json!({"subagent_type": input["agent"], "description": input["description"],
                    "prompt": input["prompt"]});
                if input["model"].is_string() {
                    shown["model"] = input["model"].clone();
                }
                ("Agent", shown)
            }
            "question" => (QUESTION_TOOL, json!({ "questions": questions(input) })),
            _ => return (self.mcp_tool(name).unwrap_or_else(|| name.to_string()), given()),
        };
        (name.to_string(), without_nulls(input))
    }

    /// The tool a request to allow it is about, by what allowing it allows: the call that needs it
    /// isn't known or doesn't show all of it. An MCP server's comes with the `input` it is called with.
    pub fn shown_request(&self, action: &str, resources: &[&str], input: &Value, folder: &str) -> (String, Value) {
        let first = resources.first().copied().unwrap_or_default();
        match action {
            "shell" => ("Bash".to_string(), json!({ "command": resources.join("\n") })),
            "edit" => {
                let changes: Vec<Value> =
                    resources.iter().map(|path| json!({ "path": absolute(path, folder) })).collect();
                ("Edit".to_string(), json!({ "file_path": absolute(first, folder), "changes": changes }))
            }
            "read" => ("Read".to_string(), json!({ "file_path": absolute(first, folder) })),
            "external_directory" => {
                let description = "Use folders outside the project";
                ("Permissions".to_string(), json!({"description": description, "permissions": resources}))
            }
            _ => match self.mcp_tool(action) {
                Some(tool) => (tool, given(input)),
                None => ("Permissions".to_string(), json!({"description": action, "permissions": resources})),
            },
        }
    }
}

/// Whether a session on a model with these limits has the driver's tools from the start. OpenCode asks
/// for as long an answer as fits beside the last request: where answers can be very long, tools that
/// came since take the next request past the context, and OpenCode compacts the session. A small
/// context has no space for them all along.
pub fn has_driver_first(limit: &Value) -> bool {
    let context = limit["context"].as_u64().unwrap_or_default();
    let answer = limit["output"].as_u64().filter(|output| *output > 0).unwrap_or(32_000).min(256_000);
    context >= DRIVER_TOKENS * 4 && answer + DRIVER_TOKENS > context / 2
}

fn path(name: &str, folder: &str) -> String {
    format!("/api/experimental/mcp/{name}?{}", super::location(folder))
}

/// Whether what a call shows is all that allowing the request allows: a plugin can change a call
/// after OpenCode told of it.
pub fn shows_all(action: &str, shown: &Value, resources: &[&str], folder: &str) -> bool {
    match action {
        "edit" | "read" => names_all(shown, resources, folder),
        "shell" => {
            let command = shown["command"].as_str().unwrap_or_default();
            resources.iter().all(|part| command.contains(part))
        }
        _ => true,
    }
}

fn names_all(shown: &Value, resources: &[&str], folder: &str) -> bool {
    let changes = shown["changes"].as_array().map(Vec::as_slice).unwrap_or_default();
    let named = std::iter::once(&shown["file_path"]).chain(changes.iter().map(|change| &change["path"]));
    let named: Vec<&Path> = named.filter_map(|path| path.as_str().map(Path::new)).collect();
    // OpenCode names files under the folder's own path, where Motile's can go through a link.
    let real = platform::canonicalize(folder).ok().and_then(|real| real.to_str().map(String::from));
    let folders: Vec<&str> = std::iter::once(folder).chain(real.as_deref()).collect();
    let is_named = |path: &str| folders.iter().any(|folder| named.contains(&Path::new(&absolute(path, folder))));
    resources.iter().all(|path| is_named(path))
}

fn given(input: &Value) -> Value {
    if input.is_object() { input.clone() } else { json!({}) }
}

fn without_nulls(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.retain(|_, value| !value.is_null());
    }
    value
}

fn absolute(path: &str, folder: &str) -> String {
    let home = path.starts_with("~/").then(platform::home_dir).and_then(Result::ok);
    match home {
        _ if path.is_empty() => String::new(),
        Some(home) => paths::join(&home.to_string_lossy(), &path[2..]),
        None if Path::new(path).has_root() => path.to_string(),
        None => paths::join(folder, path),
    }
}

/// The question tool's questions as Claude Code asks them.
fn questions(input: &Value) -> Vec<Value> {
    let asked = input["questions"].as_array().map(Vec::as_slice).unwrap_or_default();
    let question = |asked: &Value| {
        json!({"question": asked["question"], "header": asked["header"], "options": asked["options"],
            "multiSelect": asked["multiple"] == true})
    };
    asked.iter().map(question).collect()
}

/// A patch as the changes it makes to each file: `*** Update File: <path>`, then its lines. Where it
/// moves a file to is a change of its own, with the lines that follow it.
fn patched(patch: &str, folder: &str) -> Value {
    let mut changes: Vec<(String, &str, Vec<&str>)> = Vec::new();
    for line in patch.lines() {
        let headers = [
            ("*** Add File: ", "add"),
            ("*** Update File: ", "update"),
            ("*** Move to: ", "move"),
            ("*** Delete File: ", "delete"),
        ];
        let header = headers.into_iter().find_map(|(start, kind)| Some((line.strip_prefix(start)?, kind)));
        match (header, changes.last_mut()) {
            (Some((path, kind)), _) => changes.push((absolute(path.trim(), folder), kind, vec![])),
            (None, Some((_, _, lines))) if !line.starts_with("*** ") => lines.push(line),
            _ => {}
        }
    }
    let first = changes.first().map(|(path, _, _)| path.clone()).unwrap_or_default();
    let changes: Vec<Value> = changes
        .into_iter()
        .map(|(path, kind, lines)| json!({"path": path, "kind": kind, "diff": lines.join("\n")}))
        .collect();
    json!({"file_path": first, "changes": changes})
}

/// What a tool call's result says and shows.
pub fn output(result: &Value) -> (String, Vec<ToolImage>) {
    let content = result["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    let texts: Vec<&str> = content.iter().filter_map(|part| part["text"].as_str()).collect();
    let images = content
        .iter()
        .filter(|part| part["type"] == "file" && part["mime"].as_str().is_some_and(|mime| mime.starts_with("image/")))
        .filter_map(|part| {
            let data = part["uri"].as_str()?.split_once(";base64,")?.1;
            base64::engine::general_purpose::STANDARD.decode(data).ok().map(ToolImage::Data)
        })
        .collect();
    let error = result["error"]["message"].as_str().filter(|_| texts.is_empty());
    (error.map_or_else(|| texts.join("\n"), String::from), images)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_a_plugin_changed_does_not_show_what_is_allowed() {
        let edit = json!({"file_path": "/work/a.rs"});
        assert!(shows_all("edit", &edit, &["a.rs"], "/work"));
        assert!(!shows_all("edit", &edit, &["b.rs"], "/work"));
        let command = json!({"command": "cd api &&  git push\n"});
        assert!(shows_all("shell", &command, &["cd api", "git push"], "/work"));
        assert!(!shows_all("shell", &command, &["cd api", "git push --force"], "/work"));
        assert!(!shows_all("shell", &json!({"command": "rm 'a  b'"}), &["rm 'a b'"], "/work"));
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_known_by_its_path_through_the_folders_link_too() {
        let at = tempfile::tempdir().unwrap();
        let (real, link) = (at.path().canonicalize().unwrap().join("real"), at.path().join("link"));
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let edit = json!({"file_path": real.join("a.rs")});
        assert!(shows_all("edit", &edit, &["a.rs"], link.to_str().unwrap()));
    }

    fn access() -> McpAccess {
        McpAccess {
            url: "http://127.0.0.1:8/mcp".to_string(),
            token: "secret".to_string(),
            mcp_servers: vec![("my_notes".to_string(), "http://127.0.0.1:8/mcp/notes".to_string())],
            computer_use: None,
            bot: None,
        }
    }

    #[test]
    fn each_thread_reaches_only_its_own_mcp_servers() {
        let one = McpServers::of(Some(&access()), "one");
        let names: Vec<String> = one.servers.iter().map(|server| server.name.clone()).collect();
        let effect = |rules: &[Value], action: &str| {
            let matches = |rule: &&Value| {
                let pattern = rule["action"].as_str().unwrap();
                pattern.strip_suffix('*').map_or(pattern == action, |start| action.starts_with(start))
            };
            rules.iter().rev().find(matches).map(|rule| rule["effect"].as_str().unwrap().to_string())
        };
        let allowed = |thread: &str, access: Access, tool: &str| {
            let servers = McpServers::of(Some(&self::access()), thread);
            effect(&servers.rules(access, &[], "/files"), tool).unwrap_or_default()
        };
        let (motile, notes) = (format!("{}_list_threads", names[0]), format!("{}_add", names[1]));
        assert_eq!(allowed("one", Access::Supervised, &motile), "allow");
        assert_eq!(allowed("one", Access::Supervised, &notes), "ask");
        assert_eq!(allowed("one", Access::Full, &notes), "allow");
        for tool in [&motile, &notes] {
            assert_eq!(allowed("two", Access::Full, tool), "deny");
        }
        assert_eq!(allowed("one", Access::Full, "automation_create"), "deny");
        let driver = |tool: &str| format!("{}cua-driver_{tool}", one.others);
        assert_eq!(allowed("one", Access::Supervised, &driver("click")), "ask");
        assert_eq!(allowed("one", Access::Full, &driver("click")), "allow");
        assert_eq!(allowed("one", Access::Supervised, &driver("list_windows")), "allow");
        assert_eq!(allowed("one", Access::Full, &driver("set_config")), "deny");
        assert_eq!(allowed("one", Access::AcceptEdits, "edit"), "allow");
        assert_eq!(allowed("one", Access::AcceptEdits, "shell"), "ask");
    }

    #[test]
    fn tools_show_under_the_names_the_clients_know() {
        let servers = McpServers::of(Some(&access()), "one");
        let shown = |name: &str, input: Value| servers.shown(name, &input, "/srv/api");
        assert_eq!(shown("shell", json!({"command": "ls"})), ("Bash".into(), json!({"command": "ls"})));
        assert_eq!(shown("read", json!({"path": "a.rs"})), ("Read".into(), json!({"file_path": "/srv/api/a.rs"})));
        let edited = json!({"file_path": "/tmp/a", "old_string": "a", "new_string": "b"});
        assert_eq!(
            shown("edit", json!({"path": "/tmp/a", "oldString": "a", "newString": "b"})),
            ("Edit".into(), edited)
        );
        let names = [&servers.servers[0].name, &servers.servers[1].name];
        assert_eq!(shown(&format!("{}_list_threads", names[0]), json!({})).0, "mcp__motile__list_threads");
        assert_eq!(shown(&format!("{}_add_note", names[1]), json!({})).0, "mcp__my_notes__add_note");
        assert_eq!(shown("motile-0123456789abcdef_ask_bot", json!({})).0, "mcp__motile__ask_bot");
        let patch = "*** Begin Patch\n*** Update File: a.rs\n@@ fn main\n-a\n+b\n*** Add File: b.rs\n+c\n\
                     *** Update File: c.rs\n*** Move to: d.rs\n@@\n-d\n+e\n*** End Patch";
        let changes = json!([
            {"path": "/srv/api/a.rs", "kind": "update", "diff": "@@ fn main\n-a\n+b"},
            {"path": "/srv/api/b.rs", "kind": "add", "diff": "+c"},
            {"path": "/srv/api/c.rs", "kind": "update", "diff": ""},
            {"path": "/srv/api/d.rs", "kind": "move", "diff": "@@\n-d\n+e"},
        ]);
        let patched = ("Edit".to_string(), json!({"file_path": "/srv/api/a.rs", "changes": changes}));
        assert_eq!(shown("patch", json!({"patchText": patch})), patched);
    }
}
