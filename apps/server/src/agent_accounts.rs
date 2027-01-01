//! The agents' accounts on this server. An agent's CLI keeps its sign-in in a folder, so each
//! account is a folder: `CLAUDE_CONFIG_DIR` for Claude Code, `CODEX_HOME` for Codex,
//! `GEMINI_HOME` for Antigravity, `XDG_DATA_HOME` for OpenCode, or none for the CLI's usual one. An
//! agent's first account is its default. While the server's account has a gateway, Claude Code and
//! Codex also have a Gateway account each, which the server makes and keeps as it is. Antigravity
//! and OpenCode have none.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use motile_protocol::gateway_wire::GatewayAccount;
use motile_protocol::wire::{Agent, AgentAccount, Variable};

use crate::agents::environment::Environment;

const MAX_NAME_CHARS: usize = 40;
/// What a Codex account that shares sessions keeps to itself: its sign-in, and what the models
/// it may use are.
const PRIVATE: [&str; 2] = ["auth.json", "models_cache.json"];
/// What Codex writes as it runs, which a shared folder would mix up.
const LOCAL: [&str; 3] = ["log", "memories", "tmp"];
/// Made in the shared folder first, so that a new account shares them from the start.
const SHARED: [&str; 9] =
    ["sessions", "archived_sessions", "sqlite", "shell_snapshots", "worktrees", "skills", "plugins", "cache", "logs"];

/// What the Gateway accounts are called.
pub const GATEWAY_NAME: &str = "Gateway";
/// The agents the gateway serves. Google allows Antigravity only through its own sign-in.
pub const GATEWAY_AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];
pub const AGENTS: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::Antigravity, Agent::OpenCode];

/// The id of the account a server starts with, in the CLI's usual folder.
pub fn usual_id(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Antigravity => "antigravity",
        Agent::OpenCode => "opencode",
    }
}

/// The account an agent has before any was added.
pub fn usual_account(agent: Agent) -> AgentAccount {
    AgentAccount {
        id: usual_id(agent).to_string(),
        agent,
        name: "Default".to_string(),
        folder: String::new(),
        shares_sessions: false,
        variables: vec![],
        email: None,
        plan: None,
        sign_in_again: false,
        gateway: false,
        pin: None,
    }
}

/// The id of the agent's Gateway account.
pub fn gateway_id(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "gateway-claude",
        Agent::Codex => "gateway-codex",
        Agent::Antigravity => "gateway-antigravity",
        Agent::OpenCode => "gateway-opencode",
    }
}

/// The account through which the server's account's gateway serves the agent, which keeps its
/// things in a folder of its own in `folder`.
pub fn gateway_account(agent: Agent, folder: &Path) -> AgentAccount {
    AgentAccount {
        id: gateway_id(agent).to_string(),
        agent,
        name: GATEWAY_NAME.to_string(),
        folder: folder.join(usual_id(agent)).to_string_lossy().into_owned(),
        shares_sessions: false,
        variables: vec![],
        email: None,
        plan: None,
        sign_in_again: false,
        gateway: true,
        pin: None,
    }
}

/// The Gateway account whose threads are pinned to one of the gateway's accounts.
pub fn pinned_account(account: &GatewayAccount, folder: &Path) -> AgentAccount {
    AgentAccount {
        id: format!("{}:{}", gateway_id(account.agent), account.id),
        name: account.name.clone(),
        email: account.email.clone(),
        plan: account.plan.clone(),
        pin: Some(account.id.clone()),
        ..gateway_account(account.agent, folder)
    }
}

/// The accounts with the gateway's while the server's account has one: a Gateway account for each agent,
/// which places its threads itself, and one pinned to each of the gateway's `accounts`, all keeping
/// their folders in `folder`. They keep their places, and go when the account has no gateway.
pub fn with_gateway(mut accounts: Vec<AgentAccount>, gateway: Option<(&Path, &[GatewayAccount])>) -> Vec<AgentAccount> {
    let Some((folder, pool)) = gateway else {
        accounts.retain(|account| !account.gateway);
        return with_every_agent(accounts);
    };
    let made: Vec<AgentAccount> = GATEWAY_AGENTS
        .into_iter()
        .flat_map(|agent| {
            let pinned = pool.iter().filter(move |account| account.agent == agent);
            std::iter::once(gateway_account(agent, folder)).chain(pinned.map(|account| pinned_account(account, folder)))
        })
        .collect();
    accounts.retain(|account| !account.gateway || made.iter().any(|kept| kept.id == account.id));
    for account in made {
        match accounts.iter_mut().find(|kept| kept.id == account.id) {
            Some(kept) => *kept = account,
            None => accounts.push(account),
        }
    }
    in_agent_order(accounts)
}

/// Notes who is signed in to the account now. One its agent no longer names anyone for has to be signed in
/// again, but for OpenCode's, whose providers the user signs out of one by one.
pub fn note_who(account: &mut AgentAccount, email: Option<String>, plan: Option<String>) {
    if account.email != email {
        account.sign_in_again = email.is_none() && plan.is_none() && account.agent != Agent::OpenCode;
    }
    (account.email, account.plan) = (email, plan);
}

/// Whether the account is the CLI's usual one, as the server started with it.
pub fn is_usual(account: &AgentAccount) -> bool {
    account.id == usual_id(account.agent) && account.folder.is_empty() && account.variables.is_empty()
}

/// The accounts without the usual ones in `signed_out`, which no one signed in to, as the gateway
/// serves their agents instead.
pub fn without_signed_out_usual(mut accounts: Vec<AgentAccount>, signed_out: &[String]) -> Vec<AgentAccount> {
    accounts.retain(|account| !is_usual(account) || !signed_out.contains(&account.id));
    accounts
}

/// The accounts kept in the settings, with the usual one for an agent that has none.
pub fn with_every_agent(mut kept: Vec<AgentAccount>) -> Vec<AgentAccount> {
    for agent in AGENTS {
        if !kept.iter().any(|account| account.agent == agent) {
            kept.push(usual_account(agent));
        }
    }
    in_agent_order(kept)
}

/// The accounts grouped by agent in `AGENTS`' order, each agent's in the order they were kept.
pub fn in_agent_order(mut accounts: Vec<AgentAccount>) -> Vec<AgentAccount> {
    accounts.sort_by_key(|account| AGENTS.iter().position(|agent| *agent == account.agent));
    accounts
}

/// The agent's default account: its first.
pub fn default_of(accounts: &[AgentAccount], agent: Agent) -> AgentAccount {
    let found = accounts.iter().find(|account| account.agent == agent);
    found.cloned().unwrap_or_else(|| usual_account(agent))
}

/// The accounts with `id` first of its agent's, which makes it the agent's default.
pub fn made_default(mut accounts: Vec<AgentAccount>, id: &str) -> anyhow::Result<Vec<AgentAccount>> {
    let Some(index) = accounts.iter().position(|account| account.id == id) else {
        bail!("That account is no longer on your server.");
    };
    let agent = accounts[index].agent;
    let first = accounts.iter().position(|account| account.agent == agent).unwrap_or(index);
    let account = accounts.remove(index);
    accounts.insert(first, account);
    Ok(accounts)
}

/// The account as it is to be kept: checked against the others, with a new one given its id.
pub fn checked(mut account: AgentAccount, accounts: &[AgentAccount]) -> anyhow::Result<AgentAccount> {
    account.name = account.name.trim().to_string();
    account.folder = account.folder.trim().trim_end_matches('/').to_string();
    account.variables.retain(|variable| !variable.name.trim().is_empty());
    for variable in &mut account.variables {
        variable.name = variable.name.trim().to_string();
    }
    let existing = accounts.iter().find(|kept| kept.id == account.id && !account.id.is_empty());
    if !account.id.is_empty() && existing.is_none() {
        bail!("That account is no longer on your server.");
    }
    if account.gateway || existing.is_some_and(|existing| existing.gateway) {
        bail!("Your gateway's account can't be changed.");
    }
    keep_sensitive_values(&mut account, existing)?;
    if existing.is_some_and(|existing| existing.agent != account.agent) {
        bail!("An account stays with its provider. Add a new one for the other provider.");
    }
    if account.name.is_empty() {
        bail!("An account needs a name.");
    }
    if account.name.chars().count() > MAX_NAME_CHARS {
        bail!("An account's name can be at most {MAX_NAME_CHARS} characters.");
    }
    let others: Vec<&AgentAccount> =
        accounts.iter().filter(|other| other.id != account.id && other.agent == account.agent).collect();
    if others.iter().any(|other| other.name.eq_ignore_ascii_case(&account.name)) {
        bail!("Another {} account is called {}.", agent_name(account.agent), account.name);
    }
    if !account.folder.is_empty() && !motile_protocol::paths::is_absolute(&account.folder) {
        bail!("The folder has to be a full path, like {}.", example_folder(account.agent));
    }
    if others.iter().any(|other| other.folder == account.folder) {
        let folder = if account.folder.is_empty() { "the usual folder" } else { &account.folder };
        bail!("Another {} account keeps its sign-in in {folder}.", agent_name(account.agent));
    }
    if account.shares_sessions && account.agent != Agent::Codex {
        bail!("Only Codex accounts can share sessions.");
    }
    if account.shares_sessions && account.folder.is_empty() {
        bail!("An account that shares sessions needs a folder of its own.");
    }
    for variable in &account.variables {
        let mut characters = variable.name.chars();
        let starts = characters.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
        if !starts || !characters.all(|character| character.is_ascii_alphanumeric() || character == '_') {
            bail!("{} isn't a variable's name.", variable.name);
        }
        if variable.name == folder_variable(account.agent) {
            bail!("The account's folder sets {}.", variable.name);
        }
        if account.agent == Agent::OpenCode && !account.folder.is_empty() && variable.name == "OPENCODE_DB" {
            bail!("The account's folder sets {}.", variable.name);
        }
    }
    if account.id.is_empty() {
        account.id = uuid::Uuid::new_v4().to_string();
    }
    Ok(account)
}

/// Gives the sensitive variables saved without a value the values `existing` keeps.
fn keep_sensitive_values(account: &mut AgentAccount, existing: Option<&AgentAccount>) -> anyhow::Result<()> {
    for variable in account.variables.iter_mut().filter(|variable| variable.sensitive && variable.value.is_empty()) {
        let kept = existing.and_then(|existing| existing.variables.iter().find(|kept| kept.name == variable.name));
        let Some(kept) = kept else { bail!("{} needs a value.", variable.name) };
        variable.value = kept.value.clone();
    }
    Ok(())
}

/// The account as a sign-in runs it: the form's folder and variables, before they are saved.
pub fn signing_in(mut account: AgentAccount, accounts: &[AgentAccount]) -> anyhow::Result<AgentAccount> {
    account.folder = account.folder.trim().trim_end_matches('/').to_string();
    account.variables.retain(|variable| !variable.name.trim().is_empty());
    for variable in &mut account.variables {
        variable.name = variable.name.trim().to_string();
    }
    let existing = accounts.iter().find(|kept| kept.id == account.id && !account.id.is_empty());
    if account.gateway || existing.is_some_and(|existing| existing.gateway) {
        bail!("Your gateway signs its own accounts in.");
    }
    keep_sensitive_values(&mut account, existing)?;
    if !account.folder.is_empty() && !motile_protocol::paths::is_absolute(&account.folder) {
        bail!("Give the account a full folder first, like {}.", example_folder(account.agent));
    }
    Ok(account)
}

pub fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Antigravity => "Antigravity",
        Agent::OpenCode => "OpenCode",
    }
}

fn example_folder(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "~/.claude-personal",
        Agent::Codex => "~/.codex-personal",
        Agent::Antigravity => "~/.gemini-personal",
        Agent::OpenCode => "~/.opencode-personal",
    }
}

pub fn folder_variable(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "CLAUDE_CONFIG_DIR",
        Agent::Codex => "CODEX_HOME",
        Agent::Antigravity => crate::agents::antigravity::FOLDER_VARIABLE,
        // OpenCode keeps its sign-ins and sessions in `opencode` there.
        Agent::OpenCode => "XDG_DATA_HOME",
    }
}

/// The folder the agent keeps its settings, skills and sessions in, when it isn't the usual one.
/// An OpenCode account's has none of its settings.
pub fn config_folder(agent: Agent, environment: &Environment) -> Option<String> {
    if agent == Agent::OpenCode {
        return None;
    }
    environment.variables.get(folder_variable(agent)).filter(|folder| !folder.is_empty()).cloned()
}

/// The account as a client sees it, without the values of its sensitive variables.
pub fn redacted(mut account: AgentAccount) -> AgentAccount {
    for variable in account.variables.iter_mut().filter(|variable| variable.sensitive) {
        variable.value.clear();
    }
    account
}

/// The environment to run the account's agent in.
pub fn environment(base: &Environment, account: &AgentAccount) -> Environment {
    let variables = account.variables.iter().map(|Variable { name, value, .. }| (name.clone(), value.clone()));
    let folder = (!account.folder.is_empty()).then(|| {
        (folder_variable(account.agent).to_string(), expanded(&account.folder, base).to_string_lossy().into_owned())
    });
    let mut environment = base.clone();
    // The server's own names one database, which every account would share.
    if account.agent == Agent::OpenCode && folder.is_some() {
        environment.variables.remove("OPENCODE_DB");
    }
    environment.with(variables.chain(folder))
}

/// The folder the account's agent keeps its sessions in. Accounts with the same one can take a
/// thread over from each other and resume its session.
pub fn sessions_folder(account: &AgentAccount, base: &Environment) -> PathBuf {
    match account.folder.is_empty() || account.shares_sessions {
        true => usual_folder(account.agent, base),
        false => expanded(&account.folder, base),
    }
}

/// Where the agent's CLI keeps its things without an account's folder.
pub fn usual_folder(agent: Agent, base: &Environment) -> PathBuf {
    if let Some(folder) = base.variables.get(folder_variable(agent)).filter(|folder| !folder.is_empty()) {
        return expanded(folder, base);
    }
    let home = Path::new(base.variables.get("HOME").map(String::as_str).unwrap_or_default());
    match agent {
        Agent::Claude => home.join(".claude"),
        Agent::Codex => home.join(".codex"),
        Agent::Antigravity => home.join(".gemini"),
        Agent::OpenCode => home.join(".local").join("share"),
    }
}

fn expanded(folder: &str, base: &Environment) -> PathBuf {
    match folder.strip_prefix("~/").or_else(|| folder.strip_prefix("~\\").filter(|_| cfg!(windows))) {
        Some(rest) => Path::new(base.variables.get("HOME").map(String::as_str).unwrap_or_default()).join(rest),
        None => PathBuf::from(folder),
    }
}

/// Readies the account's folder before its agent runs: a Codex account that shares sessions
/// gets links to everything in the agent's usual folder but what is its own.
pub fn prepare(account: &AgentAccount, base: &Environment) -> anyhow::Result<()> {
    if !account.shares_sessions {
        return Ok(());
    }
    let shared = usual_folder(account.agent, base);
    let own = expanded(&account.folder, base);
    link_shared(&shared, &own)
}

/// Offers the skills and commands of the agent's usual folder on a Gateway account too, whose folder
/// is `own`, by a link to each one it has none of its own by that name for. The usual folder is one
/// regular account's, so nothing is ever put there.
pub fn share_skills(agent: Agent, own: &Path, base: &Environment) {
    static SHARING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let names: &[&str] = match agent {
        Agent::Claude => &["skills", "commands"],
        Agent::Codex => &["skills"],
        Agent::Antigravity | Agent::OpenCode => return,
    };
    let usual = usual_folder(agent, base);
    if usual == own {
        return;
    }
    let _sharing = SHARING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for name in names {
        let (target, folder) = (usual.join(name), own.join(name));
        if let Err(error) = link_skills(&target, &folder) {
            warn_once(format!("{} isn't shared with the Gateway account: {error:#}", target.display()));
        }
    }
}

/// The user's own settings, instructions and hooks in the agent's usual folder, which a Gateway
/// account's folder has a copy of.
fn usual_files(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &["settings.json", "CLAUDE.md"],
        Agent::Codex => &["AGENTS.md", "hooks.json"],
        Agent::Antigravity | Agent::OpenCode => &[],
    }
}

/// The user's own folders of agents, rules and the like, which a Gateway account's folder links to.
fn usual_folders(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &["agents", "rules", "output-styles", "plugins"],
        Agent::Codex => &["rules", "agents"],
        Agent::Antigravity | Agent::OpenCode => &[],
    }
}

/// Where a Gateway account's folder keeps what the server last copied into it, which tells its
/// copies from the files that are its own.
const COPIED: &str = ".motile-copied";

/// Has a Gateway account's folder, `own`, follow the agent's usual folder as it is now, so that its
/// threads keep the user's settings, instructions, hooks and rules as the usual account's do. Claude
/// Code's settings are copied without what signs it in elsewhere, which would win over the gateway.
/// What the account has of its own, or changed in a copy, stays.
pub fn share_settings(agent: Agent, own: &Path, base: &Environment) {
    let usual = usual_folder(agent, base);
    if usual == own {
        return;
    }
    for name in usual_files(agent) {
        let (from, to) = (usual.join(name), own.join(name));
        if let Err(error) = copy_setting(agent, &from, &to, &own.join(COPIED).join(name)) {
            warn_once(format!("{} isn't shared with the Gateway account: {error:#}", from.display()));
        }
    }
    for name in usual_folders(agent) {
        let (target, link) = (usual.join(name), own.join(name));
        if let Err(error) = link_setting_folder(&target, &link) {
            warn_once(format!("{} isn't shared with the Gateway account: {error:#}", target.display()));
        }
    }
}

/// Copies `from` to `to`, which only this user can read, or removes the copy once `from` is gone,
/// while `to` is still what was last copied, as `copied` keeps it.
fn copy_setting(agent: Agent, from: &Path, to: &Path, copied: &Path) -> anyhow::Result<()> {
    if to.is_symlink() {
        bail!("{} is a link of the account's own.", to.display());
    }
    let kept = match std::fs::read(to) {
        Ok(kept) => Some(kept),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| format!("{} can't be read", to.display())),
    };
    let is_copy = kept.is_none() || kept == std::fs::read(copied).ok();
    let contents = match std::fs::read(from) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if kept.is_some() && is_copy {
                std::fs::remove_file(to)?;
            }
            return remove_if_there(copied);
        }
        Err(error) => return Err(error.into()),
    };
    let contents = match agent == Agent::Claude && from.ends_with("settings.json") {
        true => without_sign_in(&contents)?,
        false => contents,
    };
    if kept.as_ref() != Some(&contents) && !is_copy {
        bail!("{} is the account's own.", to.display());
    }
    write_private(to, &contents)?;
    write_private(copied, &contents)
}

fn write_private(path: &Path, contents: &[u8]) -> anyhow::Result<()> {
    let Some(folder) = path.parent() else { bail!("{} has no folder.", path.display()) };
    std::fs::create_dir_all(folder)?;
    if std::fs::read(path).is_ok_and(|kept| kept == contents) {
        crate::platform::make_private(path)?;
        return Ok(());
    }
    let mut written = tempfile::NamedTempFile::new_in(folder)?;
    std::io::Write::write_all(&mut written, contents)?;
    written.persist(path)?;
    Ok(())
}

fn remove_if_there(path: &Path) -> anyhow::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Links `link` to the user's folder `target` while it is there, unless the account has a folder or
/// a link of its own there.
fn link_setting_folder(target: &Path, link: &Path) -> anyhow::Result<()> {
    match link.symlink_metadata() {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            if !leads_to(link, target)? {
                bail!("{} is the account's own.", link.display());
            }
            if target.is_dir() {
                return Ok(());
            }
            crate::platform::remove_link(link)?;
        }
        Ok(metadata) if metadata.is_dir() => {
            if std::fs::read_dir(link)?.next().is_some() {
                bail!("{} is the account's own.", link.display());
            }
            if !target.is_dir() {
                return Ok(());
            }
            std::fs::remove_dir(link)?;
        }
        Ok(_) => bail!("{} isn't a folder.", link.display()),
        Err(_) => {}
    }
    if target.is_dir() {
        crate::platform::link_folder(target, link)?;
    }
    Ok(())
}

/// Logs `message` once while the server runs, as what fails before each turn would fail again.
pub fn warn_once(message: String) {
    if is_new(&message) {
        tracing::warn!("{message}");
    }
}

fn is_new(message: &str) -> bool {
    static LOGGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut logged = LOGGED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if logged.iter().any(|before| before == message) {
        return false;
    }
    logged.push(message.to_string());
    true
}

/// Claude Code's settings without what signs it in or sends it elsewhere: any of its cloud
/// providers' switches, which win over the gateway's token.
fn without_sign_in(settings: &[u8]) -> anyhow::Result<Vec<u8>> {
    const SETTINGS: [&str; 4] = ["apiKeyHelper", "forceLoginMethod", "forceLoginOrgUUID", "forceLoginGatewayUrl"];
    const VARIABLES: [&str; 4] =
        ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"];
    const NOT_PROVIDERS: [&str; 1] = ["CLAUDE_CODE_USE_POWERSHELL_TOOL"];
    let mut settings: serde_json::Value = serde_json::from_slice(settings).context("they aren't JSON")?;
    let Some(object) = settings.as_object_mut() else { bail!("they aren't a JSON object.") };
    for name in SETTINGS {
        object.remove(name);
    }
    if let Some(variables) = object.get_mut("env").and_then(|env| env.as_object_mut()) {
        variables.retain(|name, _| {
            let provider = name.starts_with("CLAUDE_CODE_USE_") && !NOT_PROVIDERS.contains(&name.as_str());
            !VARIABLES.contains(&name.as_str()) && !provider
        });
    }
    Ok(serde_json::to_vec_pretty(&settings)?)
}

/// Links each skill in `target` from `folder`, unless there is one by its name there, and removes the
/// links to those that are gone. A `folder` that is itself a link of the user's stays as it is.
fn link_skills(target: &Path, folder: &Path) -> anyhow::Result<()> {
    if folder.is_symlink() {
        if !leads_to(folder, target)? {
            return Ok(());
        }
        // Servers used to link the whole folder, which put a Gateway account's new skills in `target`.
        crate::platform::remove_link(folder)?;
    }
    std::fs::create_dir_all(folder)?;
    for name in names_in(folder)? {
        let (link, skill) = (folder.join(&name), target.join(&name));
        if link.is_symlink() && leads_to(&link, &skill)? && skill.symlink_metadata().is_err() {
            crate::platform::remove_link(&link)?;
        }
    }
    if !target.is_dir() {
        return Ok(());
    }
    for name in names_in(target)? {
        let (link, skill) = (folder.join(&name), target.join(&name));
        if link.symlink_metadata().is_err() {
            if let Err(error) = crate::platform::place_link(&skill, &link) {
                warn_once(format!("{} isn't shared with the Gateway account: {error}", skill.display()));
            }
            continue;
        }
        let is_shared = link.is_symlink() && leads_to(&link, &skill)?;
        let kept = format!("the Gateway account has its own {}, not {}", link.display(), skill.display());
        if !is_shared && is_new(&kept) {
            tracing::info!("{kept}");
        }
    }
    Ok(())
}

/// What is in the folder but the hidden, as Codex's own skills in `.system`.
fn names_in(folder: &Path) -> std::io::Result<Vec<OsString>> {
    let names = std::fs::read_dir(folder)?.map(|entry| Ok(entry?.file_name()));
    names.filter(|name| !name.as_ref().is_ok_and(|name| name.to_string_lossy().starts_with('.'))).collect()
}

/// Whether the link leads to `target`. Windows writes a junction's target as `\\?\C:\…`.
fn leads_to(link: &Path, target: &Path) -> std::io::Result<bool> {
    Ok(dunce::simplified(&std::fs::read_link(link)?) == dunce::simplified(target))
}

fn link_shared(shared: &Path, own: &Path) -> anyhow::Result<()> {
    if shared == own {
        bail!("An account that shares sessions needs a folder of its own, not {}.", own.display());
    }
    for name in SHARED {
        std::fs::create_dir_all(shared.join(name))?;
    }
    std::fs::create_dir_all(own)?;
    for name in PRIVATE {
        let path = own.join(name);
        if path.symlink_metadata().is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            bail!("{} has to be the account's own file, not a link.", path.display());
        }
    }
    for entry in std::fs::read_dir(shared)? {
        let name = entry?.file_name();
        let Some(text) = name.to_str() else { continue };
        if PRIVATE.contains(&text) || LOCAL.contains(&text) {
            continue;
        }
        let (target, link) = (shared.join(&name), own.join(&name));
        match link.symlink_metadata() {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                if leads_to(&link, &target)? {
                    continue;
                }
                crate::platform::remove_link(&link)?;
            }
            Ok(_) => {
                bail!("{} is the account's own, so it can't be shared. Move it away and try again.", link.display())
            }
            Err(_) => {}
        }
        if target.is_dir() {
            crate::platform::link_folder(&target, &link)?;
        } else if !crate::platform::link_file(&target, &link)? {
            // Windows links a file only in Developer Mode; the account keeps its own then.
            tracing::info!("{} isn't shared: this machine can't link files", link.display());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// Where the link leads, as written elsewhere: a junction's target is a verbatim `\\?\` path.
    fn link_of(link: &Path) -> PathBuf {
        dunce::simplified(&std::fs::read_link(link).unwrap()).to_path_buf()
    }

    fn account(id: &str, agent: Agent, name: &str, folder: &str) -> AgentAccount {
        AgentAccount {
            id: id.to_string(),
            agent,
            name: name.to_string(),
            folder: folder.to_string(),
            shares_sessions: false,
            variables: vec![],
            email: None,
            plan: None,
            sign_in_again: false,
            gateway: false,
            pin: None,
        }
    }

    fn base(home: &str) -> Environment {
        let variables =
            HashMap::from([("HOME".to_string(), home.to_string()), ("PATH".to_string(), "/bin".to_string())]);
        Environment::fixed(variables, HashMap::new())
    }

    fn ids(accounts: &[AgentAccount]) -> Vec<&str> {
        accounts.iter().map(|account| account.id.as_str()).collect()
    }

    #[test]
    fn an_agent_without_an_account_gets_the_usual_one() {
        let personal = account("claude-personal", Agent::Claude, "Personal", "~/.claude-personal");
        assert_eq!(
            ids(&with_every_agent(vec![personal.clone()])),
            ["claude-personal", "codex", "antigravity", "opencode"]
        );
        assert_eq!(default_of(&with_every_agent(vec![personal]), Agent::Claude).id, "claude-personal");
        assert_eq!(ids(&with_every_agent(vec![])), ["claude", "codex", "antigravity", "opencode"]);
    }

    #[test]
    fn any_account_can_be_made_its_agents_default() {
        let accounts = vec![
            account("claude", Agent::Claude, "Default", ""),
            account("codex", Agent::Codex, "Default", ""),
            account("work", Agent::Claude, "Work", "~/.claude-work"),
        ];
        let accounts = made_default(accounts, "work").unwrap();
        assert_eq!(ids(&accounts), ["work", "claude", "codex"]);
        assert_eq!(default_of(&accounts, Agent::Claude).id, "work");
        assert_eq!(default_of(&accounts, Agent::Codex).id, "codex");
        assert_eq!(ids(&made_default(accounts.clone(), "codex").unwrap()), ["work", "claude", "codex"]);
        assert!(made_default(accounts, "gone").is_err());
    }

    #[test]
    fn the_gateway_accounts_are_there_while_the_account_has_a_gateway_and_keep_their_place() {
        let folder = Path::new("/data/gateway");
        let work = account("work", Agent::Claude, "Work", "~/.claude-work");
        let accounts = with_gateway(with_every_agent(vec![work]), Some((folder, &[])));
        assert_eq!(ids(&accounts), ["work", "gateway-claude", "codex", "gateway-codex", "antigravity", "opencode"]);
        assert_eq!(Path::new(&accounts[1].folder), folder.join("claude"));
        assert_eq!(Path::new(&accounts[3].folder), folder.join("codex"));
        assert!(accounts[1].gateway && accounts[1].name == "Gateway");

        let accounts = made_default(accounts, "gateway-codex").unwrap();
        assert_eq!(
            ids(&with_gateway(accounts.clone(), Some((folder, &[])))),
            ["work", "gateway-claude", "gateway-codex", "codex", "antigravity", "opencode"]
        );
        assert_eq!(ids(&with_gateway(accounts, None)), ["work", "codex", "antigravity", "opencode"]);

        let only_gateway = vec![gateway_account(Agent::Claude, folder), gateway_account(Agent::Codex, folder)];
        assert_eq!(ids(&with_gateway(only_gateway, None)), ["claude", "codex", "antigravity", "opencode"]);
    }

    #[test]
    fn each_of_the_gateways_accounts_has_a_gateway_account_pinned_to_it_while_it_is_there() {
        let folder = Path::new("/data/gateway");
        let pooled = |id: &str, agent| GatewayAccount {
            id: id.into(),
            agent,
            name: format!("{id}@b.c"),
            email: Some(format!("{id}@b.c")),
            plan: Some("Max 20x".into()),
            priority: 0,
            enabled: true,
            status: motile_protocol::gateway_wire::AccountStatus::Ready,
            windows: vec![],
            reset_credits: 0,
            resets: vec![],
            threads: 0,
            next: false,
        };
        let pool = [pooled("org-1", Agent::Claude), pooled("acct-1", Agent::Codex), pooled("org-2", Agent::Claude)];
        let accounts = with_gateway(with_every_agent(vec![]), Some((folder, &pool)));
        assert_eq!(
            ids(&accounts),
            [
                "claude",
                "gateway-claude",
                "gateway-claude:org-1",
                "gateway-claude:org-2",
                "codex",
                "gateway-codex",
                "gateway-codex:acct-1",
                "antigravity",
                "opencode"
            ]
        );
        let pinned = &accounts[2];
        assert_eq!((pinned.name.as_str(), pinned.pin.as_deref(), pinned.gateway), ("org-1@b.c", Some("org-1"), true));
        assert_eq!(Path::new(&pinned.folder), folder.join("claude"), "it runs where the Gateway account does");
        assert_eq!(
            ids(&with_gateway(accounts, Some((folder, &pool[..1])))),
            ["claude", "gateway-claude", "gateway-claude:org-1", "codex", "gateway-codex", "antigravity", "opencode"]
        );
    }

    #[test]
    fn an_account_no_one_is_signed_in_to_any_more_has_to_be_signed_in_again() {
        let mut claude = account("claude", Agent::Claude, "Default", "");
        note_who(&mut claude, None, None);
        assert!(!claude.sign_in_again, "no one ever signed in to it");
        note_who(&mut claude, Some("a@b.c".into()), Some("Max".into()));
        assert!(!claude.sign_in_again);
        note_who(&mut claude, None, None);
        assert!(claude.sign_in_again);
        note_who(&mut claude, Some("a@b.c".into()), Some("Max".into()));
        assert!(!claude.sign_in_again);

        let mut opencode = account("opencode", Agent::OpenCode, "Default", "");
        note_who(&mut opencode, Some("OpenRouter".into()), None);
        note_who(&mut opencode, None, None);
        assert!(!opencode.sign_in_again, "its free models work without one");
    }

    #[test]
    fn a_usual_account_no_one_signed_in_to_makes_way_for_the_gateway() {
        let folder = Path::new("/data/gateway");
        let moved = account("codex", Agent::Codex, "Default", "~/.codex-elsewhere");
        let accounts = with_gateway(with_every_agent(vec![moved]), Some((folder, &[])));
        let signed_out = ["claude".to_string(), "codex".to_string()];
        let accounts = without_signed_out_usual(accounts, &signed_out);
        assert_eq!(ids(&accounts), ["gateway-claude", "codex", "gateway-codex", "antigravity", "opencode"]);
        assert_eq!(default_of(&accounts, Agent::Claude).id, "gateway-claude");
        assert_eq!(ids(&with_gateway(accounts, None)), ["claude", "codex", "antigravity", "opencode"]);
    }

    #[test]
    fn a_gateway_account_is_never_changed_signed_in_or_made_by_a_client() {
        let accounts = with_gateway(with_every_agent(vec![]), Some((Path::new("/data/gateway"), &[])));
        let mut renamed = accounts[3].clone();
        renamed.name = "Mine".into();
        assert!(checked(renamed.clone(), &accounts).is_err());
        renamed.gateway = false;
        assert!(checked(renamed.clone(), &accounts).is_err());
        assert!(signing_in(renamed, &accounts).is_err());
        let mut new = account("", Agent::Claude, "Another", "~/.claude-another");
        new.gateway = true;
        assert!(checked(new, &accounts).is_err());
    }

    #[test]
    fn a_new_account_gets_an_id_of_its_own_and_a_kept_one_keeps_it() {
        let accounts = with_every_agent(vec![account("claude-personal", Agent::Claude, "Personal", "~/.a")]);
        let new = checked(account("", Agent::Claude, "  Work Plan ", "~/.claude-work/"), &accounts).unwrap();
        assert_eq!((new.name.as_str(), new.folder.as_str()), ("Work Plan", "~/.claude-work"));
        assert!(uuid::Uuid::parse_str(&new.id).is_ok(), "{}", new.id);
        let again = checked(account("", Agent::Codex, "Personal", "~/.codex-personal"), &accounts).unwrap();
        assert_ne!(again.id, new.id);
        let kept = checked(account("claude-personal", Agent::Claude, "Renamed", "~/.a"), &accounts).unwrap();
        assert_eq!(kept.id, "claude-personal");
    }

    #[test]
    fn an_account_needs_a_full_folder_no_other_account_has() {
        let personal = account("claude-personal", Agent::Claude, "Personal", "~/.claude-personal");
        let accounts = vec![personal, account("claude", Agent::Claude, "Default", "")];
        let refused = |new: AgentAccount| checked(new, &accounts).unwrap_err().to_string();
        assert!(refused(account("", Agent::Claude, "Work", "")).contains("the usual folder"));
        assert!(refused(account("", Agent::Claude, "Work", "claude-work")).contains("full path"));
        assert!(refused(account("", Agent::Claude, "Work", "~/.claude-personal")).contains("keeps its sign-in"));
        assert!(refused(account("", Agent::Claude, "personal", "~/.claude-work")).contains("is called"));
        let moved = checked(account("claude", Agent::Claude, "Default", "~/.elsewhere"), &accounts).unwrap();
        assert_eq!(moved.folder, "~/.elsewhere");
        let mut sharing = account("", Agent::Claude, "Work", "~/.claude-work");
        sharing.shares_sessions = true;
        assert!(refused(sharing).contains("Only Codex"));
        let mut sharing = account("", Agent::Codex, "Work", "");
        sharing.shares_sessions = true;
        assert!(refused(sharing).contains("folder of its own"));
    }

    #[test]
    fn a_sensitive_value_never_reaches_a_client_and_is_kept_when_saved_without_one() {
        let key = |value: &str| Variable { name: "ANTHROPIC_API_KEY".into(), value: value.into(), sensitive: true };
        let mut router = account("claude-router", Agent::Claude, "Router", "~/.claude-router");
        router.variables = vec![key("sk-secret")];
        let accounts = with_every_agent(vec![router.clone()]);

        let sent = redacted(router.clone());
        assert_eq!(sent.variables, [key("")]);
        assert_eq!(checked(sent, &accounts).unwrap().variables, [key("sk-secret")]);

        let mut replaced = router.clone();
        replaced.variables = vec![key("sk-new")];
        assert_eq!(checked(replaced, &accounts).unwrap().variables, [key("sk-new")]);

        let mut new = account("", Agent::Claude, "Work", "~/.claude-work");
        new.variables = vec![key("")];
        assert!(checked(new, &accounts).unwrap_err().to_string().contains("needs a value"));
    }

    #[test]
    fn the_environment_points_the_agent_at_the_accounts_folder() {
        let mut personal = account("claude-personal", Agent::Claude, "Personal", "~/.claude-personal");
        personal.variables =
            vec![Variable { name: "ANTHROPIC_BASE_URL".into(), value: "https://router".into(), sensitive: false }];
        let environment = environment(&base("/home/me"), &personal);
        assert_eq!(
            Path::new(&environment.variables["CLAUDE_CONFIG_DIR"]),
            Path::new("/home/me").join(".claude-personal")
        );
        assert_eq!(environment.variables["ANTHROPIC_BASE_URL"], "https://router");
        assert_eq!(environment.variables["HOME"], "/home/me");
        let usual = usual_account(Agent::Claude);
        assert!(!super::environment(&base("/home/me"), &usual).variables.contains_key("CLAUDE_CONFIG_DIR"));
    }

    #[test]
    fn a_codex_account_that_shares_sessions_resumes_the_usual_folders_threads() {
        let base = base("/home/me");
        let mut work = account("codex-work", Agent::Codex, "Work", "~/.codex-work");
        let usual = usual_account(Agent::Codex);
        assert_ne!(sessions_folder(&work, &base), sessions_folder(&usual, &base));
        work.shares_sessions = true;
        assert_eq!(sessions_folder(&work, &base), PathBuf::from("/home/me/.codex"));
        assert_eq!(sessions_folder(&work, &base), sessions_folder(&usual, &base));
    }

    #[test]
    fn a_shared_folder_is_linked_but_the_sign_in_and_logs_stay_the_accounts_own() {
        let root = tempfile::tempdir().unwrap();
        let (shared, own) = (root.path().join("codex"), root.path().join("codex-work"));
        std::fs::create_dir_all(shared.join("log")).unwrap();
        for file in ["config.toml", "auth.json", "models_cache.json"] {
            std::fs::write(shared.join(file), "").unwrap();
        }
        link_shared(&shared, &own).unwrap();
        link_shared(&shared, &own).unwrap();
        let linked =
            |name: &str| own.join(name).symlink_metadata().is_ok_and(|metadata| metadata.file_type().is_symlink());
        assert!(linked("config.toml") && linked("sessions") && linked("skills"));
        assert!(
            !own.join("auth.json").exists() && !own.join("models_cache.json").exists() && !own.join("log").exists()
        );
        assert_eq!(link_of(&own.join("sessions")), shared.join("sessions"));
    }

    fn write_skill(folder: &Path, name: &str, text: &str) {
        std::fs::create_dir_all(folder.join(name)).unwrap();
        std::fs::write(folder.join(name).join("SKILL.md"), text).unwrap();
    }

    fn read_skill(folder: &Path, name: &str) -> String {
        std::fs::read_to_string(folder.join(name).join("SKILL.md")).unwrap()
    }

    fn sorted_names(folder: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(folder).unwrap();
        let mut names: Vec<_> =
            entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_gateway_account_offers_the_usual_skills_beside_its_own_and_puts_none_in_a_regular_account() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let own = root.path().join("gateway/claude");
        let (skills, usual) = (own.join("skills"), root.path().join(".claude/skills"));
        let work = root.path().join(".claude-work/skills");
        write_skill(&skills, "alike", "Alike");
        write_skill(&usual, "alike", "Alike");
        write_skill(&skills, "review", "The gateway's");
        write_skill(&usual, "review", "The usual");
        write_skill(&skills, "ship-it", "The gateway's");
        write_skill(&usual, "deploy", "The usual");
        write_skill(&work, "report", "Work");
        std::fs::create_dir_all(root.path().join(".claude/commands")).unwrap();
        std::fs::write(root.path().join(".claude/commands/plan.md"), "Plan").unwrap();

        for _ in 0..2 {
            share_skills(Agent::Claude, &own, &base(&home));
            assert_eq!(sorted_names(&skills), ["alike", "deploy", "review", "ship-it"]);
            assert_eq!(read_skill(&skills, "review"), "The gateway's");
            assert_eq!(link_of(&skills.join("deploy")), usual.join("deploy"));
            assert_eq!(std::fs::read_to_string(own.join("commands/plan.md")).unwrap(), "Plan");
            assert_eq!(sorted_names(&usual), ["alike", "deploy", "review"]);
            assert_eq!(read_skill(&usual, "review"), "The usual");
            assert_eq!(sorted_names(&work), ["report"]);
        }

        std::fs::remove_dir_all(usual.join("deploy")).unwrap();
        write_skill(&usual, "plan", "The usual");
        share_skills(Agent::Claude, &own, &base(&home));
        assert_eq!(sorted_names(&skills), ["alike", "plan", "review", "ship-it"]);
    }

    #[test]
    fn a_gateway_folder_linked_whole_gets_a_folder_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let own = root.path().join("gateway/codex");
        let (skills, usual) = (own.join("skills"), root.path().join(".codex/skills"));
        write_skill(&usual, "land", "Land");
        write_skill(&usual, ".system", "Codex's");
        std::fs::create_dir_all(&own).unwrap();
        crate::platform::link_folder(&usual, &skills).unwrap();

        share_skills(Agent::Codex, &own, &base(&home));
        assert!(!skills.is_symlink());
        assert_eq!(sorted_names(&skills), ["land"]);
        write_skill(&skills, "new", "The gateway's");
        assert_eq!(sorted_names(&usual), [".system", "land"]);
        assert_eq!(read_skill(&usual, "land"), "Land");
    }

    #[test]
    fn a_gateway_skills_folder_the_user_linked_elsewhere_stays() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let (own, elsewhere) = (root.path().join("gateway/claude"), root.path().join("dotfiles/skills"));
        write_skill(&root.path().join(".claude/skills"), "deploy", "The usual");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        crate::platform::link_folder(&elsewhere, &own.join("skills")).unwrap();
        share_skills(Agent::Claude, &own, &base(&home));
        assert_eq!(link_of(&own.join("skills")), elsewhere);
        assert!(sorted_names(&elsewhere).is_empty());
    }

    #[test]
    fn a_gateway_account_follows_the_usual_folders_settings_without_another_sign_in() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let usual = |path: &str| root.path().join(path);
        let (claude, codex) = (usual("gateway/claude"), usual("gateway/codex"));
        for folder in [".claude/rules", ".codex/rules", ".codex/agents", "gateway/claude", "gateway/codex/rules"] {
            std::fs::create_dir_all(usual(folder)).unwrap();
        }
        let settings = r#"{"hooks": {"PreToolUse": []}, "apiKeyHelper": "vault-key", "forceLoginMethod": "console",
            "env": {"ANTHROPIC_BASE_URL": "https://proxy", "CLAUDE_CODE_USE_MANTLE": "1", "CLAUDE_CODE_USE_POWERSHELL_TOOL": "1"}}"#;
        std::fs::write(usual(".claude/settings.json"), settings).unwrap();
        std::fs::write(usual(".claude/CLAUDE.md"), "Never push.").unwrap();
        std::fs::write(usual(".codex/hooks.json"), "{}").unwrap();
        std::fs::write(usual(".codex/AGENTS.md"), "Never push.").unwrap();
        std::fs::write(usual(".codex/rules/default.rules"), "usual").unwrap();
        std::fs::write(codex.join("rules/default.rules"), "the gateway's").unwrap();
        for _ in 0..2 {
            share_settings(Agent::Claude, &claude, &base(&home));
            share_settings(Agent::Codex, &codex, &base(&home));
        }
        let copied: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(claude.join("settings.json")).unwrap()).unwrap();
        let expected =
            serde_json::json!({"hooks": {"PreToolUse": []}, "env": {"CLAUDE_CODE_USE_POWERSHELL_TOOL": "1"}});
        assert_eq!(copied, expected);
        assert_eq!(std::fs::read_to_string(claude.join("CLAUDE.md")).unwrap(), "Never push.");
        assert_eq!(std::fs::read_to_string(codex.join("hooks.json")).unwrap(), "{}");
        assert_eq!(std::fs::read_to_string(codex.join("AGENTS.md")).unwrap(), "Never push.");
        assert_eq!(link_of(&claude.join("rules")), usual(".claude/rules"));
        assert_eq!(link_of(&codex.join("agents")), usual(".codex/agents"));
        assert_eq!(std::fs::read_to_string(codex.join("rules/default.rules")).unwrap(), "the gateway's");
        assert_eq!(std::fs::read_to_string(usual(".codex/rules/default.rules")).unwrap(), "usual");
        assert!(!claude.join("agents").exists() && !usual(".claude/agents").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(claude.join("settings.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        std::fs::write(usual(".claude/settings.json"), r#"{"env": {"ANTHROPIC_AUTH_TOKEN": "elsewhere"}}"#).unwrap();
        std::fs::remove_file(usual(".claude/CLAUDE.md")).unwrap();
        share_settings(Agent::Claude, &claude, &base(&home));
        let copied = std::fs::read_to_string(claude.join("settings.json")).unwrap();
        assert!(!copied.contains("elsewhere"), "{copied}");
        assert!(!claude.join("CLAUDE.md").exists(), "a copy goes with the usual file");
    }

    #[test]
    fn a_gateway_accounts_own_files_and_changed_copies_stay() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let usual = |path: &str| root.path().join(path);
        let codex = usual("gateway/codex");
        std::fs::create_dir_all(usual(".codex")).unwrap();
        std::fs::create_dir_all(&codex).unwrap();
        std::fs::write(codex.join("AGENTS.md"), "The gateway's own.").unwrap();
        std::fs::write(usual(".codex/AGENTS.md"), "Never push.").unwrap();
        std::fs::write(usual(".codex/hooks.json"), "{}").unwrap();
        share_settings(Agent::Codex, &codex, &base(&home));
        assert_eq!(std::fs::read_to_string(codex.join("AGENTS.md")).unwrap(), "The gateway's own.");

        std::fs::write(codex.join("hooks.json"), "{\"changed\": true}").unwrap();
        std::fs::write(usual(".codex/hooks.json"), "{\"usual\": true}").unwrap();
        std::fs::remove_file(usual(".codex/AGENTS.md")).unwrap();
        share_settings(Agent::Codex, &codex, &base(&home));
        assert_eq!(std::fs::read_to_string(codex.join("hooks.json")).unwrap(), "{\"changed\": true}");
        assert_eq!(std::fs::read_to_string(codex.join("AGENTS.md")).unwrap(), "The gateway's own.");
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_never_writes_through_a_link_into_the_usual_folder() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let usual = |path: &str| root.path().join(path);
        let claude = usual("gateway/claude");
        std::fs::create_dir_all(usual(".claude")).unwrap();
        std::fs::create_dir_all(&claude).unwrap();
        let settings = r#"{"apiKeyHelper": "vault-key"}"#;
        std::fs::write(usual(".claude/settings.json"), settings).unwrap();
        std::os::unix::fs::symlink(usual(".claude/settings.json"), claude.join("settings.json")).unwrap();
        share_settings(Agent::Claude, &claude, &base(&home));
        assert!(claude.join("settings.json").is_symlink());
        assert_eq!(std::fs::read_to_string(usual(".claude/settings.json")).unwrap(), settings);
    }

    #[test]
    fn a_gateway_accounts_own_links_stay_and_its_links_to_gone_folders_go() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let usual = |path: &str| root.path().join(path);
        let claude = usual("gateway/claude");
        for folder in [".claude/rules", ".claude/output-styles", "dotfiles/agents", "gateway/claude"] {
            std::fs::create_dir_all(usual(folder)).unwrap();
        }
        crate::platform::link_folder(&usual("dotfiles/agents"), &claude.join("agents")).unwrap();
        crate::platform::link_folder(&usual(".claude/rules"), &claude.join("rules")).unwrap();
        crate::platform::link_folder(&usual(".claude/output-styles"), &claude.join("output-styles")).unwrap();
        std::fs::remove_dir(usual(".claude/output-styles")).unwrap();
        share_settings(Agent::Claude, &claude, &base(&home));
        assert_eq!(link_of(&claude.join("agents")), usual("dotfiles/agents"));
        assert_eq!(link_of(&claude.join("rules")), usual(".claude/rules"));
        assert!(claude.join("output-styles").symlink_metadata().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_that_cant_be_read_is_not_written_over() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let (from, codex) = (root.path().join("AGENTS.md"), root.path().join("codex"));
        std::fs::create_dir_all(&codex).unwrap();
        let to = codex.join("AGENTS.md");
        std::fs::write(&from, "Never push.").unwrap();
        std::fs::write(&to, "The gateway's own.").unwrap();
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o000)).unwrap();
        let copied = copy_setting(Agent::Codex, &from, &to, &codex.join(COPIED).join("AGENTS.md"));
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(copied.is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "The gateway's own.");
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_others_could_read_is_made_private_again() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_string_lossy().into_owned();
        let usual = |path: &str| root.path().join(path);
        let codex = usual("gateway/codex");
        std::fs::create_dir_all(usual(".codex")).unwrap();
        std::fs::write(usual(".codex/AGENTS.md"), "Never push.").unwrap();
        share_settings(Agent::Codex, &codex, &base(&home));
        let (copy, record) = (codex.join("AGENTS.md"), codex.join(COPIED).join("AGENTS.md"));
        for file in [&copy, &record] {
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        share_settings(Agent::Codex, &codex, &base(&home));
        for file in [&copy, &record] {
            assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600, "{}", file.display());
        }
    }

    #[test]
    fn a_folder_of_the_accounts_own_is_not_replaced_by_a_link() {
        let root = tempfile::tempdir().unwrap();
        let (shared, own) = (root.path().join("codex"), root.path().join("codex-work"));
        std::fs::create_dir_all(own.join("sessions")).unwrap();
        let refused = link_shared(&shared, &own).unwrap_err().to_string();
        assert!(refused.contains("Move it away"));
        assert!(link_shared(&shared, &shared).is_err());
    }
}
