use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::Stop;

const CHILD_NICE: i32 = 5;

pub(super) fn hide_window(_command: &mut std::process::Command) {}

pub(super) fn executable_extensions() -> Vec<String> {
    Vec::new()
}

pub(super) fn is_reparse_point(_metadata: &std::fs::Metadata) -> bool {
    false
}

pub fn is_executable(path: &Path) -> bool {
    path.metadata().is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

/// A child in a process group of its own, so stopping it stops what it started.
pub struct Group {
    process_id: u32,
}

impl Group {
    pub fn process_id(&self) -> u32 {
        self.process_id
    }

    /// Lets what still runs of the group go on without it, as it does here anyway.
    pub fn let_go(self) {}
}

pub fn spawn_group(command: &mut tokio::process::Command) -> io::Result<(tokio::process::Child, Group)> {
    command.process_group(0);
    let child = command.spawn()?;
    let process_id = child.id().unwrap_or_default();
    Ok((child, Group { process_id }))
}

pub fn spawn_group_std(command: &mut std::process::Command) -> io::Result<(std::process::Child, Group)> {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
    let child = command.spawn()?;
    let process_id = child.id();
    Ok((child, Group { process_id }))
}

/// Asks the group the process `process_id` leads to stop.
pub fn stop_group(process_id: u32, stop: Stop) {
    let Ok(group) = i32::try_from(process_id) else { return };
    if group <= 0 {
        return;
    }
    let number = match stop {
        Stop::Interrupt => libc::SIGINT,
        Stop::Terminate => libc::SIGTERM,
        Stop::Kill => libc::SIGKILL,
    };
    unsafe { libc::kill(-group, number) };
}

pub fn group_alive(process_id: u32) -> bool {
    let Ok(group) = i32::try_from(process_id) else { return false };
    if group <= 0 {
        return false;
    }
    let result = unsafe { libc::kill(-group, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Runs child work slightly below the server so builds and agents yield to keepalives under load.
pub fn lower_child_priority(command: &mut tokio::process::Command) {
    unsafe {
        command.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, CHILD_NICE);
            Ok(())
        });
    }
}

/// Has the child close everything but its stdin, stdout and stderr as its program starts. macOS can't
/// make a pipe that closes by itself in one step, so a child forked in between would hold another's
/// pipes open for as long as it runs, and the spawn that waits for its own to close would wait too.
#[cfg(target_os = "macos")]
pub(super) fn inherit_only_stdio(command: &mut tokio::process::Command) {
    unsafe {
        command.pre_exec(|| {
            close_on_exec();
            Ok(())
        });
    }
}

/// Runs between fork and exec, so it only makes system calls.
#[cfg(target_os = "macos")]
fn close_on_exec() {
    let mark = |descriptor| {
        if descriptor > libc::STDERR_FILENO {
            unsafe { libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
    };
    let mut open = [libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 }; 4096];
    let size = size_of_val(&open) as i32;
    let listed =
        unsafe { libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDLISTFDS, 0, open.as_mut_ptr().cast(), size) };
    // Not listed, or more than there is room for.
    if listed <= 0 || listed == size {
        return (0..unsafe { libc::getdtablesize() }).for_each(mark);
    }
    let listed = listed as usize / size_of::<libc::proc_fdinfo>();
    open[..listed].iter().for_each(|open| mark(open.proc_fd));
}

/// The machine's hostname, without the `.local` a Mac adds when no hostname is set.
pub fn hostname() -> String {
    let mut buffer = [0u8; 256];
    let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if result != 0 {
        return "server".to_string();
    }
    let length = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
    let hostname = String::from_utf8_lossy(&buffer[..length]).into_owned();
    if let Some(name) = hostname.strip_suffix(".local") {
        return name.to_string();
    }
    hostname
}

pub fn login_shell() -> String {
    passwd_field(|entry| entry.pw_shell).filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/sh".to_string())
}

pub fn is_root() -> bool {
    unsafe { libc::getuid() == 0 }
}

/// The name of the user running this, from the user database rather than the environment, which
/// isn't always set.
pub fn user_name() -> String {
    passwd_field(|entry| entry.pw_name).unwrap_or_else(|| std::env::var("USER").unwrap_or_else(|_| "root".to_string()))
}

pub fn home_dir() -> anyhow::Result<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        return Ok(PathBuf::from(home));
    }
    passwd_field(|entry| entry.pw_dir).map(PathBuf::from).ok_or_else(|| anyhow::anyhow!("HOME isn't set."))
}

/// A field of this user's entry in the user database, which on a Mac isn't `/etc/passwd`.
fn passwd_field(field: impl FnOnce(&libc::passwd) -> *const libc::c_char) -> Option<String> {
    let entry = unsafe { libc::getpwuid(libc::getuid()) };
    if entry.is_null() {
        return None;
    }
    let value = field(unsafe { &*entry });
    if value.is_null() {
        return None;
    }
    Some(unsafe { std::ffi::CStr::from_ptr(value) }.to_string_lossy().into_owned())
}

/// Makes `link` lead to the folder `target`.
pub fn link_folder(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Makes `link` lead to the file `target`. False when this machine can't.
pub fn link_file(target: &Path, link: &Path) -> io::Result<bool> {
    std::os::unix::fs::symlink(target, link).map(|()| true)
}

/// Makes `link` lead to `target`, relative to the link or not, whether or not it is there.
pub fn place_link(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Removes a link made by `link_folder`, never what it leads to.
pub fn remove_link(link: &Path) -> io::Result<()> {
    std::fs::remove_file(link)
}

/// Writes a file only this user can read.
pub fn write_private(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    file.write_all(contents.as_ref())?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

/// Lets only this user read a file that is already there.
pub fn make_private(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

/// Marks a file as a program.
pub fn make_executable(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(target_os = "macos")]
const AWAKE_NAME: &str = "Motile keeps its server awake";
#[cfg(target_os = "macos")]
const EARLIER_AWAKE_NAME: &str = "An agent is working in Motile";

/// Keeps the machine from sleeping while it lives; the system lets go of it if the server dies, but
/// not if it `exec`s.
pub struct Awake {
    #[cfg(target_os = "macos")]
    assertion: u32,
    #[cfg(not(target_os = "macos"))]
    inhibitor: std::process::Child,
}

/// Keeps the machine from sleeping by itself while the value lives. The display may still sleep,
/// and the user's power settings stay as they are.
#[cfg(target_os = "macos")]
pub fn keep_awake() -> Option<Awake> {
    use objc2_core_foundation::CFString;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(kind: *const CFString, level: u32, name: *const CFString, id: *mut u32) -> i32;
    }
    const ASSERTION_LEVEL_ON: u32 = 255;
    let kind = CFString::from_static_str("PreventUserIdleSystemSleep");
    let name = CFString::from_static_str(AWAKE_NAME);
    let mut assertion = 0;
    let created = unsafe { IOPMAssertionCreateWithName(&*kind, ASSERTION_LEVEL_ON, &*name, &mut assertion) };
    (created == 0).then_some(Awake { assertion })
}

#[cfg(target_os = "macos")]
impl Drop for Awake {
    fn drop(&mut self) {
        #[link(name = "IOKit", kind = "framework")]
        unsafe extern "C" {
            fn IOPMAssertionRelease(id: u32) -> i32;
        }
        unsafe { IOPMAssertionRelease(self.assertion) };
    }
}

/// Lets go of what a version before this one left when it updated: it `exec`ed while it kept the
/// machine awake, and the system goes by the process, which stayed the same.
#[cfg(target_os = "macos")]
pub fn release_left_awake() {
    for assertion in left_awake() {
        drop(Awake { assertion });
    }
}

/// The assertions this process has to keep the machine awake.
#[cfg(target_os = "macos")]
fn left_awake() -> Vec<u32> {
    use std::ptr::NonNull;

    use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};

    type Assertion = CFDictionary<CFString, CFType>;
    type ByProcess = CFDictionary<CFNumber, CFArray<Assertion>>;
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMCopyAssertionsByProcess(assertions: *mut *mut ByProcess) -> i32;
    }
    let mut assertions = std::ptr::null_mut();
    if unsafe { IOPMCopyAssertionsByProcess(&mut assertions) } != 0 {
        return Vec::new();
    }
    let Some(assertions) = NonNull::new(assertions) else { return Vec::new() };
    let assertions = unsafe { CFRetained::from_raw(assertions) };
    let Some(ours) = assertions.get(&CFNumber::new_i64(std::process::id().into())) else { return Vec::new() };
    ours.iter()
        .filter_map(|assertion| {
            let name = assertion.get(&CFString::from_static_str("AssertName"))?.downcast::<CFString>().ok()?;
            let id = assertion.get(&CFString::from_static_str("AssertionId"))?.downcast::<CFNumber>().ok()?;
            [AWAKE_NAME, EARLIER_AWAKE_NAME].contains(&name.to_string().as_str()).then(|| id.as_i64())??.try_into().ok()
        })
        .collect()
}

/// logind's sleep lock, held by `systemd-inhibit` for as long as it runs. Nothing where logind
/// doesn't run.
#[cfg(not(target_os = "macos"))]
pub fn keep_awake() -> Option<Awake> {
    if !Path::new("/run/systemd/system").is_dir() {
        return None;
    }
    let inhibitor = super::std_command("systemd-inhibit")
        .args(["--what=sleep", "--who=Motile", "--why=The server stays awake", "--mode=block", "sleep", "infinity"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    Some(Awake { inhibitor })
}

#[cfg(not(target_os = "macos"))]
impl Drop for Awake {
    fn drop(&mut self) {
        let _ = self.inhibitor.kill();
        let _ = self.inhibitor.wait();
    }
}

impl Group {
    /// Waits until nothing of the group runs any more, up to `within`.
    pub async fn ended(&self, within: std::time::Duration) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        while group_alive(self.process_id) {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        true
    }
}

pub(super) fn shell(script: &str) -> io::Result<tokio::process::Command> {
    let mut command = super::command("/bin/sh");
    command.args(["-c", script]);
    Ok(command)
}

/// What `BROWSER` is set to so that nothing opens a browser on the server's screen.
pub fn no_browser() -> String {
    "true".to_string()
}

pub fn is_hidden(_metadata: &std::fs::Metadata) -> bool {
    false
}

pub fn drives() -> Vec<String> {
    Vec::new()
}

/// Only Windows needs Git Bash found for it.
pub fn git_bash() -> Option<PathBuf> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    use std::process::Stdio;
    use std::time::Duration;

    /// A pipe as another spawn has just made it, before it is marked to close by itself.
    fn unmarked_pipe() -> (std::fs::File, std::fs::File) {
        let mut ends = [0; 2];
        assert_eq!(unsafe { libc::pipe(ends.as_mut_ptr()) }, 0);
        unsafe { (std::fs::File::from_raw_fd(ends[0]), std::fs::File::from_raw_fd(ends[1])) }
    }

    #[tokio::test]
    async fn a_child_that_runs_on_holds_no_pipe_another_spawn_was_making() {
        let mut agent = crate::platform::command("/bin/sleep");
        agent.arg("30");
        crate::platform::lower_child_priority(&mut agent);
        let script = crate::platform::shell_script("sleep 30").unwrap();
        for mut command in [agent, script] {
            let (mut reads, writes) = unmarked_pipe();
            let (_child, group) =
                crate::platform::spawn_group(command.stdin(Stdio::null()).kill_on_drop(true)).unwrap();
            drop(writes);
            let closed = tokio::task::spawn_blocking(move || reads.read(&mut [0; 1]).unwrap());
            let closed = tokio::time::timeout(Duration::from_secs(10), closed).await;
            crate::platform::stop_group(group.process_id(), crate::platform::Stop::Kill);
            assert_eq!(closed.expect("the child holds the pipe open").unwrap(), 0);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn what_an_exec_left_of_keeping_awake_is_let_go() {
        std::mem::forget(super::keep_awake().unwrap());
        std::mem::forget(super::keep_awake().unwrap());
        assert_eq!(super::left_awake().len(), 2);
        super::release_left_awake();
        assert!(super::left_awake().is_empty());
    }
}
