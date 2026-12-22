//! What an account of OpenCode offers and is signed in to, as its server lists it.

use std::path::Path;
use std::time::Duration;

use motile_protocol::wire::{Agent, AgentLimits, LimitWindow, ModelInfo, Skill, SkillSource};
use reqwest::Method;
use serde_json::Value;

use super::server::Server;
use super::{location, model_id};
use crate::agents::environment::Environment;

/// How long the server gets to read its settings before what it lists is taken to be empty.
const FILLS_WITHIN: Duration = Duration::from_secs(10);
const SESSION_SECS: u64 = 5 * 3600;
const WEEK_SECS: u64 = 7 * 86400;

/// The folder an account's own questions are about, outside any project.
pub fn nowhere() -> String {
    location(&std::env::temp_dir().to_string_lossy())
}

pub fn is_nowhere(folder: &str) -> bool {
    let real = |path: &Path| crate::platform::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    real(Path::new(folder)) == real(&std::env::temp_dir())
}

/// The models the account's providers have, those of the one OpenCode runs by default first.
/// `None` when it doesn't answer, or has read no settings yet.
pub async fn models(environment: &Environment) -> Option<Vec<ModelInfo>> {
    let server = leased(environment).await?;
    let at = nowhere();
    let models = server.get_filled(&format!("/api/model?{at}"), FILLS_WITHIN).await.ok()?;
    let providers = server.get(&format!("/api/provider?{at}")).await.ok()?;
    let default = server.get(&format!("/api/model/default?{at}")).await.unwrap_or_default();
    Some(listed(&models, &providers, &default)).filter(|models| !models.is_empty())
}

async fn leased(environment: &Environment) -> Option<super::server::Lease> {
    let leased = environment.opencode.lease(environment).await;
    leased.inspect_err(|error| tracing::warn!("OpenCode didn't start: {error:#}")).ok()
}

/// The models that can do an agent's work, by provider, each one's newest first.
fn listed(models: &Value, providers: &Value, default: &Value) -> Vec<ModelInfo> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let provider_name = |id: &str| {
        let named = list(providers).into_iter().find(|provider| provider["id"] == id);
        named.and_then(|provider| provider["name"].as_str().map(String::from)).unwrap_or_else(|| id.to_string())
    };
    let mut order: Vec<String> = Vec::new();
    let mut found: Vec<Value> = list(models)
        .into_iter()
        .filter(|model| model["enabled"] != false && model["capabilities"]["tools"] != false)
        .filter(|model| model["type"].as_str().is_none_or(|kind| kind == "chat"))
        .collect();
    for model in std::iter::once(default).chain(&found) {
        let Some(provider) = model["providerID"].as_str() else { continue };
        if !order.iter().any(|known| known == provider) {
            order.push(provider.to_string());
        }
    }
    let default = model_id(default);
    found.sort_by_key(|model| {
        let provider = order.iter().position(|provider| model["providerID"] == provider.as_str());
        let released = model["time"]["released"].as_i64().unwrap_or_default();
        (provider, model_id(model) != default, std::cmp::Reverse(released))
    });
    let info = |model: &Value| {
        let id = model_id(model)?;
        let variants = list(&model["variants"]);
        let efforts = variants.iter().filter_map(|variant| variant["id"].as_str()).filter(|id| *id != "default");
        Some(ModelInfo {
            name: model["name"].as_str().filter(|name| !name.is_empty()).unwrap_or(&id).to_string(),
            agent: Agent::OpenCode,
            account: String::new(),
            efforts: efforts.map(String::from).collect(),
            default_effort: None,
            contexts: Vec::new(),
            provider: Some(provider_name(model["providerID"].as_str()?)),
            id,
        })
    };
    found.iter().filter_map(info).collect()
}

/// The skills it finds in `folder`. A message starts one by its id.
pub async fn skills(environment: &Environment, folder: &Path) -> Option<Vec<Skill>> {
    let server = leased(environment).await?;
    let at = location(&folder.to_string_lossy());
    // Once a folder has models, it has read its settings and its skills.
    server.get_filled(&format!("/api/model?{at}"), FILLS_WITHIN).await.ok()?;
    let skills = server.get(&format!("/api/skill?{at}")).await.ok()?;
    let real = crate::platform::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let skill = |skill: &Value| {
        let name = skill["id"].as_str()?.to_string();
        let path = Path::new(skill["path"].as_str().unwrap_or_default());
        let source = match path {
            path if path.starts_with("skill://") || !path.is_absolute() => SkillSource::System,
            path if path.starts_with(folder) || path.starts_with(&real) => SkillSource::Project,
            _ => SkillSource::Personal,
        };
        let label = skill["name"].as_str().filter(|label| !label.is_empty()).unwrap_or(&name).to_string();
        let description = skill["description"].as_str().unwrap_or_default().to_string();
        Some(Skill { name, label, description, source })
    };
    let listed = skills.as_array()?.iter().filter_map(skill);
    Some(listed.chain([crate::agents::skills::compact_command()]).collect())
}

/// OpenCode Go's windows: what its usage calls them, what the clients show, and how long they are.
const GO: [(&str, &str, Option<u64>); 3] =
    [("rolling", "Session", Some(SESSION_SECS)), ("weekly", "Weekly", Some(WEEK_SECS)), ("monthly", "Monthly", None)];

/// The names of the providers it is signed in to, if any.
pub async fn signed_in(environment: &Environment) -> anyhow::Result<Option<String>> {
    let server = environment.opencode.lease(environment).await?;
    let names: Vec<String> =
        super::sign_in::providers(&server).await?.into_iter().filter(|p| p.signed_in).map(|p| p.name).collect();
    Ok((!names.is_empty()).then(|| names.join(", ")))
}

/// How much of OpenCode's own plan and budgets is used. `None` without either.
pub async fn limits(environment: &Environment) -> anyhow::Result<Option<AgentLimits>> {
    let server = environment.opencode.lease(environment).await?;
    let (status, answer) = ask_limits(&server).await?;
    match status {
        404 | 405 => return Ok(None),
        400.. => anyhow::bail!("{}", super::server::refusal(status, &answer)),
        _ => {}
    }
    let windows = windows(&answer["data"]);
    if windows.is_empty() {
        return Ok(None);
    }
    Ok(Some(AgentLimits {
        agent: Agent::OpenCode,
        account_name: String::new(),
        account: None,
        plan: answer["data"]["go"].is_object().then(|| "Go".to_string()),
        windows,
        resets: vec![],
        error: None,
        next_account: None,
    }))
}

async fn ask_limits(server: &Server) -> anyhow::Result<super::server::Answer> {
    server.ask(Method::GET, &format!("/api/experimental/usage/limits?{}", nowhere()), None).await
}

/// Whether the window is one of OpenCode Go's, and not a budget of the user's.
pub fn is_of_go(window: &LimitWindow) -> bool {
    GO.iter().any(|(_, label, _)| *label == window.label)
}

fn windows(usage: &Value) -> Vec<LimitWindow> {
    let window = |label: String, used_percent: f64, resets_at: &Value, window_secs| LimitWindow {
        label,
        used_percent: used_percent.clamp(0.0, 100.0),
        resets_at: resets_at.as_f64().map(|at| at / 1000.0),
        window_secs,
        warning: false,
    };
    let plan = GO.into_iter().filter_map(|(key, label, secs)| {
        let meter = &usage["go"][key];
        let used = if meter["limited"] == true { 100.0 } else { meter["percent"].as_f64()? };
        Some(window(label.to_string(), used, &meter["resetsAt"], secs))
    });
    let budgets = usage["budgets"].as_array().map(Vec::as_slice).unwrap_or_default();
    let budgets = budgets.iter().filter_map(|budget| {
        let (spent, limit) = (budget["spent"].as_f64()?, budget["limit"].as_f64()?);
        let shared = budget["shared"] == true || budget["scope"] == "combined";
        let models = budget["models"].as_array().map(Vec::as_slice).unwrap_or_default();
        let names: Vec<&str> = models.iter().filter_map(|model| model["name"].as_str()).collect();
        let kind = if shared { "Shared budget" } else { "Budget" };
        let label = match budget["coverage"] == "all" || names.is_empty() {
            true => kind.to_string(),
            false => format!("{kind} · {}", names.join(", ")),
        };
        let used = if limit <= 0.0 { 100.0 } else { spent / limit * 100.0 };
        Some(window(label, used, &budget["resetsAt"], None))
    });
    plan.chain(budgets).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn models_are_listed_by_provider_with_the_default_ones_first() {
        let model = |provider: &str, id: &str, released: u64| {
            json!({"providerID": provider, "id": id, "name": id.to_uppercase(), "type": "chat", "enabled": true,
                "capabilities": {"tools": true}, "variants": [{"id": "low"}, {"id": "default"}, {"id": "high"}],
                "time": {"released": released}})
        };
        let mut image = model("openai", "image", 9);
        image["type"] = json!("image");
        let mut plain = model("openai", "plain", 9);
        plain["capabilities"]["tools"] = json!(false);
        let mut off = model("openai", "off", 9);
        off["enabled"] = json!(false);
        let models = json!([
            model("opencode", "pickle", 1),
            model("openai", "gpt-5", 1),
            model("openai", "gpt-6", 2),
            model("openai", "gpt-6-mini", 3),
            image,
            plain,
            off,
        ]);
        let providers = json!([{"id": "openai", "name": "OpenAI"}]);
        let listed = listed(&models, &providers, &model("openai", "gpt-6", 2));
        let ids: Vec<&str> = listed.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["openai/gpt-6", "openai/gpt-6-mini", "openai/gpt-5", "opencode/pickle"]);
        assert_eq!(listed[0].provider.as_deref(), Some("OpenAI"));
        assert_eq!(listed[3].provider.as_deref(), Some("opencode"));
        assert_eq!(listed[0].efforts, ["low", "high"]);
    }

    #[test]
    fn the_plans_windows_and_the_budgets_are_its_limits() {
        let meter = |percent: f64, limited: bool| json!({"percent": percent, "limited": limited, "resetsAt": 2000});
        let budget = json!({"limit": 20.0, "spent": 5.0, "scope": "each", "shared": true, "coverage": "models",
            "models": [{"name": "GLM 5"}], "resetsAt": 4000});
        let usage = json!({"go": {"rolling": meter(12.0, false), "weekly": meter(99.0, true), "monthly": meter(3.0, false)},
            "budgets": [budget]});
        let windows = windows(&usage);
        let shown: Vec<_> = windows.iter().map(|w| (w.label.as_str(), w.used_percent, w.resets_at)).collect();
        assert_eq!(
            shown,
            [
                ("Session", 12.0, Some(2.0)),
                ("Weekly", 100.0, Some(2.0)),
                ("Monthly", 3.0, Some(2.0)),
                ("Shared budget · GLM 5", 25.0, Some(4.0)),
            ]
        );
        let of_go: Vec<bool> = windows.iter().map(is_of_go).collect();
        assert_eq!(of_go, [true, true, true, false]);
        assert!(super::windows(&Value::Null).is_empty());
    }
}
