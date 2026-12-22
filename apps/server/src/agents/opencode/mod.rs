//! OpenCode, which runs as a server: `opencode serve` (server.rs) keeps every thread's sessions of
//! an account, and what stands in for a thread's process (link.rs) passes on to it the requests
//! written here, and what its sessions do to the parser.

pub mod account;
pub mod link;
pub mod parser;
pub mod server;
pub mod sign_in;
pub mod tools;
pub mod write;

use std::collections::HashMap;

use motile_protocol::wire::{Access, Approval, QUESTION_TOOL, SkillMention, Tokens};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{ModelUsage, Settings};
use link::{Command, Request};

/// The agent of OpenCode's own that the sessions run as: the one that does the work itself.
const AGENT: &str = "build";
/// How the ids of the messages Motile sends start, which OpenCode names them by from then on.
const MESSAGE: &str = "msg_motile_";
/// How the ids of the approvals start, by what OpenCode asks with.
const PERMISSION: &str = "permission:";
const FORM: &str = "form:";
/// How the id of the request that answers an approval starts, before the approval's.
const ANSWER: &str = "answer:";

/// The limit of OpenCode's free models. It goes on refusing the session it stopped after it has
/// reset, and says a later reset each time it is asked.
const FREE_LIMIT: &str = "provider.free-limit";

const DECLINED: &str = "The user declined this request.";
const DISMISSED: &str = "The user dismissed this question. Continue without an answer.";

/// A prompt on its way to the session, which the parser turns into requests, as it knows the
/// session. `settings` come with one that starts a turn.
#[derive(Serialize, Deserialize, Default)]
struct Next {
    prompt: String,
    id: String,
    skills: Vec<SkillMention>,
    settings: Option<NextSettings>,
}

#[derive(Serialize, Deserialize)]
struct NextSettings {
    model: Option<String>,
    effort: Option<String>,
    access: Access,
}

pub fn opening() -> String {
    ask(Request::new("hello", "GET", "/api/info"))
}

pub fn input(prompt: &str, skills: &[SkillMention], id: &str, settings: Settings) -> String {
    let settings = NextSettings {
        model: settings.model.map(String::from),
        effort: settings.effort.map(String::from),
        access: settings.access,
    };
    next(prompt, skills, id, Some(settings))
}

pub fn steer(prompt: &str, skills: &[SkillMention], id: &str) -> String {
    next(prompt, skills, id, None)
}

fn next(prompt: &str, skills: &[SkillMention], id: &str, settings: Option<NextSettings>) -> String {
    let next = Next { prompt: prompt.to_string(), id: id.to_string(), skills: skills.to_vec(), settings };
    Command::Tell { line: json!({ "next": next }) }.line()
}

pub fn stop() -> String {
    Command::Stop.line()
}

pub fn answer(approval: &Approval, allow: bool, answers: &HashMap<String, String>) -> Option<String> {
    if let Some(form) = approval.id.strip_prefix(FORM) {
        return answer_form(form, approval, allow, answers);
    }
    let (session, request) = approval.id.strip_prefix(PERMISSION)?.split_once('/')?;
    let reply = Request::new(
        &format!("{ANSWER}{}", approval.id),
        "POST",
        format!("/api/session/{session}/permission/{request}/reply"),
    );
    if allow {
        return Some(ask(reply.with(json!({ "decision": "once" }))));
    }
    // The agent is only told that its call failed, and would try again.
    let note = Request::new("note", "POST", format!("/api/session/{session}/synthetic"));
    let note = note.with(json!({"text": declined(approval), "delivery": "steer", "resume": false}));
    // With a message its turn goes on; without one it would end.
    Some(ask(note) + &ask(reply.with(json!({"decision": "reject", "message": DECLINED}))))
}

fn declined(approval: &Approval) -> String {
    let input: Value = serde_json::from_str(&approval.input).unwrap_or_default();
    let about = ["command", "file_path", "url"].into_iter().find_map(|key| input[key].as_str());
    let about = about.map(|about| format!(" ({about})")).unwrap_or_default();
    format!(
        "The user declined the {} request{about}. Do not retry it; continue without it or ask the user how to proceed.",
        approval.tool_name
    )
}

/// The answers to its questions, each by the label chosen or as the user wrote it.
fn answer_form(form: &str, approval: &Approval, allow: bool, answers: &HashMap<String, String>) -> Option<String> {
    let mut parts = form.splitn(3, '/');
    let (session, id, fields) = (parts.next()?, parts.next()?, parts.next()?);
    let path = format!("/api/session/{session}/form/{id}");
    let answers_form = format!("{ANSWER}{FORM}{session}/{id}");
    if !allow || approval.tool_name != QUESTION_TOOL {
        let path = format!("{path}?{}", query("message", DISMISSED));
        return Some(ask(Request::new(&answers_form, "DELETE", path)));
    }
    let fields: Vec<Value> = serde_json::from_str(fields).ok()?;
    let asked: Value = serde_json::from_str(&approval.input).ok()?;
    let mut given = Map::new();
    for (index, field) in fields.iter().enumerate() {
        let question = asked["questions"][index]["question"].as_str().unwrap_or_default();
        let Some(answer) = answers.get(question).filter(|answer| !answer.is_empty()) else { continue };
        let value = match field["multiple"] == true {
            true => json!(chosen(answer, &asked["questions"][index]["options"])),
            false => json!(answer),
        };
        given.insert(field["key"].as_str()?.to_string(), value);
    }
    Some(ask(Request::new(&answers_form, "POST", format!("{path}/reply")).with(json!({ "answer": given }))))
}

/// The options an answer names, which the clients join with commas, and what was written after them.
fn chosen<'a>(answer: &'a str, options: &Value) -> Vec<&'a str> {
    let options = options.as_array().map(Vec::as_slice).unwrap_or_default();
    let labels = options.iter().filter_map(|option| option["label"].as_str());
    let (mut parts, mut rest) = (Vec::new(), answer);
    while !rest.is_empty() {
        let after = |label: &str| rest.strip_prefix(label).filter(|after| after.is_empty() || after.starts_with(", "));
        let named = labels.clone().filter(|label| !label.is_empty() && after(label).is_some()).map(str::len).max();
        let (part, after) = rest.split_at(named.unwrap_or(rest.len()));
        parts.push(part);
        rest = after.strip_prefix(", ").unwrap_or(after);
    }
    parts
}

fn ask(request: Request) -> String {
    Command::Ask { requests: vec![request] }.line()
}

/// The query that says which folder a request is about.
fn location(folder: &str) -> String {
    query("location[directory]", folder)
}

/// The path with `id` as its last part, whatever is in it: some providers are known by an address.
fn path_to(path: &str, id: &str) -> String {
    let Ok(mut url) = reqwest::Url::parse(&format!("http://opencode{path}")) else { return path.to_string() };
    let _ = url.path_segments_mut().map(|mut parts| {
        parts.push(id);
    });
    url.path().to_string()
}

fn query(name: &str, value: &str) -> String {
    let url = reqwest::Url::parse_with_params("http://opencode", [(name, value)]);
    url.ok().and_then(|url| url.query().map(String::from)).unwrap_or_default()
}

/// `openai/gpt-6` of a model as OpenCode says it, which is what the clients know it by.
fn model_id(model: &Value) -> Option<String> {
    Some(format!("{}/{}", model["providerID"].as_str()?, model["id"].as_str()?))
}

/// The model as OpenCode takes it. A provider's name has no `/`, and a model's may.
fn model_ref(id: &str, variant: Option<&str>) -> Option<Value> {
    let (provider, model) = id.split_once('/').filter(|(provider, model)| !provider.is_empty() && !model.is_empty())?;
    let mut model = json!({"providerID": provider, "id": model});
    if let Some(variant) = variant {
        model["variant"] = json!(variant);
    }
    Some(model)
}

/// What a step, or a compaction, took of the model, when it took anything.
fn usage(model: &str, step: &Value) -> Option<ModelUsage> {
    let tokens = &step["tokens"];
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    let tokens = Tokens {
        input: count(&tokens["input"]),
        cache_read: count(&tokens["cache"]["read"]),
        cache_write: count(&tokens["cache"]["write"]),
        output: count(&tokens["output"]) + count(&tokens["reasoning"]),
    };
    let any = tokens != Tokens::default();
    any.then(|| ModelUsage { model: model.to_string(), tokens, cost_usd: step["cost"].as_f64() })
}

/// When the usage limit that a turn failed at resets, if it says. `None` when it failed for
/// something else, as with a balance that ran out, which waiting doesn't help.
fn limit_reset(error: &Value) -> Option<Option<f64>> {
    const LIMITS: [&str; 8] = [
        FREE_LIMIT,
        "provider.quota",
        "provider.rate-limit",
        "provider.go-limit",
        "provider.chatgpt-limit",
        "provider.chatgpt-workspace-limit",
        "provider.budget-limit",
        "provider.model-budget-limit",
    ];
    let kind = error["type"].as_str().unwrap_or_default();
    let message = error["message"].as_str().unwrap_or_default();
    let named = LIMITS.contains(&kind) && !(kind == "provider.quota" && error["status"] == 402);
    if !named && !(message.starts_with("You've hit your ") && message.contains("limit")) {
        return None;
    }
    if blocks_session(error) {
        return Some(None);
    }
    let body = &error["response"]["body"];
    let body = body.as_str().and_then(|body| serde_json::from_str::<Value>(body).ok()).unwrap_or_else(|| body.clone());
    let in_body = body["error"]["resets_at"].as_f64();
    let in_message = message.split_once("Resets at ").and_then(|(_, at)| {
        let at = at.split_whitespace().next()?.trim_end_matches('.');
        chrono::DateTime::parse_from_rfc3339(at).ok().map(|at| at.timestamp() as f64)
    });
    let after = error["retryAfterMs"].as_f64().map(|after| motile_protocol::now() + after / 1000.0);
    Some(in_body.or(in_message).or(after))
}

/// Whether the session that failed takes no more turns, though a new one would.
fn blocks_session(error: &Value) -> bool {
    error["type"] == FREE_LIMIT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requests(lines: &str) -> Vec<Request> {
        let asked = lines.lines().map(|line| match serde_json::from_str(line).unwrap() {
            Command::Ask { requests } => requests,
            other => panic!("{other:?}"),
        });
        asked.flatten().collect()
    }

    #[test]
    fn an_approval_is_allowed_once_or_declined_with_a_reason() {
        let input = json!({"command": "rm -r build"}).to_string();
        let approval = Approval { id: "permission:ses_1/per_2".into(), tool_name: "Bash".into(), input };
        let answered = |allow| requests(&answer(&approval, allow, &HashMap::new()).unwrap());
        let [allowed] = answered(true).try_into().unwrap();
        assert_eq!(allowed.path, "/api/session/ses_1/permission/per_2/reply");
        assert_eq!(allowed.body, json!({"decision": "once"}));
        let [told, declined] = answered(false).try_into().unwrap();
        assert_eq!(told.path, "/api/session/ses_1/synthetic");
        assert!(told.body["text"].as_str().unwrap().starts_with("The user declined the Bash request (rm -r build)."));
        assert_eq!(declined.body, json!({"decision": "reject", "message": DECLINED}));
    }

    #[test]
    fn questions_are_answered_by_field() {
        let fields = r#"[{"key":"q0","multiple":false},{"key":"q1","multiple":true},{"key":"q2","multiple":false}]"#;
        let sizes = json!([{"label": "S"}, {"label": "M"}, {"label": "M, slim"}]);
        let questions = json!({"questions": [{"question": "Colour?"}, {"question": "Sizes?", "options": sizes}, {"question": "Else?"}]});
        let approval = Approval {
            id: format!("form:ses_1/frm_2/{fields}"),
            tool_name: QUESTION_TOOL.into(),
            input: questions.to_string(),
        };
        let given = [("Colour?", "Red/blue"), ("Sizes?", "S, M, slim, or XL, if any")]
            .map(|(asked, said)| (asked.into(), said.into()));
        let replied = requests(&answer(&approval, true, &given.into()).unwrap()).remove(0);
        assert_eq!(replied.path, "/api/session/ses_1/form/frm_2/reply");
        assert_eq!(replied.body, json!({"answer": {"q0": "Red/blue", "q1": ["S", "M, slim", "or XL, if any"]}}));

        let dismissed = requests(&answer(&approval, false, &HashMap::new()).unwrap()).remove(0);
        assert_eq!(dismissed.method, "DELETE");
        assert!(dismissed.path.starts_with("/api/session/ses_1/form/frm_2?message=The+user+dismissed"));
    }

    #[test]
    fn a_models_provider_is_what_comes_before_the_first_slash() {
        let model = json!({"providerID": "openrouter", "id": "z-ai/glm-5"});
        assert_eq!(model_id(&model).as_deref(), Some("openrouter/z-ai/glm-5"));
        let back = json!({"providerID": "openrouter", "id": "z-ai/glm-5", "variant": "high"});
        assert_eq!(model_ref("openrouter/z-ai/glm-5", Some("high")), Some(back));
        assert_eq!(model_ref("sonnet", None), None);
    }

    #[test]
    fn a_usage_limit_is_told_from_other_failures_with_its_reset() {
        let quota = |status: u64| json!({"type": "provider.quota", "message": "Out", "status": status});
        assert_eq!(limit_reset(&quota(429)), Some(None));
        assert_eq!(limit_reset(&quota(402)), None, "a balance that ran out");
        let said = json!({"type": "provider.unknown",
            "message": "You've hit your weekly limit. Resets at 2026-12-24T00:00:00.000Z."});
        assert_eq!(limit_reset(&said), Some(Some(1_798_070_400.0)));
        let body = json!({"error": {"resets_at": 1_798_000_000}}).to_string();
        let answered = json!({"type": "provider.chatgpt-limit", "message": "", "response": {"body": body}});
        assert_eq!(limit_reset(&answered), Some(Some(1_798_000_000.0)));
        assert_eq!(limit_reset(&json!({"type": "provider.auth", "message": "No key"})), None);
        let free =
            json!({"type": "provider.free-limit", "message": "Free usage limit reached.", "retryAfterMs": 60_000});
        assert_eq!(limit_reset(&free), Some(None), "the reset it says moves");
    }
}
