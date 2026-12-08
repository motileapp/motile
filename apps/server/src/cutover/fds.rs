//! The files an update in place keeps open across `exec`, and the system calls it takes.

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn set_cloexec(fd: RawFd, on: bool) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags == -1 {
        return Err(io::Error::last_os_error());
    }
    let flags = if on { flags | libc::FD_CLOEXEC } else { flags & !libc::FD_CLOEXEC };
    if unsafe { libc::fcntl(fd, libc::F_SETFD, flags) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Whether `fd` is open in this process.
pub fn is_open(fd: RawFd) -> bool {
    unsafe { libc::fcntl(fd, libc::F_GETFD) != -1 }
}

/// A file only this process can reach, which the handoff is written to: a `memfd` on Linux, a
/// temporary file removed as soon as it is made elsewhere.
pub fn anonymous_file(folder: &Path) -> io::Result<File> {
    #[cfg(target_os = "linux")]
    {
        let _ = folder;
        let name = CString::new("motile-handoff").map_err(io::Error::other)?;
        let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
        if fd == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }
    #[cfg(not(target_os = "linux"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let path = folder.join(format!(".handoff-{}", hex::encode(rand::random::<[u8; 8]>())));
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
        std::fs::remove_file(&path)?;
        Ok(file)
    }
}

/// Writes `bytes` to a new anonymous file, ready to be read from its start.
pub fn write_handoff(folder: &Path, bytes: &[u8]) -> io::Result<File> {
    let mut file = anonymous_file(folder)?;
    file.write_all(bytes)?;
    file.flush()?;
    file.rewind()?;
    Ok(file)
}

/// Reads the handoff the previous program left at `fd`, and rewinds it for a rollback.
pub fn read_handoff(fd: RawFd) -> io::Result<(File, Vec<u8>)> {
    let mut file = unsafe { File::from_raw_fd(fd) };
    set_cloexec(fd, true)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    file.rewind()?;
    Ok((file, bytes))
}

/// Takes the data folder for this process alone, or the lock the previous program handed over.
pub fn lock_data_dir(folder: &Path, handed: Option<RawFd>) -> anyhow::Result<OwnedFd> {
    if let Some(fd) = handed.filter(|fd| is_open(*fd)) {
        set_cloexec(fd, true)?;
        return Ok(unsafe { OwnedFd::from_raw_fd(fd) });
    }
    let path = folder.join("motile.lock");
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == -1 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::WouldBlock {
            anyhow::bail!("Another Motile server already runs with {}. Stop it first.", folder.display());
        }
        return Err(error.into());
    }
    Ok(file.into())
}

/// Lets the process keep many files open, as it may hold every agent's pipes and every connection
/// the previous program handed over.
pub fn raise_open_files() {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return;
    }
    // Not more: the agents and their tools get the same limit, and some go through every file it allows.
    limit.rlim_cur = limit.rlim_max.min(10_240).max(limit.rlim_cur);
    unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) };
}

/// How many more files the process may open.
pub fn open_files_left() -> u64 {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return 0;
    }
    let open = std::fs::read_dir(if cfg!(target_os = "linux") { "/proc/self/fd" } else { "/dev/fd" })
        .map(|entries| entries.count() as u64)
        .unwrap_or(0);
    limit.rlim_cur.saturating_sub(open)
}

/// The processes whose parent is this one.
pub fn children() -> Vec<i32> {
    let me = unsafe { libc::getpid() };
    #[cfg(target_os = "macos")]
    {
        let mut pids = vec![0 as libc::pid_t; 4096];
        let size = (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
        let count = unsafe { libc::proc_listchildpids(me, pids.as_mut_ptr().cast(), size) };
        pids.truncate(count.max(0) as usize);
        pids.retain(|pid| *pid > 0);
        pids
    }
    #[cfg(not(target_os = "macos"))]
    {
        let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
            .filter(|pid| parent_of(*pid) == Some(me))
            .collect()
    }
}

#[cfg(not(target_os = "macos"))]
fn parent_of(pid: i32) -> Option<i32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_name = stat.get(stat.rfind(')')? + 2..)?;
    after_name.split_whitespace().nth(1)?.parse().ok()
}

/// Replaces this process's program with `program`, keeping its pid, its children and the files
/// `keep` lists, and no others. Returns only when that failed.
pub fn exec(
    program: &Path,
    arguments: &[std::ffi::OsString],
    variables: &[(String, String)],
    keep: &[RawFd],
) -> io::Error {
    let c = |text: &OsStr| CString::new(text.as_bytes()).map_err(io::Error::other);
    let Ok(path) = c(program.as_os_str()) else { return io::Error::other("The program's path isn't valid.") };
    let mut argv = vec![path.clone()];
    for argument in arguments {
        match c(argument) {
            Ok(argument) => argv.push(argument),
            Err(error) => return error,
        }
    }
    let mut environment: Vec<CString> = Vec::new();
    for (name, value) in std::env::vars_os() {
        if variables.iter().any(|(set, _)| OsStr::new(set) == name) {
            continue;
        }
        let mut pair = name.as_bytes().to_vec();
        pair.push(b'=');
        pair.extend_from_slice(value.as_bytes());
        if let Ok(pair) = CString::new(pair) {
            environment.push(pair);
        }
    }
    for (name, value) in variables {
        if let Ok(pair) = CString::new(format!("{name}={value}")) {
            environment.push(pair);
        }
    }
    let mut argv_pointers: Vec<*const libc::c_char> = argv.iter().map(|argument| argument.as_ptr()).collect();
    argv_pointers.push(std::ptr::null());
    let mut environment_pointers: Vec<*const libc::c_char> = environment.iter().map(|pair| pair.as_ptr()).collect();
    environment_pointers.push(std::ptr::null());
    // No process starts from here on, so the files to keep can lose their close-on-exec flag
    // without another program getting them.
    for fd in keep {
        if let Err(error) = set_cloexec(*fd, false) {
            restore(keep);
            return error;
        }
    }
    let error = exec_keeping(&path, &argv_pointers, &environment_pointers, keep);
    restore(keep);
    error
}

fn restore(keep: &[RawFd]) {
    for fd in keep {
        let _ = set_cloexec(*fd, true);
    }
}

#[cfg(target_os = "macos")]
fn exec_keeping(
    path: &CString,
    argv: &[*const libc::c_char],
    environment: &[*const libc::c_char],
    keep: &[RawFd],
) -> io::Error {
    unsafe extern "C" {
        fn posix_spawn_file_actions_addinherit_np(
            actions: *mut libc::posix_spawn_file_actions_t,
            fd: libc::c_int,
        ) -> libc::c_int;
    }
    unsafe {
        let mut attributes: libc::posix_spawnattr_t = std::ptr::null_mut();
        let mut actions: libc::posix_spawn_file_actions_t = std::ptr::null_mut();
        if libc::posix_spawnattr_init(&mut attributes) != 0 || libc::posix_spawn_file_actions_init(&mut actions) != 0 {
            return io::Error::last_os_error();
        }
        let flags = libc::POSIX_SPAWN_SETEXEC | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
        libc::posix_spawnattr_setflags(&mut attributes, flags as libc::c_short);
        for fd in [0, 1, 2].iter().filter(|fd| is_open(**fd)).chain(keep) {
            let added = posix_spawn_file_actions_addinherit_np(&mut actions, *fd);
            if added != 0 {
                return io::Error::from_raw_os_error(added);
            }
        }
        let mut pid: libc::pid_t = 0;
        let failed = libc::posix_spawn(
            &mut pid,
            path.as_ptr(),
            &actions,
            &attributes,
            argv.as_ptr() as *const *mut libc::c_char,
            environment.as_ptr() as *const *mut libc::c_char,
        );
        libc::posix_spawn_file_actions_destroy(&mut actions);
        libc::posix_spawnattr_destroy(&mut attributes);
        io::Error::from_raw_os_error(failed)
    }
}

/// Every file but those listed closes as the program starts.
#[cfg(not(target_os = "macos"))]
fn exec_keeping(
    path: &CString,
    argv: &[*const libc::c_char],
    environment: &[*const libc::c_char],
    keep: &[RawFd],
) -> io::Error {
    let open: Vec<RawFd> = match std::fs::read_dir("/proc/self/fd") {
        Ok(entries) => entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect(),
        Err(error) => return error,
    };
    for fd in open.into_iter().filter(|fd| *fd > 2 && !keep.contains(fd)) {
        let _ = set_cloexec(fd, true);
    }
    unsafe { libc::execve(path.as_ptr(), argv.as_ptr(), environment.as_ptr()) };
    io::Error::last_os_error()
}

/// Gives up ownership of `fd` without closing it: it goes to the new program.
pub fn leave_open(fd: OwnedFd) -> RawFd {
    fd.into_raw_fd()
}

/// The processes of this user that were started with `variable` set to one of `values`, by pid.
pub fn started_with(variable: &str, values: &std::collections::HashSet<String>) -> Vec<(i32, String)> {
    let me = unsafe { libc::getpid() };
    let prefix = format!("{variable}=");
    let marker_of = |pid: i32| {
        let environment = environment_of(pid)?;
        environment.split(|byte| *byte == 0).find_map(|entry| {
            let value = std::str::from_utf8(entry.strip_prefix(prefix.as_bytes())?).ok()?;
            values.contains(value).then(|| value.to_string())
        })
    };
    processes().into_iter().filter(|pid| *pid != me).filter_map(|pid| Some((pid, marker_of(pid)?))).collect()
}

#[cfg(target_os = "linux")]
fn processes() -> Vec<i32> {
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok()).collect()
}

#[cfg(not(target_os = "linux"))]
fn processes() -> Vec<i32> {
    let mut pids = vec![0 as libc::pid_t; 65_536];
    let size = (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    pids.truncate(count.max(0) as usize);
    pids.retain(|pid| *pid > 0);
    pids
}

#[cfg(target_os = "linux")]
fn environment_of(pid: i32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/environ")).ok()
}

/// The arguments and environment of the process, as the system keeps them: what follows its
/// arguments is its environment.
#[cfg(not(target_os = "linux"))]
fn environment_of(pid: i32) -> Option<Vec<u8>> {
    let mut size: libc::size_t = 0;
    let mut name = [libc::CTL_KERN, libc::KERN_ARGMAX];
    let mut most: libc::c_int = 0;
    let mut most_size = std::mem::size_of::<libc::c_int>();
    let asked = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            2,
            (&mut most as *mut libc::c_int).cast(),
            &mut most_size,
            std::ptr::null_mut(),
            0,
        )
    };
    if asked != 0 || most <= 0 {
        return None;
    }
    let mut buffer = vec![0u8; most as usize];
    size += buffer.len();
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let read =
        unsafe { libc::sysctl(name.as_mut_ptr(), 3, buffer.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) };
    if read != 0 {
        return None;
    }
    buffer.truncate(size);
    Some(buffer)
}
