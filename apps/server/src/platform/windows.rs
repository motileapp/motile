use std::collections::HashMap;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
    TerminateProcess,
};

use super::Stop;

pub(super) fn hide_window(command: &mut std::process::Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

pub(super) fn executable_extensions() -> Vec<String> {
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
    extensions
        .split(';')
        .map(|extension| extension.trim().to_ascii_lowercase())
        .filter(|extension| matches!(extension.as_str(), ".exe" | ".cmd" | ".bat" | ".com"))
        .collect()
}

pub(super) fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

pub fn is_executable(path: &Path) -> bool {
    let runnable = path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| {
        let extension = format!(".{}", extension.to_ascii_lowercase());
        executable_extensions().contains(&extension)
    });
    runnable && path.is_file()
}

/// A job object: what a process and everything it starts run in, ended together.
struct Job(HANDLE);

unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    fn new() -> io::Result<Self> {
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Self(handle);
        job.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        Ok(job)
    }

    fn limit(&self, flags: JOB_OBJECT_LIMIT) -> io::Result<()> {
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = flags;
        let set = unsafe {
            SetInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn terminate(&self) {
        unsafe { TerminateJobObject(self.0, 1) };
    }

    fn running(&self) -> u32 {
        let mut information: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let queried = unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                (&raw mut information).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        if queried == 0 { 0 } else { information.ActiveProcesses }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// The jobs of the groups that run, by the process that leads each.
static JOBS: LazyLock<Mutex<HashMap<u32, Weak<Job>>>> = LazyLock::new(Mutex::default);

fn job_of(process_id: u32) -> Option<Arc<Job>> {
    JOBS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&process_id).and_then(Weak::upgrade)
}

/// A child in a job of its own, so stopping it stops what it started. Dropping it ends whatever
/// of the group still runs, as the process group's end does elsewhere.
pub struct Group {
    process_id: u32,
    job: Arc<Job>,
}

impl Group {
    pub fn process_id(&self) -> u32 {
        self.process_id
    }

    /// Lets what still runs of the group go on without it.
    pub fn let_go(self) {
        let _ = self.job.limit(0);
    }

    /// Waits until nothing of the group runs any more, up to `within`.
    pub async fn ended(&self, within: std::time::Duration) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        while self.job.running() > 0 {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        true
    }

    /// Ends whatever of the group still runs and waits until it has, up to `within`.
    pub async fn end(&self, within: std::time::Duration) {
        self.job.terminate();
        self.ended(within).await;
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let mut jobs = JOBS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if jobs.get(&self.process_id).is_some_and(|job| job.ptr_eq(&Arc::downgrade(&self.job))) {
            jobs.remove(&self.process_id);
        }
    }
}

/// Starts the command suspended, puts it in a new job, and only then lets it run, so nothing it
/// starts escapes the job. What runs in a group is child work, below the server's priority.
pub fn spawn_group(command: &mut tokio::process::Command) -> io::Result<(tokio::process::Child, Group)> {
    let job = Job::new()?;
    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED | BELOW_NORMAL_PRIORITY_CLASS);
    let child = command.spawn()?;
    let Some(handle) = child.raw_handle() else { return Err(io::Error::other("The process ended at once.")) };
    let process_id = child.id().unwrap_or_default();
    let group = enter(job, handle as HANDLE, process_id)?;
    Ok((child, group))
}

pub fn spawn_group_std(command: &mut std::process::Command) -> io::Result<(std::process::Child, Group)> {
    let job = Job::new()?;
    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED | BELOW_NORMAL_PRIORITY_CLASS);
    let child = command.spawn()?;
    let group = enter(job, child.as_raw_handle() as HANDLE, child.id())?;
    Ok((child, group))
}

fn enter(job: Job, process: HANDLE, process_id: u32) -> io::Result<Group> {
    let entered = unsafe { AssignProcessToJobObject(job.0, process) } != 0;
    if !entered || !resume(process_id) {
        let error = io::Error::last_os_error();
        unsafe { TerminateProcess(process, 1) };
        return Err(error);
    }
    let job = Arc::new(job);
    JOBS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(process_id, Arc::downgrade(&job));
    Ok(Group { process_id, job })
}

/// Resumes the threads of a process started suspended: std never hands out its thread's handle.
fn resume(process_id: u32) -> bool {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    let mut resumed = false;
    let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == process_id {
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if !thread.is_null() {
                resumed |= unsafe { ResumeThread(thread) } != u32::MAX;
                unsafe { CloseHandle(thread) };
            }
        }
        more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    resumed
}

/// Ends the group the process `process_id` leads. Windows has no interrupt to send a process
/// without a console, so the agents are asked to stop by their own protocols first.
pub fn stop_group(process_id: u32, stop: Stop) {
    if stop == Stop::Interrupt {
        return;
    }
    if let Some(job) = job_of(process_id) {
        job.terminate();
    }
}

pub fn group_alive(process_id: u32) -> bool {
    job_of(process_id).is_some_and(|job| job.running() > 0)
}

pub fn lower_child_priority(command: &mut tokio::process::Command) {
    command.as_std_mut().creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
}

pub fn hostname() -> String {
    std::env::var("COMPUTERNAME").ok().filter(|name| !name.is_empty()).unwrap_or_else(|| "server".to_string())
}

/// Windows has no login shell; the terminal runs PowerShell.
pub fn login_shell() -> String {
    powershell().to_string_lossy().into_owned()
}

/// `pwsh.exe` when it is installed, otherwise the PowerShell Windows comes with.
pub fn powershell() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if let Some(pwsh) = std::env::split_paths(&path).map(|folder| folder.join("pwsh.exe")).find(|pwsh| pwsh.is_file()) {
        return pwsh;
    }
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Windows has no root; an elevated server is still one user's.
pub fn is_root() -> bool {
    false
}

pub fn user_name() -> String {
    std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string())
}

pub fn home_dir() -> anyhow::Result<PathBuf> {
    for variable in ["USERPROFILE", "HOME"] {
        if let Some(home) = std::env::var_os(variable).filter(|home| !home.is_empty()) {
            return Ok(PathBuf::from(home));
        }
    }
    Err(anyhow::anyhow!("USERPROFILE isn't set."))
}

/// Makes `link` a junction to the folder `target`, which needs no privilege, unlike a symlink.
pub fn link_folder(target: &Path, link: &Path) -> io::Result<()> {
    let status = super::std_command("cmd.exe")
        .arg("/d")
        .arg("/c")
        .arg("mklink")
        .arg("/J")
        .arg(for_cmd(link)?)
        .arg(for_cmd(target)?)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    match status.success() {
        true => Ok(()),
        false => Err(io::Error::other(format!("Couldn't link {} to {}.", link.display(), target.display()))),
    }
}

/// `path` as `cmd` reads one: whole, with backslashes only, as a `/` starts a switch there.
fn for_cmd(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    Ok(PathBuf::from(dunce::simplified(&absolute).to_string_lossy().replace('/', "\\")))
}

/// Makes `link` a symlink to the file `target` when Developer Mode allows it. False otherwise.
pub fn link_file(target: &Path, link: &Path) -> io::Result<bool> {
    match std::os::windows::fs::symlink_file(target, link) {
        Ok(()) => Ok(true),
        Err(error) if error.raw_os_error() == Some(1314) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Makes `link` lead to `target`, relative to the link or not: a junction to a folder, and a copy of
/// a file where it can't be linked. One that leads nowhere, or to another machine, is left out.
pub fn place_link(target: &Path, link: &Path) -> io::Result<()> {
    let leads_to = link.parent().unwrap_or(link).join(target);
    if super::local_path(&leads_to).is_err() || !leads_to.exists() {
        return Ok(());
    }
    if leads_to.is_dir() {
        return link_folder(&leads_to, link);
    }
    if link_file(target, link)? {
        return Ok(());
    }
    std::fs::copy(&leads_to, link).map(|_| ())
}

/// Removes a junction or a link, never what it leads to. Rust doesn't count a junction as a
/// folder, yet only `remove_dir` removes one.
pub fn remove_link(link: &Path) -> io::Result<()> {
    use std::os::windows::fs::FileTypeExt;
    let kind = std::fs::symlink_metadata(link)?.file_type();
    match kind.is_dir() || kind.is_symlink_dir() {
        true => std::fs::remove_dir(link),
        false => std::fs::remove_file(link),
    }
}

/// The user's profile already keeps others out.
pub fn write_private(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    std::fs::write(path, contents)
}

pub fn make_private(_path: &Path) -> io::Result<()> {
    Ok(())
}

pub fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// Keeps the machine from sleeping while it lives; Windows lets go of it if the server dies.
pub struct Awake {
    release: Option<std::sync::mpsc::Sender<()>>,
}

/// Keeps the machine from sleeping by itself while the value lives. The display may still sleep,
/// and the user's power settings stay as they are. The request belongs to a thread, so a thread
/// holds it.
pub fn keep_awake() -> Option<Awake> {
    use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
    let (release, released) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("keep-awake".to_string())
        .spawn(move || {
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = released.recv();
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        })
        .ok()?;
    Some(Awake { release: Some(release) })
}

impl Drop for Awake {
    fn drop(&mut self) {
        drop(self.release.take());
    }
}

/// `PATH` as Windows gives a new login: the machine's entries, then the user's.
pub fn registry_path() -> Vec<PathBuf> {
    let machine = windows_registry::LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
        .and_then(|key| key.get_string("Path"));
    let user = windows_registry::CURRENT_USER.open("Environment").and_then(|key| key.get_string("Path"));
    [machine, user]
        .into_iter()
        .flatten()
        .flat_map(|path| std::env::split_paths(&expand(&path)).collect::<Vec<_>>())
        .filter(|folder| !folder.as_os_str().is_empty())
        .collect()
}

/// `%VARIABLE%`s replaced with this process's values.
pub fn expand(text: &str) -> String {
    let mut expanded = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        expanded.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            expanded.push_str(&rest[start..]);
            return expanded;
        };
        let name = &after[..end];
        match std::env::var(name) {
            Ok(value) if !name.is_empty() => expanded.push_str(&value),
            _ => expanded.push_str(&rest[start..start + end + 2]),
        }
        rest = &after[end + 1..];
    }
    expanded.push_str(rest);
    expanded
}

/// Git Bash, which runs the scripts users and agents write, from Git for Windows: where its
/// installer says, else beside the `git` on `PATH` (Scoop's and Chocolatey's shims included),
/// else its usual folders. Never `bash` from `PATH`, where `System32\bash.exe` is WSL's.
pub fn git_bash() -> Option<PathBuf> {
    let installed = [windows_registry::LOCAL_MACHINE, windows_registry::CURRENT_USER].into_iter().find_map(|root| {
        root.open(r"SOFTWARE\GitForWindows").and_then(|key| key.get_string("InstallPath")).ok().map(PathBuf::from)
    });
    let beside_git = || {
        let output = super::std_command("git").arg("--exec-path").output().ok()?;
        let exec_path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        exec_path.ancestors().find(|folder| folder.join(r"bin\bash.exe").is_file()).map(Path::to_path_buf)
    };
    let usual = || {
        let program_files = std::env::var_os("ProgramFiles").map(|folder| PathBuf::from(folder).join("Git"));
        let local = std::env::var_os("LOCALAPPDATA").map(|folder| PathBuf::from(folder).join(r"Programs\Git"));
        [program_files, local].into_iter().flatten().find(|folder| folder.join(r"bin\bash.exe").is_file())
    };
    let root = installed.filter(|root| root.join(r"bin\bash.exe").is_file()).or_else(beside_git).or_else(usual)?;
    Some(root.join(r"bin\bash.exe"))
}

pub(super) fn shell(script: &str) -> io::Result<tokio::process::Command> {
    let Some(bash) = git_bash() else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Git for Windows isn't installed, and its Git Bash runs scripts.",
        ));
    };
    let mut command = super::command(bash);
    command.args(["-c", script]);
    Ok(command)
}

/// What `BROWSER` is set to so that nothing opens a browser on the server's screen: a script that
/// does nothing, since Windows has no `true`.
pub fn no_browser() -> String {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT
        .get_or_init(|| {
            let script = std::env::temp_dir().join("motile-no-browser.cmd");
            let _ = std::fs::write(&script, "@exit /b 0\r\n");
            script.to_string_lossy().into_owned()
        })
        .clone()
}

/// PowerShell running `script` as an installer is run: no profile, no prompts, no progress bars,
/// and what it prints in UTF-8. The script goes encoded, so no quoting can break it.
pub fn powershell_script(script: &str) -> tokio::process::Command {
    use base64::Engine;
    let script = format!(
        "$ProgressPreference = 'SilentlyContinue'; [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); {script}"
    );
    let encoded: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut command = super::command(powershell());
    command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand"]);
    command.arg(base64::engine::general_purpose::STANDARD.encode(encoded));
    command
}

/// Whether Windows hides the file: hidden or of the system.
pub fn is_hidden(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
    metadata.file_attributes() & HIDDEN_OR_SYSTEM != 0
}

/// The roots of the machine's drives: `C:\`, `D:\`….
pub fn drives() -> Vec<String> {
    let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26u8).filter(|bit| mask & (1 << bit) != 0).map(|bit| format!("{}:\\", (b'A' + bit) as char)).collect()
}
