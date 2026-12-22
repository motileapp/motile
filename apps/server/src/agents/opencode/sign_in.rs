//! Signing an account in to the providers of its models, as `opencode auth login` does: with an
//! API key, on a page, or with credentials another program keeps on the server.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, bail};
use motile_protocol::wire::{
    ProviderSignIn, SignInCondition, SignInEnd, SignInField, SignInMethod, SignInOption, SignInProvider,
};
use reqwest::Method;
use serde_json::{Map, Value, json};

use super::account::nowhere;
use super::server::{Lease, Server, refusal};
use crate::agents::environment::Environment;

/// The providers most use, in the order OpenCode's own sign-in lists them.
const POPULAR: [&str; 8] =
    ["opencode-go", "opencode", "google-ai-plan", "openai", "anthropic", "claude-agent", "github-copilot", "google"];
/// Comes with the sign-in to `opencode`, and is offered by itself only to who has a key of it.
const GO: &str = "opencode-go";
/// The method, and its field, of an API key, which OpenCode names neither.
const KEY: &str = "key";
const LOADS_WITHIN: Duration = Duration::from_secs(10);
/// How long finishing a sign-in waits for the page.
const FINISHES_WITHIN: Duration = Duration::from_secs(15);

pub enum Started {
    Done,
    Page(Attempt),
}

/// A sign-in that goes on on a page. Its server runs for as long as this is held.
pub struct Attempt {
    lease: Lease,
    path: String,
    /// OpenCode waits for the code the page shows, which it takes only once.
    takes_code: bool,
    pub url: String,
    /// The code to enter on the page.
    pub code: Option<String>,
    pub ends_with: SignInEnd,
    /// What the provider has the user know before they sign in.
    pub notice: Option<String>,
}

/// Whom the account can sign in to and is signed in to.
pub async fn providers(server: &Server) -> anyhow::Result<Vec<SignInProvider>> {
    Ok(listed(&integrations(server).await?))
}

async fn integrations(server: &Server) -> anyhow::Result<Vec<Value>> {
    server.get_filled(&format!("/api/plugin?{}", nowhere()), LOADS_WITHIN).await?;
    let listed = server.get_filled(&format!("/api/integration?{}", nowhere()), LOADS_WITHIN).await?;
    Ok(listed.as_array().cloned().unwrap_or_default())
}

fn listed(integrations: &[Value]) -> Vec<SignInProvider> {
    let provider = |integration: &Value| {
        let id = integration["id"].as_str().filter(|_| integration["metadata"]["source"] != "mcp")?.to_string();
        let connections = list(&integration["connections"]);
        let signs_out = connections.iter().any(|connection| connection["type"] == "credential");
        let mut methods: Vec<SignInMethod> = list(&integration["methods"]).iter().filter_map(method).collect();
        methods.sort_by_key(|method| method.id == KEY);
        if (methods.is_empty() && connections.is_empty()) || (id == GO && !signs_out) {
            return None;
        }
        Some(SignInProvider {
            name: integration["name"].as_str().unwrap_or(&id).to_string(),
            signed_in: connections.iter().any(|connection| connection["status"]["status"] != "needs_auth"),
            signs_out,
            methods,
            id,
        })
    };
    let mut providers: Vec<SignInProvider> = integrations.iter().filter_map(provider).collect();
    providers.sort_by_cached_key(|provider| {
        let popular = POPULAR.iter().position(|id| *id == provider.id).unwrap_or(POPULAR.len());
        (Reverse(provider.signed_in || provider.signs_out), popular, provider.name.to_lowercase())
    });
    providers
}

/// `None` for one a client can't go through: a variable of the server's, a command of its own, or
/// a field no client shows.
fn method(method: &Value) -> Option<SignInMethod> {
    let kind = method["type"].as_str()?;
    let id = match kind {
        KEY => KEY,
        "oauth" | "external" => method["id"].as_str()?,
        _ => return None,
    };
    let shown = list(&method["form"]).iter().filter(|field| field["hidden"] != true).map(field);
    let mut fields: Vec<SignInField> = shown.collect::<Option<_>>()?;
    if kind == KEY {
        let name = method["label"].as_str().unwrap_or("API key").to_string();
        fields.insert(0, SignInField { secret: true, required: true, ..blank(KEY, name) });
    }
    let name = method["label"].as_str().unwrap_or("API key").to_string();
    Some(SignInMethod { id: id.to_string(), name, opens_page: kind == "oauth", fields })
}

fn blank(key: &str, name: String) -> SignInField {
    SignInField {
        key: key.to_string(),
        name,
        description: None,
        placeholder: None,
        value: String::new(),
        options: vec![],
        secret: false,
        required: false,
        only_when: None,
    }
}

fn field(field: &Value) -> Option<SignInField> {
    let key = field["key"].as_str()?;
    let text = |name: &str| field[name].as_str().map(String::from);
    let options = match field["type"].as_str()? {
        "string" | "number" | "integer" if field["custom"] == true => vec![],
        "string" | "number" | "integer" => list(&field["options"]).iter().filter_map(option).collect(),
        "boolean" => [("true", "Yes"), ("false", "No")]
            .map(|(value, name)| SignInOption { value: value.into(), name: name.into() })
            .to_vec(),
        _ => return None,
    };
    let only_when = match list(&field["when"]) {
        [] => None,
        [when] if when["op"] == "eq" => {
            Some(SignInCondition { key: when["key"].as_str()?.to_string(), value: as_text(&when["value"]) })
        }
        _ => return None,
    };
    Some(SignInField {
        description: text("description"),
        placeholder: text("placeholder"),
        value: as_text(&field["default"]),
        options,
        required: field["required"] == true,
        only_when,
        ..blank(key, text("title").unwrap_or_else(|| key.to_string()))
    })
}

fn option(option: &Value) -> Option<SignInOption> {
    let value = option["value"].as_str()?.to_string();
    Some(SignInOption { name: option["label"].as_str().unwrap_or(&value).to_string(), value })
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn as_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The method's form filled in with `values`. OpenCode refuses a field that its others hide.
fn answer(form: &[Value], values: &HashMap<String, String>) -> anyhow::Result<Value> {
    let mut answer = Map::new();
    for field in form {
        let Some(key) = field["key"].as_str() else { continue };
        let asked = list(&field["when"]).iter().all(|when| {
            let given = when["key"].as_str().and_then(|key| answer.get(key));
            given.is_some_and(|given| (*given == when["value"]) == (when["op"] == "eq"))
        });
        if !asked {
            continue;
        }
        let name = field["title"].as_str().unwrap_or(key);
        let given = values.get(key).map(|value| value.trim()).filter(|value| !value.is_empty());
        let value = match (given, field["type"].as_str()) {
            (None, _) if field["hidden"] == true && !field["default"].is_null() => field["default"].clone(),
            (None, _) if field["required"] == true => bail!("{name} is needed."),
            (None, _) => continue,
            (Some(given), Some("boolean")) => json!(given == "true"),
            (Some(given), Some("number" | "integer")) => {
                json!(given.parse::<serde_json::Number>().with_context(|| format!("{name} has to be a number."))?)
            }
            (Some(given), _) => json!(given),
        };
        answer.insert(key.to_string(), value);
    }
    Ok(Value::Object(answer))
}

/// Signs in to the provider, or starts to on the page it answers with.
pub async fn start(environment: &Environment, sign_in: &ProviderSignIn) -> anyhow::Result<Started> {
    let lease = environment.opencode.lease(environment).await?;
    let integrations = integrations(&lease).await?;
    let integration = integrations.iter().find(|integration| integration["id"] == sign_in.id.as_str());
    let methods = integration.map(|integration| list(&integration["methods"])).unwrap_or_default();
    let chosen = |method: &&Value| match method["type"].as_str() {
        Some(KEY) => sign_in.method == KEY,
        Some("oauth" | "external") => method["id"] == sign_in.method.as_str(),
        _ => false,
    };
    let method = methods.iter().find(chosen).context("OpenCode no longer offers that way to sign in.")?;
    let kind = method["type"].as_str().unwrap_or_default();
    let mut body = json!({ "answer": answer(list(&method["form"]), &sign_in.values)? });
    if kind == KEY {
        let key = sign_in.values.get(KEY).map(|key| key.trim()).filter(|key| !key.is_empty());
        body["key"] = json!(key.context("Enter the API key.")?);
    } else {
        body["methodID"] = method["id"].clone();
    }
    let path = format!("{}/connect/{kind}", super::path_to("/api/integration", &sign_in.id));
    let answered = lease.post(&format!("{path}?{}", nowhere()), &body).await?;
    if kind != "oauth" {
        return Ok(Started::Done);
    }
    let attempt = &answered["data"];
    let id = attempt["attemptID"].as_str().context("OpenCode didn't start the sign-in.")?;
    let takes_code = attempt["mode"] == "code";
    let code = attempt["instructions"].as_str().and_then(page_code).filter(|_| !takes_code);
    let ends_with = match (takes_code || code.is_some(), attempt["paste"] == true) {
        (true, _) => SignInEnd::Code,
        (false, true) => SignInEnd::Address,
        (false, false) => SignInEnd::Nothing,
    };
    let url = attempt["url"].as_str().unwrap_or_default().to_string();
    let notice = attempt["notice"].as_str().map(String::from);
    Ok(Started::Page(Attempt { path: format!("{path}/{id}"), lease, takes_code, url, code, ends_with, notice }))
}

/// `ABCD-1234` of "Enter code: ABCD-1234".
fn page_code(instructions: &str) -> Option<String> {
    const SAYS: &str = "enter code:";
    let start = instructions.to_ascii_lowercase().find(SAYS)? + SAYS.len();
    instructions[start..].split_whitespace().next().map(String::from)
}

impl Attempt {
    /// Waits a while for the page to be done, once given the code or the address it ended with. An
    /// error that says to sign in again ended the attempt.
    pub async fn finish(&self, code: &str) -> anyhow::Result<()> {
        let code = code.trim();
        if !code.is_empty() {
            let path = format!("{}/complete?{}", self.path, nowhere());
            if let Err(error) = self.lease.post(&path, &json!({ "code": code })).await {
                match self.takes_code {
                    true => bail!("That code didn't work: {} Sign in again.", sentence(&error.to_string())),
                    false => bail!("{}", sentence(&error.to_string())),
                }
            }
        }
        let deadline = tokio::time::Instant::now() + FINISHES_WITHIN;
        loop {
            let status = self.lease.get(&format!("{}?{}", self.path, nowhere())).await;
            let status = status.context("The sign-in stopped. Sign in again.")?;
            match status["status"].as_str() {
                Some("complete") => return Ok(()),
                Some("failed") => {
                    let said = sentence(status["message"].as_str().unwrap_or_default());
                    bail!("{} Sign in again.", format!("OpenCode didn't sign in. {said}").trim());
                }
                Some("expired") => bail!("The page waited too long. Sign in again."),
                _ if tokio::time::Instant::now() >= deadline => {
                    bail!("OpenCode is still waiting. Finish on the page, then sign in.")
                }
                _ => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    }

    /// Lets go of the page. One that has finished already stays signed in.
    pub async fn cancel(&self) {
        let _ = self.lease.ask(Method::DELETE, &format!("{}?{}", self.path, nowhere()), None).await;
    }
}

fn sentence(said: &str) -> String {
    let said = said.trim();
    match said.is_empty() || said.ends_with(['.', '!', '?']) {
        true => said.to_string(),
        false => format!("{said}."),
    }
}

/// Forgets every sign-in of the provider that the account keeps.
pub async fn sign_out(server: &Server, provider: &str) -> anyhow::Result<()> {
    let integrations = integrations(server).await?;
    let connections = integrations.iter().filter(|integration| integration["id"] == provider);
    let kept = connections.flat_map(|integration| list(&integration["connections"]));
    for connection in kept.filter(|connection| connection["type"] == "credential") {
        let Some(id) = connection["id"].as_str() else { continue };
        let (status, answer) = server.ask(Method::DELETE, &format!("/api/credential/{id}"), None).await?;
        if status >= 400 {
            bail!("{}", refusal(status, &answer));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn integration(id: &str, name: &str, methods: Value, connections: Value) -> Value {
        json!({"id": id, "name": name, "methods": methods, "connections": connections})
    }

    #[test]
    fn providers_come_signed_in_first_then_popular_then_by_name() {
        let key = json!([{"type": "key"}, {"type": "env", "names": ["X"]}]);
        let mut mcp = integration("notes", "Notes", key.clone(), json!([]));
        mcp["metadata"] = json!({"source": "mcp"});
        let listed = listed(&[
            integration("zai", "Z.AI", key.clone(), json!([])),
            integration("acme", "acme", key.clone(), json!([])),
            integration("anthropic", "Anthropic", key.clone(), json!([])),
            integration("opencode-go", "OpenCode Go", key.clone(), json!([])),
            integration("groq", "Groq", key.clone(), json!([{"type": "env", "name": "GROQ_API_KEY"}])),
            integration(
                "xai",
                "xAI",
                key.clone(),
                json!([
                {"type": "credential", "id": "cred_1", "status": {"status": "needs_auth"}}]),
            ),
            integration("ambient", "Ambient", json!([{"type": "env", "names": ["Y"]}]), json!([])),
            mcp,
        ]);
        let shown: Vec<_> = listed.iter().map(|p| (p.id.as_str(), p.signed_in, p.signs_out)).collect();
        assert_eq!(
            shown,
            [
                ("groq", true, false),
                ("xai", false, true),
                ("anthropic", false, false),
                ("acme", false, false),
                ("zai", false, false),
            ]
        );
        assert_eq!(listed[0].methods.len(), 1, "a variable isn't a way to sign in here");
    }

    #[test]
    fn a_page_comes_before_a_key_with_the_fields_a_client_can_show() {
        let form = json!([
            {"key": "server", "type": "string", "hidden": true, "default": "https://x"},
            {"key": "kind", "type": "string", "title": "Kind", "required": true, "default": "cloud",
                "options": [{"value": "cloud", "label": "Cloud"}, {"value": "own", "label": "Your own"}]},
            {"key": "host", "type": "string", "title": "Host", "when": [{"key": "kind", "op": "eq", "value": "own"}]},
        ]);
        let odd = json!([{"key": "regions", "type": "multiselect", "options": []}]);
        let listed = listed(&[integration(
            "gitlab",
            "GitLab",
            json!([
                {"type": "key", "label": "Access token"},
                {"type": "oauth", "id": "page", "label": "GitLab account", "form": form},
                {"type": "oauth", "id": "odd", "label": "Odd", "form": odd},
                {"type": "command", "id": "command", "label": "Command", "command": ["x"]},
            ]),
            json!([]),
        )]);
        let [page, key] = <[SignInMethod; 2]>::try_from(listed[0].methods.clone()).unwrap();
        assert_eq!((page.id.as_str(), page.name.as_str(), page.opens_page), ("page", "GitLab account", true));
        let [kind, host] = <[SignInField; 2]>::try_from(page.fields).unwrap();
        assert_eq!((kind.value.as_str(), kind.options.len(), kind.required), ("cloud", 2, true));
        assert_eq!(host.only_when, Some(SignInCondition { key: "kind".into(), value: "own".into() }));
        assert_eq!((key.id.as_str(), key.name.as_str(), key.opens_page), ("key", "Access token", false));
        assert!(key.fields[0].secret && key.fields[0].required);
    }

    #[test]
    fn only_the_fields_asked_for_are_answered() {
        let form = json!([
            {"key": "server", "type": "string", "hidden": true, "default": "https://x"},
            {"key": "kind", "type": "string", "required": true},
            {"key": "host", "type": "string", "title": "Host", "required": true,
                "when": [{"key": "kind", "op": "eq", "value": "own"}]},
            {"key": "port", "type": "integer", "when": [{"key": "host", "op": "neq", "value": ""}]},
        ]);
        let filled = |values: &[(&str, &str)]| {
            let values = values.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
            answer(list(&form), &values).map_err(|error| error.to_string())
        };
        assert_eq!(filled(&[("kind", "cloud"), ("host", "h")]), Ok(json!({"server": "https://x", "kind": "cloud"})));
        let own = json!({"server": "https://x", "kind": "own", "host": "h", "port": 8443});
        assert_eq!(filled(&[("kind", "own"), ("host", " h "), ("port", "8443")]), Ok(own));
        assert_eq!(filled(&[("kind", "own")]), Err("Host is needed.".to_string()));
    }

    #[test]
    fn the_code_to_enter_is_read_from_the_instructions() {
        assert_eq!(page_code("Enter code: ABCD-1234").as_deref(), Some("ABCD-1234"));
        assert_eq!(page_code("Open https://x.ai on any device and enter code: 77-X").as_deref(), Some("77-X"));
        assert_eq!(page_code("Complete authorization in your browser."), None);
    }
}
