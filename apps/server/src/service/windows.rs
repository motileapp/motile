//! A scheduled task that starts the server when the user logs in, in their desktop session, where
//! the agents find the screen, Cua Driver and the user's sign-ins. Never a Windows service: those
//! run in session 0, with no desktop. A trigger every minute starts it again after a crash; a
//! second server on the folder exits at once.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess,
};

use super::say;
use crate::lifetime;

const TASK: &str = "Motile";
const PROGRAMS: [&str; 2] = ["motile.exe", "motilew.exe"];
const SETTINGS_KEY: &str = r"Software\Motile";
/// How long a server may take to stop by itself before it is ended.
const STOP_WITHIN: Duration = Duration::from_secs(20);
/// How long setup waits for the server it started.
const START_WITHIN: Duration = Duration::from_secs(20);

/// Says whether the server is running afterwards.
pub fn install(data_dir: &Path) -> anyhow::Result<bool> {
    if is_elevated() {
        say::warning(
            "This window runs as administrator. The server runs as you, without it; agents can't answer the \
             prompts administrator rights bring up.",
        );
    }
    let folder = place_programs()?;
    add_to_path(&folder);
    record_data_dir(data_dir)?;
    if let Err(error) = protect_data_folder(data_dir) {
        say::warning(format!("Couldn't keep {} to you alone: {error:#}", data_dir.display()));
    }
    stop_server(data_dir);
    register(&folder.join("motilew.exe"), data_dir)?;
    schtasks(&["/Change", "/TN", TASK, "/ENABLE"])?;
    run_task();
    let started = Instant::now();
    while !lifetime::is_running(data_dir) && started.elapsed() < START_WITHIN {
        std::thread::sleep(Duration::from_millis(250));
    }
    if !lifetime::is_running(data_dir) {
        say::warning("The server didn't start. See why with: motile logs");
        return Ok(false);
    }
    say::success(format!("Installed {} and started it.", folder.display()));
    say::info(
        "If Windows asks whether to let Motile use the network, allow it, so your clients reach it directly. A \
         `motile run` in a terminal asks once more.",
    );
    say::info(
        "Your server starts when you log in. To have it start after a restart by itself, turn on automatic \
         login (Sysinternals Autologon).",
    );
    Ok(true)
}

pub fn uninstall(data_dir: &Path) -> anyhow::Result<()> {
    let _ = schtasks(&["/Change", "/TN", TASK, "/DISABLE"]);
    stop_server(data_dir);
    let _ = schtasks(&["/Delete", "/TN", TASK, "/F"]);
    println!("Removed the {TASK} task. Threads and the device key are still in the data folder.");
    Ok(())
}

/// What `motile status` says about the service.
pub fn state(data_dir: &Path) -> String {
    let Some(task) = task_xml() else { return "not installed".to_string() };
    if lifetime::is_running(data_dir) {
        return "running".to_string();
    }
    if is_disabled(&task) {
        return "stopped (run: motile start)".to_string();
    }
    "not running".to_string()
}

/// Follows the server's log.
pub fn logs(data_dir: &Path) -> anyhow::Result<()> {
    lifetime::follow_log(&lifetime::log_file(data_dir))
}

/// Stops the server until `start`. The task is turned off first, so its trigger can't start it
/// again midway.
pub fn stop(data_dir: &Path) -> anyhow::Result<()> {
    if task_xml().is_some() {
        schtasks(&["/Change", "/TN", TASK, "/DISABLE"])?;
    }
    match stop_server(data_dir) {
        true => println!("Stopped the server. Start it again with: motile start"),
        false => println!("The server wasn't running."),
    }
    Ok(())
}

pub fn start(data_dir: &Path) -> anyhow::Result<()> {
    if task_xml().is_none() {
        bail!("The service isn't installed. Run: motile setup");
    }
    schtasks(&["/Change", "/TN", TASK, "/ENABLE"])?;
    run_task();
    let started = Instant::now();
    while !lifetime::is_running(data_dir) && started.elapsed() < START_WITHIN {
        std::thread::sleep(Duration::from_millis(250));
    }
    match lifetime::is_running(data_dir) {
        true => println!("Started the server."),
        false => println!("The server didn't start. See why with: motile logs"),
    }
    Ok(())
}

/// Has the task start the server, which does nothing while one runs.
pub fn run_task() {
    let _ = schtasks(&["/Run", "/TN", TASK]);
}

/// Stops the server running on the folder: asked first, as `motile stop` asks, then ended. True
/// when one ran.
pub fn stop_server(data_dir: &Path) -> bool {
    let Some(process_id) = lifetime::running_process(data_dir) else { return false };
    let stop = lifetime::stop_file(data_dir);
    let _ = std::fs::write(&stop, "");
    let started = Instant::now();
    while lifetime::is_running(data_dir) && started.elapsed() < STOP_WITHIN {
        std::thread::sleep(Duration::from_millis(250));
    }
    if lifetime::is_running(data_dir) && is_ours(process_id) {
        terminate(process_id);
        let started = Instant::now();
        while lifetime::is_running(data_dir) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = std::fs::remove_file(stop);
    true
}

/// The folder setup recorded, for the commands run without `--data-dir`.
pub fn recorded_data_dir() -> Option<PathBuf> {
    let key = windows_registry::CURRENT_USER.open(SETTINGS_KEY).ok()?;
    key.get_string("DataDir").ok().filter(|folder| !folder.is_empty()).map(PathBuf::from)
}

fn record_data_dir(data_dir: &Path) -> anyhow::Result<()> {
    let key = windows_registry::CURRENT_USER.create(SETTINGS_KEY)?;
    key.set_string("DataDir", data_dir.to_string_lossy())?;
    Ok(())
}

pub fn move_to_user_unit(_data_dir: &Path) -> bool {
    false
}

pub fn refresh_agent_plist(_data_dir: &Path) -> bool {
    false
}

/// The files that say how the service runs the server: the task lives in Task Scheduler instead.
pub fn definitions() -> Vec<PathBuf> {
    Vec::new()
}

pub fn reread_definitions() {}

/// Where the programs live: the user's own, so updates need no administrator.
fn programs_folder() -> anyhow::Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA isn't set.")?;
    Ok(PathBuf::from(local).join("Programs").join("Motile"))
}

/// Copies both programs to their folder, unless they run from there already.
fn place_programs() -> anyhow::Result<PathBuf> {
    let current = std::env::current_exe()?;
    let from = current.parent().context("The program has no folder.")?;
    let folder = programs_folder()?;
    std::fs::create_dir_all(&folder).with_context(|| format!("{} can't be created.", folder.display()))?;
    if crate::platform::canonicalize(from).ok() == crate::platform::canonicalize(&folder).ok() {
        return Ok(folder);
    }
    for name in PROGRAMS {
        let source = from.join(name);
        if !source.is_file() {
            bail!("{} should be beside {}.", name, current.display());
        }
        let target = folder.join(name);
        let staged = folder.join(format!("{name}.new"));
        std::fs::copy(&source, &staged).with_context(|| format!("{} can't be written.", staged.display()))?;
        if target.exists() {
            // A running program can't be overwritten, but it can be moved aside.
            let aside = folder.join(format!("{name}.old-{}", std::process::id()));
            let _ = std::fs::rename(&target, aside);
        }
        std::fs::rename(&staged, &target).with_context(|| format!("{} can't be replaced.", target.display()))?;
    }
    Ok(folder)
}

/// Puts the folder on the user's `PATH`, so `motile` works in a new terminal.
fn add_to_path(folder: &Path) {
    let Ok(key) = windows_registry::CURRENT_USER.create("Environment") else { return };
    let path = key.get_string("Path").unwrap_or_default();
    let folder_text = folder.to_string_lossy();
    let present = path.split(';').any(|entry| entry.trim_end_matches('\\').eq_ignore_ascii_case(&folder_text));
    if present {
        return;
    }
    let updated = match path.trim_end_matches(';') {
        "" => folder_text.into_owned(),
        path => format!("{path};{folder_text}"),
    };
    if key.set_expand_string("Path", updated).is_ok() {
        announce_environment();
    }
}

fn register(program: &Path, data_dir: &Path) -> anyhow::Result<()> {
    let sid = user_sid().context("Your account's SID couldn't be read.")?;
    let now = jiff::Timestamp::now().as_second();
    let start = jiff::Timestamp::from_second(now).map(|now| now.to_string()).unwrap_or_default();
    let xml = task_definition(program, data_dir, &sid, &start);
    let file = std::env::temp_dir().join(format!("motile-task-{}.xml", std::process::id()));
    let encoded: Vec<u8> = [0xFEFFu16].into_iter().chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(&file, encoded)?;
    let registered = schtasks(&["/Create", "/TN", TASK, "/XML", &file.to_string_lossy(), "/F"]);
    let _ = std::fs::remove_file(&file);
    registered.context("The task couldn't be registered.")
}

/// The task: at logon and every minute from now on, in the user's session, with their rights only,
/// at normal priority (a task's default is below it, which the agents would inherit), for as long
/// as it runs, on battery too.
pub fn task_definition(program: &Path, data_dir: &Path, sid: &str, start: &str) -> String {
    let folder = program.parent().unwrap_or(Path::new("."));
    let arguments = format!("run --data-dir \"{}\"", data_dir.display());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Runs the Motile server in your session.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{sid}</UserId>
    </LogonTrigger>
    <TimeTrigger>
      <Repetition>
        <Interval>PT1M</Interval>
        <StopAtDurationEnd>false</StopAtDurationEnd>
      </Repetition>
      <StartBoundary>{start}</StartBoundary>
      <Enabled>true</Enabled>
    </TimeTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{program}</Command>
      <Arguments>{arguments}</Arguments>
      <WorkingDirectory>{folder}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#,
        sid = xml_escape(sid),
        start = xml_escape(start),
        program = xml_escape(&program.to_string_lossy()),
        arguments = xml_escape(&arguments),
        folder = xml_escape(&folder.to_string_lossy()),
    )
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The task as Task Scheduler has it, as XML, which is the same in every language Windows speaks.
fn task_xml() -> Option<String> {
    let output = crate::platform::std_command("schtasks.exe").args(["/Query", "/TN", TASK, "/XML"]).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Whether the task itself is off, as `motile stop` leaves it, rather than one of its triggers.
fn is_disabled(task: &str) -> bool {
    let Some(settings) = task.split("<Settings>").nth(1).and_then(|rest| rest.split("</Settings>").next()) else {
        return false;
    };
    settings.contains("<Enabled>false</Enabled>")
}

fn schtasks(arguments: &[&str]) -> anyhow::Result<()> {
    let output = crate::platform::std_command("schtasks.exe")
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .context("schtasks isn't available.")?;
    if !output.status.success() {
        bail!("schtasks {} failed: {}", arguments.join(" "), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

/// Whether the process is one of the server's programs, so a reused process id is never ended.
fn is_ours(process_id: u32) -> bool {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
    if process.is_null() {
        return false;
    }
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let read = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) };
    unsafe { CloseHandle(process) };
    if read == 0 {
        return false;
    }
    let image = PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]));
    let name = image.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
    PROGRAMS.contains(&name.as_str())
}

fn terminate(process_id: u32) {
    let process = unsafe { OpenProcess(PROCESS_TERMINATE, 0, process_id) };
    if process.is_null() {
        return;
    }
    unsafe { TerminateProcess(process, 1) };
    unsafe { CloseHandle(process) };
}

fn with_token<T>(read: impl FnOnce(HANDLE) -> Option<T>) -> Option<T> {
    let mut token: HANDLE = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let value = read(token);
    unsafe { CloseHandle(token) };
    value
}

/// The SID of the user running this, which names Microsoft and Entra accounts too.
pub fn user_sid() -> Option<String> {
    with_token(|token| {
        let mut length = 0;
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut length) };
        let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
        let read = unsafe { GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), length, &mut length) };
        if read == 0 {
            return None;
        }
        let user = unsafe { &*(buffer.as_ptr() as *const TOKEN_USER) };
        let mut text: *mut u16 = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) } == 0 {
            return None;
        }
        let mut length = 0;
        while unsafe { *text.add(length) } != 0 {
            length += 1;
        }
        let sid = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
        unsafe { LocalFree(text.cast()) };
        Some(sid)
    })
}

fn is_elevated() -> bool {
    with_token(|token| {
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut length = 0;
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenElevation,
                (&raw mut elevation).cast(),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut length,
            )
        };
        (read != 0).then_some(elevation.TokenIsElevated != 0)
    })
    .unwrap_or(false)
}

/// Tells the programs that run, Explorer first, that the user's variables changed.
fn announce_environment() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    let name: Vec<u16> = "Environment".encode_utf16().chain(Some(0)).collect();
    let mut result = 0;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            name.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            5000,
            &mut result,
        )
    };
}

/// The groups a server's folder must not let in: its device key and the agents' sign-ins are in it.
const BROAD_GROUPS: [&str; 3] = ["S-1-5-32-545", "S-1-5-11", "S-1-1-0"];

/// Lets only the user, the system and administrators into a server's folder outside the user's
/// profile, whose own permissions already do. Only when it lets in more, since it rewrites every
/// file below; the entries below it of its own, as Codex's sandbox adds, stay.
pub fn protect_data_folder(data_dir: &Path) -> anyhow::Result<()> {
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let data = data_dir.to_string_lossy();
    if !profile.is_empty() && motile_protocol::paths::is_within(&data, &profile) {
        return Ok(());
    }
    if !grants_broadly(data_dir) {
        return Ok(());
    }
    let sid = user_sid().context("Your account's SID couldn't be read.")?;
    let grants =
        [format!("*{sid}:(OI)(CI)F"), "*S-1-5-18:(OI)(CI)F".to_string(), "*S-1-5-32-544:(OI)(CI)F".to_string()];
    let mut command = crate::platform::std_command("icacls.exe");
    command.arg(data_dir).args(["/inheritance:r", "/grant:r"]).args(&grants).arg("/Q");
    let granted = command.stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !granted.success() {
        bail!("icacls couldn't change the folder's permissions.");
    }
    let removed: Vec<String> = BROAD_GROUPS.iter().map(|group| format!("*{group}")).collect();
    let _ = crate::platform::std_command("icacls.exe")
        .arg(data_dir)
        .arg("/remove:g")
        .args(&removed)
        .arg("/Q")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

/// Whether the folder lets in users other than its owner, the system and administrators.
fn grants_broadly(folder: &Path) -> bool {
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, GetAce, PSECURITY_DESCRIPTOR,
    };
    use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;

    let name: Vec<u16> = folder.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let read = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if read != 0 || dacl.is_null() {
        return false;
    }
    let count = unsafe { (*dacl).AceCount };
    let mut broad = false;
    for index in 0..u32::from(count) {
        let mut ace: *mut std::ffi::c_void = std::ptr::null_mut();
        if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
            continue;
        }
        let allowed = unsafe { &*(ace as *const ACCESS_ALLOWED_ACE) };
        if u32::from(allowed.Header.AceType) != ACCESS_ALLOWED_ACE_TYPE {
            continue;
        }
        let sid = (&raw const allowed.SidStart).cast_mut().cast();
        let mut text: *mut u16 = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            continue;
        }
        let mut length = 0;
        while unsafe { *text.add(length) } != 0 {
            length += 1;
        }
        let sid = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
        unsafe { LocalFree(text.cast()) };
        broad |= BROAD_GROUPS.contains(&sid.as_str());
    }
    unsafe { LocalFree(descriptor) };
    broad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_task_runs_the_windowless_server_in_the_users_session() {
        let task = task_definition(
            Path::new(r"C:\Users\a&b\AppData\Local\Programs\Motile\motilew.exe"),
            Path::new(r"C:\Users\a&b\.motile"),
            "S-1-5-21-1-2-3-1001",
            "2026-12-16T10:00:00",
        );
        assert!(task.contains(r"<Command>C:\Users\a&amp;b\AppData\Local\Programs\Motile\motilew.exe</Command>"));
        assert!(task.contains(r"<Arguments>run --data-dir &quot;C:\Users\a&amp;b\.motile&quot;</Arguments>"));
        assert!(task.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(task.contains("<Priority>5</Priority>"));
        assert!(task.contains("<Interval>PT1M</Interval>"));
        assert!(!is_disabled(&task));
        assert!(is_disabled(
            &task.replace("<Enabled>true</Enabled>\n    <Hidden>", "<Enabled>false</Enabled>\n    <Hidden>")
        ));
    }
}
