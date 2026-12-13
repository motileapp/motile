//! Keeps the server running across reboots and crashes: a systemd unit of the user's own on Linux
//! (the machine's for root), a launchd agent in the user's desktop session on a Mac.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, bail};

use crate::agents::environment::{home_dir, is_root, user_name};

const UNIT_NAME: &str = "motile.service";
const UNIT_FILE: &str = "/etc/systemd/system/motile.service";
const LINUX_BINARY: &str = "/usr/local/bin/motile";
const LINGER_FOLDER: &str = "/var/lib/systemd/linger";

const AGENT_LABEL: &str = "app.motile.server";
/// Nice value for child agents and git commands so they yield to the server under contention.
const CHILD_NICE: libc::c_int = 5;
/// Claude Code refuses full access as root unless it is told the machine is a sandbox.
pub const SANDBOX_VARIABLE: &str = "IS_SANDBOX";

/// Runs child work slightly below the server so builds and agents yield to keepalives under load.
pub fn lower_child_priority(command: &mut tokio::process::Command) {
    unsafe {
        command.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, CHILD_NICE);
            Ok(())
        });
    }
}

pub fn is_mac() -> bool {
    cfg!(target_os = "macos")
}

/// Says whether the server is running afterwards.
pub fn install(data_dir: &Path) -> anyhow::Result<bool> {
    if is_mac() {
        return install_agent(data_dir);
    }
    if !has_systemd() {
        say::info("systemd isn't running here, so there is no service. Start the server with: motile run");
        return Ok(false);
    }
    if is_root() {
        install_unit(&std::env::current_exe()?, data_dir)?;
        return Ok(true);
    }
    install_user_unit(data_dir)
}

pub fn uninstall() -> anyhow::Result<()> {
    if is_mac() {
        return uninstall_agent();
    }
    if !is_root() && user_unit_file()?.exists() {
        let _ = user_systemctl(&["disable", "--now", UNIT_NAME]);
        std::fs::remove_file(user_unit_file()?)?;
        user_systemctl(&["daemon-reload"])?;
        println!("Removed {UNIT_NAME}. Threads and the device key are still in the data folder.");
        return Ok(());
    }
    if !is_root() {
        bail!("Removing the service needs root. Run: sudo motile uninstall");
    }
    let _ = systemctl(&["disable", "--now", UNIT_NAME]);
    let _ = std::fs::remove_file(UNIT_FILE);
    systemctl(&["daemon-reload"])?;
    println!("Removed {UNIT_NAME}. Threads and the device key are still in the data folder.");
    Ok(())
}

/// What `motile status` says about the service.
pub fn state() -> String {
    if is_mac() {
        return agent_state();
    }
    if !has_systemd() {
        return "no systemd".to_string();
    }
    let user = !is_root() && user_unit_file().is_ok_and(|file| file.exists());
    let mut command = match user {
        true => user_command("systemctl"),
        false => Command::new("systemctl"),
    };
    let Ok(output) = command.args(["is-active", UNIT_NAME]).output() else {
        return "unknown".to_string();
    };
    let state = String::from_utf8_lossy(&output.stdout).trim().to_string();
    match user && !lingers(&user_name()) {
        true => format!("{state}, until you log out (run: sudo loginctl enable-linger {})", user_name()),
        false => state,
    }
}

/// Follows the service's log in this process's place.
pub fn logs() -> anyhow::Result<()> {
    use std::os::unix::process::CommandExt;
    if is_mac() {
        let log = agent_log()?;
        let error = Command::new("tail").args(["-n", "100", "-f"]).arg(&log).exec();
        return Err(error).with_context(|| format!("{} can't be followed.", log.display()));
    }
    let mut journal = Command::new("journalctl");
    if !is_root() && user_unit_file()?.exists() {
        journal.arg("--user");
    }
    let error = journal.args(["-u", "motile", "-f", "-n", "100"]).exec();
    Err(error).context("journalctl isn't available.")
}

fn has_systemd() -> bool {
    Path::new("/run/systemd/system").is_dir()
}

/// Root's server is a system unit, as it was for every server before each user had their own.
pub fn unit(binary: &Path, data_dir: &Path) -> String {
    format!(
        "[Unit]\n\
         Description=Motile server\n\
         After=network-online.target\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         User=root\n\
         Environment={SANDBOX_VARIABLE}=1\n\
         ExecStart={binary} run --data-dir {data_dir}\n\
         Restart=always\n\
         RestartSec=2\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        binary = binary.display(),
        data_dir = data_dir.display(),
    )
}

/// Each user's server is a unit of their own, so the users of one machine each run theirs. Linger
/// starts it at boot and keeps it running after they log out.
pub fn user_unit(binary: &Path, data_dir: &Path) -> String {
    format!(
        "[Unit]\n\
         Description=Motile server\n\
         \n\
         [Service]\n\
         ExecStart={binary} run --data-dir {data_dir}\n\
         Restart=always\n\
         RestartSec=2\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        binary = binary.display(),
        data_dir = data_dir.display(),
    )
}

/// Copies this binary to a stable place and starts the unit. Needs root.
fn install_unit(current_binary: &Path, data_dir: &Path) -> anyhow::Result<()> {
    let binary = place_binary(current_binary, Path::new(LINUX_BINARY))?;
    std::fs::write(UNIT_FILE, unit(&binary, data_dir))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", UNIT_NAME])?;
    systemctl(&["restart", UNIT_NAME])?;
    say::success(format!("Installed {} and started {UNIT_NAME}.", binary.display()));
    Ok(())
}

fn install_user_unit(data_dir: &Path) -> anyhow::Result<bool> {
    let binary = write_user_unit(data_dir)?;
    if !enable_linger(true) {
        say::warning(format!(
            "Your server stops when you log out. To have it start at boot and keep running, ask an administrator \
             to run: sudo loginctl enable-linger {}",
            user_name()
        ));
    }
    if !has_user_manager() {
        say::info(
            "systemd runs no service manager for you here, so there is no service. Start the server with: motile run",
        );
        return Ok(false);
    }
    if legacy_unit_is_mine() {
        say::info(format!("Moving your server from the machine's {UNIT_NAME} to your own."));
        sudo(true, &["systemctl", "disable", "--now", UNIT_NAME])?;
        sudo(true, &["rm", "-f", UNIT_FILE, LINUX_BINARY])?;
        sudo(true, &["systemctl", "daemon-reload"])?;
    }
    user_systemctl(&["daemon-reload"])?;
    user_systemctl(&["enable", UNIT_NAME])?;
    user_systemctl(&["restart", UNIT_NAME])?;
    say::success(format!("Installed {} and started {UNIT_NAME}.", binary.display()));
    Ok(true)
}

/// Moves a user's server from the machine's unit, which every server had before, to their own when
/// sudo needs no password. When it says yes, this process is about to be stopped.
pub fn move_to_user_unit(data_dir: &Path) -> bool {
    if is_mac() || is_root() || !runs_in_legacy_unit() || !legacy_unit_is_mine() {
        return false;
    }
    match hand_over_to_user_unit(data_dir) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!("couldn't move to your own {UNIT_NAME}: {error:#}");
            false
        }
    }
}

fn hand_over_to_user_unit(data_dir: &Path) -> anyhow::Result<()> {
    sudo(false, &["true"]).context("sudo needs a password")?;
    write_user_unit(data_dir)?;
    if !enable_linger(false) {
        bail!("linger couldn't be turned on");
    }
    user_systemctl(&["daemon-reload"])?;
    user_systemctl(&["enable", UNIT_NAME])?;
    if let Err(error) = sudo(false, &["systemctl", "disable", UNIT_NAME]) {
        let _ = user_systemctl(&["disable", UNIT_NAME]);
        return Err(error);
    }
    sudo(false, &["rm", "-f", UNIT_FILE])?;
    // Outside this unit, which stopping it ends, and only once it has stopped, so the two never
    // run at once.
    let handover = "systemctl stop motile.service && rm -f /usr/local/bin/motile && systemctl daemon-reload \
                    && runuser -u \"$1\" -- env XDG_RUNTIME_DIR=\"$2\" systemctl --user start motile.service";
    let runtime = runtime_dir();
    let user = user_name();
    let arguments =
        ["systemd-run", "--collect", "--quiet", "sh", "-c", handover, "sh", &user, &runtime.to_string_lossy()];
    sudo(false, &arguments)
}

fn runs_in_legacy_unit() -> bool {
    std::fs::read_to_string("/proc/self/cgroup").is_ok_and(|groups| in_legacy_unit(&groups))
}

fn in_legacy_unit(cgroups: &str) -> bool {
    cgroups.lines().any(|line| line.ends_with(&format!("/system.slice/{UNIT_NAME}")))
}

fn legacy_unit_is_mine() -> bool {
    std::fs::read_to_string(UNIT_FILE).is_ok_and(|text| unit_user(&text) == Some(user_name().as_str()))
}

fn unit_user(unit: &str) -> Option<&str> {
    unit.lines().find_map(|line| line.strip_prefix("User=")).map(str::trim)
}

/// Copies this binary to the user's own folder and writes their unit. Returns where the binary is.
fn write_user_unit(data_dir: &Path) -> anyhow::Result<PathBuf> {
    let binary = place_binary(&std::env::current_exe()?, &home_dir()?.join(".local/bin/motile"))?;
    let file = user_unit_file()?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).with_context(|| format!("{} can't be created.", folder.display()))?;
    }
    std::fs::write(&file, user_unit(&binary, data_dir))?;
    Ok(binary)
}

fn user_unit_file() -> anyhow::Result<PathBuf> {
    Ok(home_dir()?.join(".config/systemd/user").join(UNIT_NAME))
}

fn lingers(user: &str) -> bool {
    Path::new(LINGER_FOLDER).join(user).exists()
}

/// Asks logind to run the user's service manager from boot, which only needs a password when the
/// user isn't at the machine's desktop. `ask` lets sudo ask for one.
fn enable_linger(ask: bool) -> bool {
    let user = user_name();
    if lingers(&user) {
        return true;
    }
    let own = Command::new("loginctl").args(["--no-ask-password", "enable-linger"]).stderr(Stdio::null()).status();
    if !own.is_ok_and(|status| status.success()) {
        if ask {
            say::info("Keeping your server running after you log out needs administrator rights once.");
        }
        if sudo(ask, &["loginctl", "enable-linger", &user]).is_err() {
            return false;
        }
    }
    wait_for_user_manager();
    true
}

fn wait_for_user_manager() {
    for _ in 0..100 {
        if has_user_manager() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn has_user_manager() -> bool {
    runtime_dir().join("systemd/private").exists()
}

/// Where the user's service manager listens, which `su` and `sudo -u` don't say.
fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })),
    }
}

fn user_command(program: &str) -> Command {
    let mut command = Command::new(program);
    command.arg("--user").env("XDG_RUNTIME_DIR", runtime_dir());
    command
}

fn user_systemctl(arguments: &[&str]) -> anyhow::Result<()> {
    let status = user_command("systemctl").args(arguments).status().context("systemctl isn't available.")?;
    if !status.success() {
        bail!("systemctl --user {} failed.", arguments.join(" "));
    }
    Ok(())
}

/// `ask` lets sudo ask for a password; without it, sudo only does what needs none.
fn sudo(ask: bool, arguments: &[&str]) -> anyhow::Result<()> {
    let mut command = Command::new("sudo");
    if !ask {
        command.arg("-n").stderr(Stdio::null());
    }
    let status = command.args(arguments).status().context("sudo isn't available.")?;
    if !status.success() {
        bail!("sudo {} failed.", arguments.join(" "));
    }
    Ok(())
}

fn place_binary(current: &Path, target: &Path) -> anyhow::Result<PathBuf> {
    if current == target {
        return Ok(target.to_path_buf());
    }
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder).with_context(|| format!("{} can't be created.", folder.display()))?;
    }
    // A running binary can't be overwritten, but it can be replaced.
    let staged = target.with_file_name(".motile.new");
    std::fs::copy(current, &staged).with_context(|| format!("{} can't be written.", staged.display()))?;
    std::fs::rename(&staged, target)?;
    Ok(target.to_path_buf())
}

fn systemctl(arguments: &[&str]) -> anyhow::Result<()> {
    let status = Command::new("systemctl").args(arguments).status().context("systemctl isn't available.")?;
    if !status.success() {
        bail!("systemctl {} failed.", arguments.join(" "));
    }
    Ok(())
}

/// The agent runs in the user's desktop session, where the agents find the Keychain, the
/// simulators and code signing. It starts when the user logs in, so with automatic login it
/// survives a reboot too.
pub fn agent_plist(binary: &Path, data_dir: &Path, log: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{AGENT_LABEL}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{binary}</string>\n\
         \t\t<string>run</string>\n\
         \t\t<string>--data-dir</string>\n\
         \t\t<string>{data_dir}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         \t<key>KeepAlive</key>\n\
         \t<true/>\n\
         \t<key>ProcessType</key>\n\
         \t<string>Interactive</string>\n\
         \t<key>StandardOutPath</key>\n\
         \t<string>{log}</string>\n\
         \t<key>StandardErrorPath</key>\n\
         \t<string>{log}</string>\n\
         </dict>\n\
         </plist>\n",
        binary = xml_text(binary),
        data_dir = xml_text(data_dir),
        log = xml_text(log),
    )
}

fn xml_text(path: &Path) -> String {
    xml_escape(&path.display().to_string())
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Reloads the Mac launch agent when this process runs under it and launchd's copy of the plist is
/// out of date: an older plist gains `ProcessType = Interactive`, or the plist names a folder other
/// than the one this process was started with, as after the server's folder moved. When it says
/// yes, this process is about to be stopped and started again by launchd.
pub fn refresh_agent_plist(data_dir: &Path) -> bool {
    if !is_mac() {
        return false;
    }
    let Ok(path) = agent_plist_path() else { return false };
    let Ok(contents) = std::fs::read_to_string(&path) else { return false };
    let updated = with_interactive_process_type(&contents, data_dir);
    if let Some(updated) = &updated
        && let Err(error) = write_plist(&path, updated)
    {
        tracing::warn!(path = %path.display(), "couldn't update the launch agent plist: {error}");
        return false;
    }
    let arguments: Vec<String> = std::env::args().collect();
    if updated.is_none() && !started_for_another_folder(&arguments, &contents, data_dir) {
        return false;
    }
    let domain = gui_domain();
    if !runs_as_launch_agent(&domain) {
        return false;
    }
    match hand_over_launch_agent(&domain, &path) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!("couldn't reload {AGENT_LABEL} after updating its plist: {error:#}");
            false
        }
    }
}

fn write_plist(path: &Path, contents: &str) -> std::io::Result<()> {
    let staged = path.with_file_name(format!(".{AGENT_LABEL}.plist.new"));
    std::fs::write(&staged, contents)?;
    std::fs::rename(&staged, path)
}

fn runs_as_launch_agent(domain: &str) -> bool {
    let Ok(output) = Command::new("launchctl").args(["print", &format!("{domain}/{AGENT_LABEL}")]).output() else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    launchctl_pid(&String::from_utf8_lossy(&output.stdout)) == Some(std::process::id())
}

fn launchctl_pid(output: &str) -> Option<u32> {
    output.lines().find_map(|line| line.trim().strip_prefix("pid = ")?.trim().parse().ok())
}

/// Runs `bootout` + `bootstrap` in a transient one-shot launchd job outside `app.motile.server`
/// so launchd's teardown of this job doesn't kill the reload before `bootstrap` runs.
fn hand_over_launch_agent(domain: &str, plist: &Path) -> anyhow::Result<()> {
    let label = format!("{AGENT_LABEL}.reload.{}", std::process::id());
    let helper = std::env::temp_dir().join(format!("{label}.plist"));
    std::fs::write(&helper, reload_agent_plist(&label, domain, plist, &helper))?;
    if let Err(error) = launchctl(&["bootstrap", domain, &helper.to_string_lossy()]) {
        let _ = std::fs::remove_file(&helper);
        return Err(error);
    }
    Ok(())
}

fn reload_agent_plist(label: &str, domain: &str, plist: &Path, helper: &Path) -> String {
    let script = format!(
        "launchctl bootout \"$1/{AGENT_LABEL}\"; \
         i=0; while [ \"$i\" -lt 100 ]; do \
           launchctl print \"$1/{AGENT_LABEL}\" >/dev/null 2>&1 || break; \
           sleep 0.1; i=$((i + 1)); \
         done; \
         for _ in 1 2 3 4 5; do \
           launchctl bootstrap \"$1\" \"$2\" && break; \
           sleep 0.5; \
         done; \
         rm -f \"$3\"; \
         launchctl bootout \"$1/$4\" >/dev/null 2>&1 || true"
    );
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{label}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>/bin/sh</string>\n\
         \t\t<string>-c</string>\n\
         \t\t<string>{script}</string>\n\
         \t\t<string>sh</string>\n\
         \t\t<string>{domain}</string>\n\
         \t\t<string>{plist}</string>\n\
         \t\t<string>{helper}</string>\n\
         \t\t<string>{label}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         </dict>\n\
         </plist>\n",
        label = xml_escape(label),
        script = xml_escape(&script),
        domain = xml_escape(domain),
        plist = xml_text(plist),
        helper = xml_text(helper),
    )
}

fn with_interactive_process_type(plist: &str, data_dir: &Path) -> Option<String> {
    if plist.contains("<key>ProcessType</key>") {
        return None;
    }
    let data = format!("<string>{}</string>", xml_text(data_dir));
    if !plist.contains(&data) {
        return None;
    }
    let end = plist.rfind("</dict>")?;
    let mut updated = String::with_capacity(plist.len() + 64);
    updated.push_str(&plist[..end]);
    updated.push_str("\t<key>ProcessType</key>\n\t<string>Interactive</string>\n");
    updated.push_str(&plist[end..]);
    Some(updated)
}

/// The plist names `data_dir`, but this process was started with another `--data-dir`, so the job
/// launchd holds still has the old arguments.
fn started_for_another_folder(arguments: &[String], plist: &str, data_dir: &Path) -> bool {
    let Some(started) = arguments.iter().skip_while(|argument| *argument != "--data-dir").nth(1) else {
        return false;
    };
    Path::new(started) != data_dir && plist.contains(&format!("<string>{}</string>", xml_text(data_dir)))
}

fn install_agent(data_dir: &Path) -> anyhow::Result<bool> {
    if is_root() {
        bail!("On a Mac, run the install command as the user whose desktop the agents should use, not as root.");
    }
    let home = home_dir()?;
    let binary = place_binary(&std::env::current_exe()?, &home.join(".local/bin/motile"))?;
    let log = agent_log()?;
    let plist = agent_plist_path()?;
    std::fs::create_dir_all(plist.parent().unwrap_or(&home))?;
    std::fs::write(&plist, agent_plist(&binary, data_dir, &log))?;

    let domain = gui_domain();
    stop_agent(&domain);
    if launchctl(&["print", &domain]).is_err() {
        say::info("Installed the service. It starts when you log in on this Mac's desktop.");
        note_about_automatic_login();
        return Ok(false);
    }
    launchctl(&["bootstrap", &domain, &plist.to_string_lossy()])?;
    say::success(format!("Installed {} and started {AGENT_LABEL}.", binary.display()));
    note_about_automatic_login();
    Ok(true)
}

/// `bootout` returns before the service is gone, and starting the same label fails until it is.
fn stop_agent(domain: &str) {
    let service = format!("{domain}/{AGENT_LABEL}");
    let _ = launchctl(&["bootout", &service]);
    for _ in 0..400 {
        if launchctl(&["print", &service]).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

fn uninstall_agent() -> anyhow::Result<()> {
    stop_agent(&gui_domain());
    let _ = std::fs::remove_file(agent_plist_path()?);
    println!("Removed {AGENT_LABEL}. Threads and the device key are still in the data folder.");
    Ok(())
}

fn agent_state() -> String {
    let Ok(output) = Command::new("launchctl").args(["print", &format!("{}/{AGENT_LABEL}", gui_domain())]).output()
    else {
        return "unknown".to_string();
    };
    if !output.status.success() {
        return "not installed".to_string();
    }
    match String::from_utf8_lossy(&output.stdout).contains("state = running") {
        true => "running".to_string(),
        false => "not running".to_string(),
    }
}

/// Without automatic login, the agent only starts once someone logs in after a reboot.
fn note_about_automatic_login() {
    let output =
        Command::new("defaults").args(["read", "/Library/Preferences/com.apple.loginwindow", "autoLoginUser"]).output();
    let automatic = output.map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string()).unwrap_or_default();
    if automatic == user_name() {
        return;
    }
    say::info(
        "After a restart, your server starts once you log in on this Mac. To have it start by itself, turn on \
         automatic login in System Settings > Users & Groups.",
    );
}

fn gui_domain() -> String {
    format!("gui/{}", unsafe { libc::getuid() })
}

/// The files that say how the service runs the server, those of them that are there.
pub fn definitions() -> Vec<PathBuf> {
    let files = match is_mac() {
        true => vec![agent_plist_path().ok()],
        false => vec![user_unit_file().ok(), Some(PathBuf::from(UNIT_FILE))],
    };
    files.into_iter().flatten().filter(|file| file.is_file()).collect()
}

/// Has systemd read the units again after they changed. launchd can't, so `refresh_agent_plist`
/// reloads the launch agent when the server starts.
pub fn reread_definitions() {
    if is_mac() {
        return;
    }
    let reread = match is_root() {
        true => systemctl(&["daemon-reload"]),
        false => user_systemctl(&["daemon-reload"]),
    };
    if let Err(error) = reread {
        tracing::warn!("systemd didn't read the server's unit again: {error:#}");
    }
}

fn agent_plist_path() -> anyhow::Result<PathBuf> {
    Ok(home_dir()?.join("Library/LaunchAgents").join(format!("{AGENT_LABEL}.plist")))
}

fn agent_log() -> anyhow::Result<PathBuf> {
    Ok(home_dir()?.join("Library/Logs/motile.log"))
}

fn launchctl(arguments: &[&str]) -> anyhow::Result<()> {
    let output = Command::new("launchctl").args(arguments).output().context("launchctl isn't available.")?;
    if !output.status.success() {
        bail!("launchctl {} failed: {}", arguments.join(" "), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_service_tells_claude_code_it_is_sandboxed() {
        let root = unit(Path::new("/usr/local/bin/motile"), Path::new("/root/.local/share/motile"));
        assert!(root.contains("User=root\nEnvironment=IS_SANDBOX=1\n"));
        assert!(root.contains("ExecStart=/usr/local/bin/motile run --data-dir /root/.local/share/motile\n"));
    }

    #[test]
    fn a_users_service_runs_their_own_binary_from_boot() {
        let user = user_unit(Path::new("/home/ann/.local/bin/motile"), Path::new("/home/ann/.local/share/motile"));
        assert!(user.contains("ExecStart=/home/ann/.local/bin/motile run --data-dir /home/ann/.local/share/motile\n"));
        assert!(user.contains("WantedBy=default.target\n"));
        assert!(!user.contains("User="));
        assert!(!user.contains(SANDBOX_VARIABLE));
    }

    #[test]
    fn the_machines_unit_says_whose_server_it_runs() {
        assert_eq!(unit_user("[Service]\nUser=ann\nExecStart=/usr/local/bin/motile run\n"), Some("ann"));
        assert_eq!(unit_user("[Service]\nExecStart=/usr/local/bin/motile run\n"), None);
    }

    #[test]
    fn a_server_knows_when_the_machines_unit_runs_it() {
        assert!(in_legacy_unit("0::/system.slice/motile.service\n"));
        assert!(in_legacy_unit("12:pids:/system.slice/motile.service\n1:name=systemd:/system.slice/motile.service\n"));
        assert!(!in_legacy_unit("0::/user.slice/user-1000.slice/user@1000.service/app.slice/motile.service\n"));
        assert!(!in_legacy_unit("0::/user.slice/user-1000.slice/session-3.scope\n"));
    }

    #[test]
    fn paths_are_escaped_for_xml() {
        let plist = agent_plist(Path::new("/Users/a&b/motile"), Path::new("/data"), Path::new("/log"));
        assert!(plist.contains("<string>/Users/a&amp;b/motile</string>"));
        assert!(plist.contains("<key>ProcessType</key>\n\t<string>Interactive</string>"));
    }

    #[test]
    fn old_agent_plist_gains_interactive_process_type_once() {
        let old = "<dict>\n\t<string>/data</string>\n\t<string>--port</string>\n</dict>\n";
        let updated = with_interactive_process_type(old, Path::new("/data")).unwrap();
        assert!(updated.contains("<key>ProcessType</key>\n\t<string>Interactive</string>\n</dict>"));
        assert!(updated.contains("<string>--port</string>"));
        assert_eq!(with_interactive_process_type(&updated, Path::new("/data")), None);
        assert_eq!(with_interactive_process_type(old, Path::new("/other")), None);
    }

    #[test]
    fn agent_started_for_the_folder_from_before_is_reloaded_once_its_plist_names_the_new_one() {
        let arguments = |data: &str| ["motile", "run", "--data-dir", data].map(String::from);
        let moved = "<dict>\n\t\t<string>--data-dir</string>\n\t\t<string>/Users/a/.motile</string>\n</dict>\n";
        let before =
            "<dict>\n\t\t<string>--data-dir</string>\n\t\t<string>/Users/a/.local/share/motile</string>\n</dict>\n";
        let data = Path::new("/Users/a/.motile");
        assert!(started_for_another_folder(&arguments("/Users/a/.local/share/motile"), moved, data));
        assert!(!started_for_another_folder(&arguments("/Users/a/.motile"), moved, data));
        assert!(!started_for_another_folder(&arguments("/Users/a/.local/share/motile"), before, data));
        assert!(!started_for_another_folder(&["motile".into(), "run".into()], moved, data));
    }

    #[test]
    fn launchctl_output_says_which_process_the_agent_runs() {
        let output = "gui/501/app.motile.server = {\n\tstate = running\n\tpid = 53592\n\tspawn type = daemon (3)\n}\n";
        assert_eq!(launchctl_pid(output), Some(53592));
        assert_eq!(launchctl_pid("gui/501/app.motile.server = {\n\tstate = not running\n}\n"), None);
    }

    #[test]
    fn reload_plist_escapes_script_and_paths() {
        let plist = reload_agent_plist(
            "app.motile.server.reload.42",
            "gui/501",
            Path::new("/Users/a&b/Library/LaunchAgents/app.motile.server.plist"),
            Path::new("/tmp/app.motile.server.reload.42.plist"),
        );
        assert!(plist.contains("<string>app.motile.server.reload.42</string>"));
        assert!(plist.contains("&amp;&amp; break"));
        assert!(plist.contains("&gt;/dev/null 2&gt;&amp;1"));
        assert!(plist.contains("<string>/Users/a&amp;b/Library/LaunchAgents/app.motile.server.plist</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(!plist.contains("<key>KeepAlive</key>"));
    }
}

/// What installing the service tells the person running setup, in its prompts' style.
mod say {
    pub fn info(message: impl std::fmt::Display) {
        let _ = cliclack::log::info(message);
    }

    pub fn success(message: impl std::fmt::Display) {
        let _ = cliclack::log::success(message);
    }

    pub fn warning(message: impl std::fmt::Display) {
        let _ = cliclack::log::warning(message);
    }
}
