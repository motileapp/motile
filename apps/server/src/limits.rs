//! How much of their plans the agents' accounts have used, as their CLIs say: `codex app-server`
//! answers `account/read` and `account/rateLimits/read`, and Claude Code answers the `initialize`
//! and `get_usage` control requests. Neither spends tokens. Claude's resets are asked of Claude.
//! Antigravity's limits aren't read: Google's terms don't allow other apps to. OpenCode says its own
//! plan's, and nothing of its other providers'.

use motile_protocol::gateway_wire::GatewayAccount;
use motile_protocol::wire::{Agent, AgentAccount, AgentLimits, LimitWindow};
use serde_json::{Value, json};

use crate::agents::environment::Environment;
use crate::agents::{antigravity, ask, opencode};

const SESSION_SECS: u64 = 5 * 3600;
const WEEK_SECS: u64 = 7 * 86400;
pub(crate) const CLAUDE_ARGUMENTS: [&str; 3] = ["--settings", r#"{"disableAllHooks":true}"#, "--strict-mcp-config"];

/// What each account of the installed agents has used, each read in its own environment.
pub async fn read(accounts: Vec<(AgentAccount, Environment)>) -> Vec<AgentLimits> {
    let reads: Vec<_> = accounts
        .into_iter()
        .map(|(account, environment)| tokio::spawn(async move { read_account(&account, &environment).await }))
        .collect();
    let mut read = Vec::new();
    for task in reads {
        read.extend(task.await.ok().flatten());
    }
    read
}

/// The new read, with what an account said last time kept for it where it couldn't be read now.
pub fn kept(read: Vec<AgentLimits>, before: &[AgentLimits]) -> Vec<AgentLimits> {
    read.into_iter()
        .map(|limits| {
            let Some(error) = limits.error.clone() else { return limits };
            let same = |last: &&AgentLimits| last.agent == limits.agent && last.account_name == limits.account_name;
            let last = before.iter().filter(same).find(|last| last.error.is_none());
            let Some(last) = last else { return limits };
            AgentLimits { error: Some(error), ..last.clone() }
        })
        .collect()
}

/// What the gateway's pool has used, as the account a new thread of the Gateway account's agent would
/// start on read it, under the account's name.
pub fn pooled(account: &AgentAccount, read: anyhow::Result<Option<AgentLimits>>) -> AgentLimits {
    let failed = |error: String| AgentLimits {
        agent: account.agent,
        account_name: account.name.clone(),
        account: None,
        plan: None,
        windows: vec![],
        resets: vec![],
        error: Some(error),
        next_account: None,
    };
    match read {
        Ok(Some(limits)) => AgentLimits { agent: account.agent, account_name: account.name.clone(), ..limits },
        Ok(None) => failed(format!(
            "Your gateway has no {} account that takes threads.",
            crate::agent_accounts::agent_name(account.agent)
        )),
        Err(error) => failed(motile_protocol::error_text(&error)),
    }
}

/// What the gateway's account a Gateway account is pinned to has used, as the gateway last listed it.
pub fn pinned(account: &AgentAccount, pooled: Option<&GatewayAccount>) -> AgentLimits {
    let read = pooled.map(|pooled| AgentLimits {
        agent: account.agent,
        account_name: account.name.clone(),
        account: pooled.email.clone(),
        plan: pooled.plan.clone(),
        windows: pooled.windows.clone(),
        resets: pooled.resets.clone(),
        error: None,
        next_account: None,
    });
    read.unwrap_or_else(|| AgentLimits {
        agent: account.agent,
        account_name: account.name.clone(),
        account: None,
        plan: None,
        windows: vec![],
        resets: vec![],
        error: Some("This account is no longer on your gateway.".to_string()),
        next_account: None,
    })
}

async fn read_account(account: &AgentAccount, environment: &Environment) -> Option<AgentLimits> {
    let agent = account.agent;
    environment.executable(agent)?;
    let read = match agent {
        Agent::Claude => read_claude(environment).await,
        Agent::Codex => read_codex(environment).await,
        Agent::Antigravity => return None,
        // Nothing to say without a sign-in to OpenCode itself, which isn't worth a server.
        Agent::OpenCode if !signed_in_to_opencode(account) => return None,
        Agent::OpenCode => match opencode::account::limits(environment).await {
            Ok(None) => return None,
            Ok(Some(limits)) => Ok(AgentLimits { account: account.email.clone(), ..limits }),
            Err(error) => Err(error),
        },
    };
    let read = read.map(|limits| AgentLimits { account_name: account.name.clone(), ..limits });
    Some(read.unwrap_or_else(|error| AgentLimits {
        agent,
        account_name: account.name.clone(),
        account: None,
        plan: None,
        windows: vec![],
        resets: vec![],
        error: Some(motile_protocol::error_text(&error)),
        next_account: None,
    }))
}

/// An OpenCode account keeps the names of the providers it is signed in to as who it is.
fn signed_in_to_opencode(account: &AgentAccount) -> bool {
    account.email.as_deref().is_some_and(|names| names.split(", ").any(|name| name.starts_with("OpenCode")))
}

async fn read_claude(environment: &Environment) -> anyhow::Result<AgentLimits> {
    let answers = ask::claude(environment, &CLAUDE_ARGUMENTS, &["initialize", "get_usage"]).await?;
    let account = answers.get("initialize").cloned().unwrap_or(Ok(Value::Null)).unwrap_or_default();
    let usage = answers.get("get_usage").cloned().unwrap_or_else(|| Err("Claude Code didn't say".to_string()));
    let mut limits = claude_limits(&account["account"], usage);
    if limits.error.is_none() && !limits.windows.is_empty() {
        limits.resets = crate::resets::claude(environment).await;
    }
    Ok(limits)
}

/// Who is signed in to `agent` in `environment`, and their plan.
pub async fn login(agent: Agent, environment: &Environment) -> anyhow::Result<(Option<String>, Option<String>)> {
    match agent {
        Agent::Claude => claude_login(environment).await,
        Agent::Codex => codex_login(environment).await,
        Agent::Antigravity => antigravity_login(environment).await,
        Agent::OpenCode => Ok((opencode::account::signed_in(environment).await?, None)),
    }
}

/// Antigravity's ACP server says the plan of who is signed in, and `agy login --status` who it is.
async fn antigravity_login(environment: &Environment) -> anyhow::Result<(Option<String>, Option<String>)> {
    let (_, signed_in) = ask::Acp::signed_in(environment).await?;
    Ok((antigravity_email(environment).await, antigravity::plan(&signed_in)))
}

/// Who `agy login --status` says is signed in to an Antigravity account, when it says.
async fn antigravity_email(environment: &Environment) -> Option<String> {
    antigravity::signed_in_as(environment)
        .await
        .inspect_err(|error| tracing::warn!("Antigravity didn't say who is signed in: {error:#}"))
        .ok()
        .flatten()
}

/// Who is signed in to an Antigravity account and their plan, as its ACP server answered signing in
/// (`authenticated`, `None` when it didn't sign in) and `agy login --status` says. What they can't
/// say now stays as the account had it. `None` when nothing is known to have changed.
pub async fn antigravity_signed_in(
    account: &AgentAccount,
    environment: &Environment,
    authenticated: Option<&Value>,
) -> Option<(Option<String>, Option<String>)> {
    let said = antigravity::signed_in_as(environment)
        .await
        .inspect_err(|error| tracing::debug!("Antigravity didn't say who is signed in to {}: {error:#}", account.id))
        .ok();
    match (authenticated, said) {
        (Some(authenticated), said) => Some((
            said.flatten().or_else(|| account.email.clone()),
            antigravity::plan(authenticated).or_else(|| account.plan.clone()),
        )),
        (None, Some(None)) => Some((None, None)),
        (None, _) => None,
    }
}

async fn codex_login(environment: &Environment) -> anyhow::Result<(Option<String>, Option<String>)> {
    let answers = ask::codex(environment, &[("account/read", json!({}))]).await?;
    let answer = answers.get("account/read").cloned().ok_or_else(|| anyhow::anyhow!("Codex didn't say"))?;
    let account = &answer.map_err(anyhow::Error::msg)?["account"];
    Ok((account["email"].as_str().map(String::from), account["planType"].as_str().map(codex_plan)))
}

async fn claude_login(environment: &Environment) -> anyhow::Result<(Option<String>, Option<String>)> {
    let answers = ask::claude(environment, &CLAUDE_ARGUMENTS, &["initialize"]).await?;
    let answer = answers.get("initialize").cloned().ok_or_else(|| anyhow::anyhow!("Claude Code didn't say"))?;
    let account = &answer.map_err(anyhow::Error::msg)?["account"];
    Ok((account["email"].as_str().map(String::from), claude_plan(account)))
}

fn claude_plan(account: &Value) -> Option<String> {
    account["subscriptionType"].as_str().map(|plan| plan.trim_start_matches("Claude ").to_string())
}

/// Who `account` is with what `usage` says, or with why it couldn't be read.
fn claude_limits(account: &Value, usage: Result<Value, String>) -> AgentLimits {
    let mut read = AgentLimits {
        agent: Agent::Claude,
        account_name: String::new(),
        account: account["email"].as_str().map(String::from),
        plan: claude_plan(account),
        windows: vec![],
        resets: vec![],
        error: None,
        next_account: None,
    };
    let usage = match usage {
        Ok(usage) => usage,
        Err(error) => return AgentLimits { error: Some(error), ..read },
    };
    read.plan = read.plan.or_else(|| usage["subscription_type"].as_str().map(capitalized));
    if usage["rate_limits_available"] != false {
        read.windows = claude_windows(&usage["rate_limits"]);
    }
    read
}

fn claude_windows(limits: &Value) -> Vec<LimitWindow> {
    let Some(listed) = limits["limits"].as_array() else {
        let windows = [("five_hour", "Session", SESSION_SECS), ("seven_day", "Weekly", WEEK_SECS)];
        let windows =
            windows.iter().filter_map(|(key, label, secs)| claude_window(&limits[key], label, *secs, "utilization"));
        // Some accounts are told a model's own week apart from the list, which they aren't given.
        let models = limits["model_scoped"].as_array().into_iter().flatten().filter_map(|limit| {
            let label = format!("Weekly · {}", limit["display_name"].as_str()?);
            claude_window(limit, &label, WEEK_SECS, "utilization")
        });
        return windows.chain(models).collect();
    };
    listed
        .iter()
        .filter_map(|limit| {
            let (label, secs) = match limit["group"].as_str()? {
                "session" => ("Session", SESSION_SECS),
                "weekly" => ("Weekly", WEEK_SECS),
                _ => return None,
            };
            let label = match limit["scope"]["model"]["display_name"].as_str() {
                Some(model) => format!("{label} · {model}"),
                None => label.to_string(),
            };
            let mut window = claude_window(limit, &label, secs, "percent")?;
            window.warning = limit["severity"].as_str().is_some_and(|severity| severity != "normal");
            Some(window)
        })
        .collect()
}

fn claude_window(limit: &Value, label: &str, secs: u64, used: &str) -> Option<LimitWindow> {
    let resets_at = limit["resets_at"].as_str().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
    Some(LimitWindow {
        label: label.to_string(),
        used_percent: limit[used].as_f64()?,
        resets_at: resets_at.map(|at| at.timestamp() as f64),
        window_secs: Some(secs),
        warning: false,
    })
}

async fn read_codex(environment: &Environment) -> anyhow::Result<AgentLimits> {
    let requests = [("account/read", json!({})), ("account/rateLimits/read", Value::Null)];
    let answers = ask::codex(environment, &requests).await?;
    let account = answers.get("account/read").cloned().ok_or_else(|| anyhow::anyhow!("Codex didn't say"))?;
    let account = account.map_err(anyhow::Error::msg)?;
    let limits = answers.get("account/rateLimits/read").cloned().unwrap_or(Ok(Value::Null));
    Ok(codex_limits(&account["account"], limits))
}

/// Who `account` is with what `limits` says, or with why it couldn't be read.
fn codex_limits(account: &Value, limits: Result<Value, String>) -> AgentLimits {
    let plan = account["planType"].as_str().map(codex_plan);
    let mut read = AgentLimits {
        agent: Agent::Codex,
        account_name: String::new(),
        account: account["email"].as_str().map(String::from),
        plan,
        windows: vec![],
        resets: vec![],
        error: None,
        next_account: None,
    };
    if account["type"] != "chatgpt" {
        return read;
    }
    let limits = match limits {
        Ok(limits) => limits,
        Err(error) => return AgentLimits { error: Some(error), ..read },
    };
    let snapshot = match &limits["rateLimitsByLimitId"]["codex"] {
        Value::Null => &limits["rateLimits"],
        codex => codex,
    };
    read.windows = ["primary", "secondary"].iter().filter_map(|key| codex_window(&snapshot[key])).collect();
    read.resets = motile_protocol::resets::codex(&limits["rateLimitResetCredits"]);
    read
}

fn codex_window(window: &Value) -> Option<LimitWindow> {
    let minutes = window["windowDurationMins"].as_u64();
    let label = match minutes {
        Some(minutes) if minutes <= 24 * 60 => "Session",
        Some(minutes) if minutes <= 7 * 24 * 60 => "Weekly",
        Some(_) => "Monthly",
        None => "Limit",
    };
    Some(LimitWindow {
        label: label.to_string(),
        used_percent: window["usedPercent"].as_f64()?,
        resets_at: window["resetsAt"].as_f64(),
        window_secs: minutes.map(|minutes| minutes * 60),
        warning: false,
    })
}

fn codex_plan(plan: &str) -> String {
    match plan {
        "prolite" => "Pro Lite".to_string(),
        "promax" => "Pro Max".to_string(),
        plan => capitalized(&plan.replace('_', " ")),
    }
}

fn capitalized(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map(|first| first.to_uppercase().chain(characters).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gateway_accounts_limits_are_the_next_gateway_accounts_under_its_own_name() {
        let account = crate::agent_accounts::gateway_account(Agent::Codex, std::path::Path::new("/data/gateway"));
        let window = LimitWindow {
            label: "Session".into(),
            used_percent: 30.0,
            resets_at: None,
            window_secs: Some(SESSION_SECS),
            warning: false,
        };
        let next = AgentLimits {
            agent: Agent::Codex,
            account_name: "work@example.com".into(),
            account: Some("work@example.com".into()),
            plan: Some("Pro".into()),
            windows: vec![window.clone()],
            resets: motile_protocol::resets::codex(&json!({"available_count": 1})),
            error: None,
            next_account: None,
        };
        let read = pooled(&account, Ok(Some(next)));
        assert_eq!((read.account_name.as_str(), read.plan.as_deref()), ("Gateway", Some("Pro")));
        assert_eq!(read.windows, [window]);
        let none = pooled(&account, Ok(None));
        assert_eq!(none.account_name, "Gateway");
        assert!(none.error.unwrap().contains("no Codex account"));
        let failed = pooled(&account, Err(anyhow::anyhow!("Your gateway didn't answer.")));
        assert_eq!(failed.error.as_deref(), Some("Your gateway didn't answer."));
    }

    #[test]
    fn claude_code_limits_are_read_from_its_list_with_a_model_s_own() {
        let account = json!({"email": "a@b.c", "subscriptionType": "Claude Max"});
        let usage = json!({"rate_limits_available": true, "rate_limits": {"limits": [
            {"kind": "session", "group": "session", "percent": 13, "resets_at": "2026-10-06T20:30:00+00:00", "severity": "normal", "scope": null},
            {"kind": "weekly_scoped", "group": "weekly", "percent": 79, "resets_at": "2026-10-12T04:00:00+00:00", "severity": "warning",
             "scope": {"model": {"display_name": "Fable"}}}
        ]}});
        let limits = claude_limits(&account, Ok(usage));
        assert_eq!(limits.account.as_deref(), Some("a@b.c"));
        assert_eq!(limits.plan.as_deref(), Some("Max"));
        let session = &limits.windows[0];
        assert_eq!((session.label.as_str(), session.used_percent, session.warning), ("Session", 13.0, false));
        assert_eq!(session.resets_at, Some(1791318600.0));
        assert_eq!(session.window_secs, Some(SESSION_SECS));
        let fable = &limits.windows[1];
        assert_eq!((fable.label.as_str(), fable.used_percent, fable.warning), ("Weekly · Fable", 79.0, true));
    }

    #[test]
    fn claude_code_without_its_list_has_its_models_own_weeks_too() {
        let usage = json!({"subscription_type": "team", "rate_limits": {
            "five_hour": {"utilization": 90, "resets_at": "2026-11-02T20:30:00+00:00"},
            "seven_day": {"utilization": 0, "resets_at": "2026-11-03T07:00:00+00:00"},
            "model_scoped": [{"display_name": "Fable", "utilization": 12, "resets_at": "2026-11-03T07:00:00+00:00"}]
        }});
        let limits = claude_limits(&Value::Null, Ok(usage));
        let labels: Vec<_> = limits.windows.iter().map(|window| (window.label.as_str(), window.used_percent)).collect();
        assert_eq!(labels, [("Session", 90.0), ("Weekly", 0.0), ("Weekly · Fable", 12.0)]);
        assert_eq!(limits.windows[2].resets_at, Some(1793689200.0));
    }

    #[test]
    fn claude_code_with_an_api_key_has_no_windows() {
        let limits = claude_limits(&json!({"email": "a@b.c"}), Ok(json!({"rate_limits_available": false})));
        assert!(limits.windows.is_empty() && limits.error.is_none());
    }

    #[test]
    fn claude_code_whose_usage_cant_be_read_still_says_who_is_signed_in() {
        let account = json!({"email": "a@b.c", "subscriptionType": "Claude Max"});
        let limits = claude_limits(&account, Err("It didn't answer in time.".into()));
        assert_eq!((limits.account.as_deref(), limits.plan.as_deref()), (Some("a@b.c"), Some("Max")));
        assert_eq!(limits.error.as_deref(), Some("It didn't answer in time."));
    }

    #[test]
    fn codex_limits_are_its_windows_named_by_their_length() {
        let account = json!({"type": "chatgpt", "email": "a@b.c", "planType": "prolite"});
        let limits = json!({
            "rateLimits": {"primary": {"usedPercent": 99, "windowDurationMins": 10, "resetsAt": 1}},
            "rateLimitsByLimitId": {"codex": {
                "primary": {"usedPercent": 1, "windowDurationMins": 300, "resetsAt": 1791308081},
                "secondary": {"usedPercent": 4, "windowDurationMins": 10080, "resetsAt": 1791580413}
            }},
            "rateLimitResetCredits": {"availableCount": 2}
        });
        let limits = codex_limits(&account, Ok(limits));
        assert_eq!(limits.plan.as_deref(), Some("Pro Lite"));
        assert_eq!(limits.resets[0].left, 2);
        let windows: Vec<_> =
            limits.windows.iter().map(|window| (window.label.as_str(), window.used_percent)).collect();
        assert_eq!(windows, [("Session", 1.0), ("Weekly", 4.0)]);
        assert_eq!(limits.windows[1].window_secs, Some(WEEK_SECS));
    }

    #[test]
    fn an_agent_that_cant_be_read_keeps_what_it_said_last_time() {
        let read = |agent, used_percent, error: Option<&str>| AgentLimits {
            agent,
            account_name: "Default".into(),
            account: Some("a@b.c".into()),
            plan: Some("Max".into()),
            windows: error
                .is_none()
                .then(|| LimitWindow {
                    label: "Session".into(),
                    used_percent,
                    resets_at: None,
                    window_secs: Some(SESSION_SECS),
                    warning: false,
                })
                .into_iter()
                .collect(),
            resets: vec![],
            error: error.map(String::from),
            next_account: None,
        };
        let before = [read(Agent::Claude, 10.0, None), read(Agent::Codex, 20.0, None)];
        let now = [read(Agent::Claude, 0.0, Some("It didn't answer in time.")), read(Agent::Codex, 30.0, None)];
        let merged = kept(now.to_vec(), &before);
        assert_eq!(merged[0].windows, before[0].windows);
        assert_eq!(merged[0].error.as_deref(), Some("It didn't answer in time."));
        assert_eq!(merged[1], now[1]);
        let first = kept(vec![read(Agent::Claude, 0.0, Some("no"))], &[]);
        assert!(first[0].windows.is_empty());
    }

    #[test]
    fn codex_with_an_api_key_has_no_windows_and_a_failed_read_says_why() {
        let api_key = codex_limits(&json!({"type": "apiKey"}), Err("unused".into()));
        assert!(api_key.windows.is_empty() && api_key.error.is_none());
        let account = json!({"type": "chatgpt", "email": "a@b.c", "planType": "plus"});
        let failed = codex_limits(&account, Err("backend unavailable".into()));
        assert_eq!(failed.account.as_deref(), Some("a@b.c"));
        assert_eq!(failed.error.as_deref(), Some("backend unavailable"));
    }
}
