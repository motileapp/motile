//! The pseudo-console on Windows: PowerShell behind ConPTY, in a job of its own.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::pin::Pin;
use std::sync::Mutex;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{CHUNK, GRACE, Size};

/// A handle this side owns, closed when dropped.
struct Owned(HANDLE);

unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}

impl Owned {
    /// Through a method, so a closure takes the whole handle with it rather than its pointer.
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

pub(super) struct Spawned {
    pub pty: Pty,
    pub reader: Reader,
    pub writer: Writer,
    pub exit: Pin<Box<dyn Future<Output = Option<i32>> + Send>>,
}

pub(super) struct Pty {
    /// Taken when it is closed, which happens once.
    console: Mutex<Option<HPCON>>,
    job: Owned,
    shell: u32,
}

pub(super) struct Reader(mpsc::Receiver<Vec<u8>>);

pub(super) struct Writer(Owned);

/// Starts PowerShell in the folder behind a new pseudo-console.
pub(super) fn spawn(folder: &Path, variables: HashMap<String, String>, size: Size) -> io::Result<Spawned> {
    let (input_read, input_write) = pipe()?;
    let (output_read, output_write) = pipe()?;
    let mut console: HPCON = 0;
    let created = unsafe { CreatePseudoConsole(coord(size), input_read.0, output_write.0, 0, &mut console) };
    if created < 0 {
        return Err(io::Error::from_raw_os_error(created));
    }
    let job = match job() {
        Ok(job) => job,
        Err(error) => {
            unsafe { ClosePseudoConsole(console) };
            return Err(error);
        }
    };
    let process = match start_shell(folder, &variables, console, &job) {
        Ok(process) => process,
        Err(error) => {
            unsafe { ClosePseudoConsole(console) };
            return Err(error);
        }
    };
    // The pseudo-console has its own copies; ours would keep the pipes open after it closes.
    drop(input_read);
    drop(output_write);

    let shell = process.id;
    let process = process.handle;
    // Not on the runtime's threads, which would keep it from ending while the shell runs.
    let (exited, exit) = oneshot::channel();
    std::thread::spawn(move || {
        let mut code = 0u32;
        let ended = unsafe { WaitForSingleObject(process.raw(), INFINITE) } == WAIT_OBJECT_0
            && unsafe { GetExitCodeProcess(process.raw(), &mut code) } != 0;
        let _ = exited.send(ended.then_some(code as i32));
    });
    let exit = Box::pin(async move { exit.await.ok().flatten() });
    let pty = Pty { console: Mutex::new(Some(console)), job, shell };
    Ok(Spawned { pty, reader: Reader(read_all(output_read)), writer: Writer(input_write), exit })
}

fn pipe() -> io::Result<(Owned, Owned)> {
    let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
    if unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((Owned(read), Owned(write)))
}

fn coord(size: Size) -> COORD {
    COORD { X: size.cols as i16, Y: size.rows as i16 }
}

/// A job whose processes all end when it is closed.
fn job() -> io::Result<Owned> {
    let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let job = Owned(handle);
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let set = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if set == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

struct Process {
    handle: Owned,
    id: u32,
}

/// PowerShell on the pseudo-console, in the job from its first instruction.
fn start_shell(folder: &Path, variables: &HashMap<String, String>, console: HPCON, job: &Owned) -> io::Result<Process> {
    let mut size = 0usize;
    unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 2, 0, &mut size) };
    let mut list = vec![0u8; size];
    let attributes: LPPROC_THREAD_ATTRIBUTE_LIST = list.as_mut_ptr().cast();
    if unsafe { InitializeProcThreadAttributeList(attributes, 2, 0, &mut size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let jobs = [job.0];
    let started = (|| {
        let console_set = unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console as *const std::ffi::c_void,
                size_of::<HPCON>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        let job_set = unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                jobs.as_ptr().cast(),
                size_of::<HANDLE>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if console_set == 0 || job_set == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // Without these the shell could reach the server's own redirected output.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        startup.lpAttributeList = attributes;

        let shell = crate::platform::powershell();
        let mut command_line = wide(&format!("\"{}\" -NoLogo", shell.display()));
        let environment = environment_block(variables);
        let folder = wide_path(folder);
        let mut information: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let created = unsafe {
            CreateProcessW(
                std::ptr::null(),
                command_line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr().cast(),
                folder.as_ptr(),
                &startup.StartupInfo,
                &mut information,
            )
        };
        if created == 0 {
            return Err(io::Error::last_os_error());
        }
        drop(Owned(information.hThread));
        Ok(Process { handle: Owned(information.hProcess), id: information.dwProcessId })
    })();
    unsafe { DeleteProcThreadAttributeList(attributes) };
    started
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// `NAME=value` pairs, sorted as Windows expects them, each ended by a nul and all by another.
fn environment_block(variables: &HashMap<String, String>) -> Vec<u16> {
    let mut pairs: Vec<(&String, &String)> = variables.iter().filter(|(name, _)| !name.is_empty()).collect();
    pairs.sort_by_key(|(name, _)| name.to_uppercase());
    let mut block: Vec<u16> = Vec::new();
    for (name, value) in pairs {
        block.extend(format!("{name}={value}").encode_utf16());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// Reads the pseudo-console's output on a thread of its own until it closes. Once nobody listens
/// it still drains it, as closing the pseudo-console waits for that on older Windows.
fn read_all(output: Owned) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel(16);
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; CHUNK];
        loop {
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(output.raw(), buffer.as_mut_ptr(), buffer.len() as u32, &mut read, std::ptr::null_mut())
            };
            if ok == 0 || read == 0 {
                return;
            }
            let _ = sender.blocking_send(buffer[..read as usize].to_vec());
        }
    });
    receiver
}

impl Reader {
    /// The next bytes the shell wrote, `None` once the pseudo-console closed.
    pub async fn next(&mut self, buffer: &mut [u8]) -> Option<usize> {
        let chunk = self.0.recv().await?;
        let length = chunk.len().min(buffer.len());
        buffer[..length].copy_from_slice(&chunk[..length]);
        Some(length)
    }
}

/// Writes what the clients send to the shell, in order, on a thread of its own.
pub(super) fn start_writing(writer: Writer, mut inputs: mpsc::UnboundedReceiver<Vec<u8>>) -> Option<JoinHandle<()>> {
    std::thread::spawn(move || {
        while let Some(bytes) = inputs.blocking_recv() {
            let mut written = 0;
            while written < bytes.len() {
                let mut count = 0u32;
                let rest = &bytes[written..];
                let ok = unsafe {
                    WriteFile(writer.0.raw(), rest.as_ptr(), rest.len() as u32, &mut count, std::ptr::null_mut())
                };
                if ok == 0 {
                    return;
                }
                written += count as usize;
            }
        }
    });
    None
}

impl Pty {
    pub fn resize(&self, size: Size) {
        let console = self.console.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(console) = *console {
            unsafe { ResizePseudoConsole(console, coord(size)) };
        }
    }

    /// Closes the pseudo-console, so its output ends, on a thread of its own: older Windows only
    /// returns once the output was read.
    fn close_console(&self) {
        let taken = self.console.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(console) = taken {
            std::thread::spawn(move || unsafe { ClosePseudoConsole(console) });
        }
    }

    pub fn shell_ended(&self) {
        self.close_console();
    }

    /// The newest program in the terminal's job other than the shell.
    pub fn busy(&self) -> Option<String> {
        let running = processes_in(&self.job);
        let program = running.into_iter().rev().find(|id| *id != self.shell)?;
        Some(process_name(program).unwrap_or_else(|| "A program".to_string()))
    }

    /// Closes the pseudo-console, which asks the shell to end, and ends the job if it doesn't.
    pub fn close(&self, mut ended: watch::Receiver<Option<Option<i32>>>) {
        self.close_console();
        let job = Owned(duplicate(self.job.0));
        tokio::spawn(async move {
            if tokio::time::timeout(GRACE, ended.wait_for(Option::is_some)).await.is_err() {
                unsafe { TerminateJobObject(job.raw(), 1) };
            }
        });
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.close_console();
    }
}

/// Another handle to the same object, so a task can outlive the session that owns the first.
fn duplicate(handle: HANDLE) -> HANDLE {
    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut copy = std::ptr::null_mut();
    unsafe {
        DuplicateHandle(GetCurrentProcess(), handle, GetCurrentProcess(), &mut copy, 0, 0, DUPLICATE_SAME_ACCESS)
    };
    copy
}

/// The processes in the job, oldest first.
fn processes_in(job: &Owned) -> Vec<u32> {
    const MOST: usize = 256;
    #[repr(C)]
    struct List {
        assigned: u32,
        listed: u32,
        ids: [usize; MOST],
    }
    let mut list = List { assigned: 0, listed: 0, ids: [0; MOST] };
    let queried = unsafe {
        QueryInformationJobObject(
            job.0,
            JobObjectBasicProcessIdList,
            (&raw mut list).cast(),
            size_of::<List>() as u32,
            std::ptr::null_mut(),
        )
    };
    if queried == 0 {
        return Vec::new();
    }
    list.ids[..(list.listed as usize).min(MOST)].iter().map(|id| *id as u32).collect()
}

/// The program's name without `.exe`.
fn process_name(process_id: u32) -> Option<String> {
    let snapshot = Owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) });
    if snapshot.0 == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) } != 0;
    while more {
        if entry.th32ProcessID == process_id {
            let length = entry.szExeFile.iter().position(|unit| *unit == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            let name = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(&name).to_string();
            return Some(name).filter(|name| !name.is_empty());
        }
        more = unsafe { Process32NextW(snapshot.0, &mut entry) } != 0;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_block_is_sorted_and_ends_twice() {
        let variables = HashMap::from([("b".to_string(), "2".to_string()), ("A".to_string(), "1".to_string())]);
        let block = String::from_utf16(&environment_block(&variables)).unwrap();
        assert_eq!(block, "A=1\0b=2\0\0");
    }
}
