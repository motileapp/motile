//! Replaces the server's own program with the one in the latest release, or in one release asked
//! for, and starts it again. On Windows both programs, `motile.exe` and `motilew.exe`, are swapped
//! in their folder, the swap recorded in `update.json` so an interrupted one is undone, and a helper
//! starts the new server through the scheduled task once the old one has exited.

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use tokio::io::AsyncWriteExt;

pub const DOWNLOAD_URL: &str = "https://github.com/motileapp/motile/releases/latest/download";
const RELEASES_URL: &str = "https://github.com/motileapp/motile/releases/download";

/// Where the files of the release of `version` are, or of the latest; `MOTILE_DOWNLOAD_URL` stands
/// in for every release.
pub fn download_url(version: Option<&str>) -> String {
    if let Ok(url) = std::env::var("MOTILE_DOWNLOAD_URL") {
        return url;
    }
    match version {
        Some(version) => format!("{RELEASES_URL}/v{version}"),
        None => DOWNLOAD_URL.to_string(),
    }
}

/// The latest release's version, as GitHub's page for it says in the address it sends a visitor to,
/// "…/releases/tag/v0.1.1125".
pub async fn latest_version() -> anyhow::Result<String> {
    motile_protocol::tls::install();
    let url = std::env::var("MOTILE_LATEST_URL").unwrap_or_else(|_| LATEST_URL.to_string());
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build()?;
    let response = client.head(&url).send().await.context("The releases couldn't be reached.")?;
    let location = response.headers().get(reqwest::header::LOCATION).and_then(|value| value.to_str().ok());
    location.and_then(version_of).context("The latest release didn't say its version.")
}

const LATEST_URL: &str = "https://github.com/motileapp/motile/releases/latest";

/// "0.1.1125" of a release's address.
fn version_of(address: &str) -> Option<String> {
    let version = address.rsplit('/').next()?.strip_prefix('v')?;
    version.split('.').all(|part| part.parse::<u64>().is_ok()).then(|| version.to_string())
}

/// Whether `version` comes before `than`, part by part: "0.1.99" before "0.1.100".
pub fn is_older(version: &str, than: &str) -> bool {
    let parts = |text: &str| text.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(version) < parts(than)
}
const REPORT_EVERY: Duration = Duration::from_millis(100);

/// The release's file for this kind of machine.
fn archive() -> anyhow::Result<&'static str> {
    archive_for(std::env::consts::OS, std::env::consts::ARCH)
}

fn archive_for(os: &str, arch: &str) -> anyhow::Result<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Ok("motile-x86_64-unknown-linux-musl.tar.gz"),
        ("linux", "aarch64") => Ok("motile-aarch64-unknown-linux-musl.tar.gz"),
        ("macos", "aarch64") => Ok("motile-aarch64-apple-darwin.tar.gz"),
        ("windows", "x86_64") => Ok("motile-x86_64-pc-windows-msvc.zip"),
        ("windows", "aarch64") => Ok("motile-aarch64-pc-windows-msvc.zip"),
        _ => bail!("There is no release for {arch} machines running {os}."),
    }
}

/// Downloads the latest release from `download_url` and puts its program where `program` is.
/// `progress` hears how many bytes have arrived, and how many there are if the server said.
#[cfg(unix)]
pub async fn install_latest(
    download_url: &str,
    program: &Path,
    mut progress: impl FnMut(u64, Option<u64>),
) -> anyhow::Result<()> {
    let folder = std::env::temp_dir().join(format!("motile-update-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::create_dir_all(&folder).await?;
    let installed = async {
        let archive_path = folder.join("motile.tar.gz");
        download(&format!("{download_url}/{}", archive()?), &archive_path, &mut progress).await?;
        let unpacked = tokio::process::Command::new("tar")
            .arg("-xzf")
            .arg(&archive_path)
            .arg("-C")
            .arg(&folder)
            .status()
            .await
            .context("tar isn't available on this machine.")?;
        if !unpacked.success() {
            bail!("The download couldn't be unpacked.");
        }
        let new_program = folder.join("motile");
        std::fs::set_permissions(&new_program, std::fs::Permissions::from_mode(0o755))
            .context("The release has no motile program in it.")?;
        replace(program, &new_program).await
    };
    let result = installed.await;
    let _ = tokio::fs::remove_dir_all(&folder).await;
    result
}

async fn download(url: &str, to: &Path, progress: &mut impl FnMut(u64, Option<u64>)) -> anyhow::Result<()> {
    motile_protocol::tls::install();
    let mut response = reqwest::get(url)
        .await
        .context("Your server couldn't reach the release. Check its connection and try again.")?;
    if !response.status().is_success() {
        bail!("The release couldn't be downloaded: {}.", response.status());
    }
    let total = response.content_length();
    let mut file = tokio::fs::File::create(to).await?;
    let (mut received, mut reported) = (0u64, Instant::now());
    progress(0, total);
    while let Some(chunk) = response.chunk().await.context("The download was cut off. Try again.")? {
        file.write_all(&chunk).await?;
        received += chunk.len() as u64;
        if reported.elapsed() >= REPORT_EVERY {
            progress(received, total);
            reported = Instant::now();
        }
    }
    file.flush().await?;
    progress(received, total);
    Ok(())
}

/// A running program can't be written to, but it can be replaced: the new one is put next to
/// it and renamed over it. Where this user may not do that, `sudo` is asked to, without a
/// password.
#[cfg(unix)]
async fn replace(program: &Path, new_program: &Path) -> anyhow::Result<()> {
    let staged = staging_path(program);
    let direct = std::fs::copy(new_program, &staged).and_then(|_| std::fs::rename(&staged, program));
    let Err(error) = direct else { return Ok(()) };
    let _ = std::fs::remove_file(&staged);
    if error.kind() != std::io::ErrorKind::PermissionDenied {
        return Err(error).with_context(|| format!("{} couldn't be replaced.", program.display()));
    }
    let moved = tokio::process::Command::new("sudo")
        .args(["-n", "mv", "-f"])
        .arg(new_program)
        .arg(program)
        .stderr(std::process::Stdio::null())
        .status()
        .await;
    if !moved.is_ok_and(|status| status.success()) {
        bail!(
            "{} {}. Run the install command on its machine again.",
            motile_protocol::CANT_REPLACE_PROGRAM,
            program.display()
        );
    }
    Ok(())
}

#[cfg(unix)]
fn staging_path(program: &Path) -> PathBuf {
    program.with_file_name(".motile.new")
}

static RESTART: tokio::sync::Notify = tokio::sync::Notify::const_new();
static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// Asks whoever is serving to hang up and start `program` in this process's place.
pub fn request_restart(program: PathBuf) {
    let _ = PROGRAM.set(program);
    RESTART.notify_one();
}

/// Waits until a restart is asked for, and returns the program to start.
pub async fn restart_requested() -> PathBuf {
    RESTART.notified().await;
    PROGRAM.get().cloned().unwrap_or_default()
}

/// Whether an update restarts the server by itself. On Windows only the scheduled task's server
/// does: there is no `exec` to keep a terminal's process, so one run by hand is started again by
/// hand.
static RELAUNCHES: AtomicBool = AtomicBool::new(false);

pub fn set_relaunches(relaunches: bool) {
    RELAUNCHES.store(relaunches, Ordering::Relaxed);
}

pub fn restarts_by_itself() -> bool {
    cfg!(unix) || RELAUNCHES.load(Ordering::Relaxed)
}

/// Starts `program` in this process's place, with the arguments this process was given.
#[cfg(unix)]
pub fn restart(program: &Path, _data: &Path) -> ! {
    let error = std::process::Command::new(program).args(std::env::args_os().skip(1)).exec();
    tracing::error!("couldn't start the updated server: {error}");
    std::process::exit(1)
}

/// Has a helper start the new server through the scheduled task once this one has exited, and
/// exits.
#[cfg(windows)]
pub fn restart(program: &Path, data: &Path) -> ! {
    if !RELAUNCHES.load(Ordering::Relaxed) {
        tracing::info!("updated; run `motile run` again");
        eprintln!("Updated; run `motile run` again.");
        std::process::exit(0);
    }
    let folder = program.parent().unwrap_or(Path::new("."));
    let version = Swap::read(folder).map(|swap| swap.version).unwrap_or_default();
    if let Err(error) = windows::start_helper(folder, data, &version) {
        tracing::error!("couldn't start the updated server: {error:#}");
    }
    std::process::exit(0)
}

#[cfg(unix)]
pub async fn relaunch(_data: &Path, _after: u32, _version: &str) -> anyhow::Result<()> {
    bail!("Only Windows relaunches its server.")
}

#[cfg(windows)]
pub async fn relaunch(data: &Path, after: u32, version: &str) -> anyhow::Result<()> {
    windows::relaunch(data, after, version).await
}

/// Undoes a swap that stopped halfway, as a crash or a logoff between its renames leaves it.
pub fn recover_interrupted() -> bool {
    #[cfg(windows)]
    if let Some(folder) = std::env::current_exe().ok().and_then(|program| program.parent().map(Path::to_path_buf)) {
        return recover(&folder);
    }
    false
}

/// What a server does once it takes clients: says it is ready, for the update that started it, and
/// clears what the last update left once it is done with.
pub fn cleared_after_start(data: &Path) {
    #[cfg(windows)]
    {
        crate::lifetime::mark_ready(data);
        let Some(folder) = std::env::current_exe().ok().and_then(|program| program.parent().map(Path::to_path_buf))
        else {
            return;
        };
        match Swap::read(&folder) {
            Some(swap) if swap.version == env!("CARGO_PKG_VERSION") => {
                let _ = std::fs::remove_file(folder.join(SWAP_FILE));
            }
            Some(_) => return,
            None => {}
        }
        tokio::task::spawn_blocking(move || remove_leftovers(&folder));
    }
    let _ = data;
}

/// The programs a release of the server has, swapped together.
#[cfg_attr(unix, allow(dead_code))]
const PROGRAMS: [&str; 2] = ["motile.exe", "motilew.exe"];
#[cfg_attr(unix, allow(dead_code))]
const SWAP_FILE: &str = "update.json";

/// A swap of the programs in a folder, written down before its first rename.
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
#[cfg_attr(unix, allow(dead_code))]
struct Swap {
    /// `swapping` until every new program is in place, then `swapped`.
    state: String,
    /// What the old programs are renamed with: `motile.exe.old-1234`.
    suffix: String,
    version: String,
}

#[cfg_attr(unix, allow(dead_code))]
impl Swap {
    fn read(folder: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(folder.join(SWAP_FILE)).ok()?).ok()
    }

    fn write(&self, folder: &Path) -> std::io::Result<()> {
        let staged = folder.join(format!("{SWAP_FILE}.new"));
        std::fs::write(&staged, serde_json::to_vec(self)?)?;
        std::fs::rename(staged, folder.join(SWAP_FILE))
    }
}

/// Puts the programs in `from` in place of those in `folder`, keeping the old ones beside them until
/// the new server is ready. Undone when any step fails.
#[cfg_attr(unix, allow(dead_code))]
fn swap(folder: &Path, from: &Path, programs: &[&str], version: &str) -> anyhow::Result<()> {
    let suffix = format!("old-{}", std::process::id());
    let mut record = Swap { state: "swapping".to_string(), suffix: suffix.clone(), version: version.to_string() };
    record.write(folder).context("The update couldn't be recorded.")?;
    for name in programs {
        let target = folder.join(name);
        let moved = (|| {
            if target.exists() {
                std::fs::rename(&target, aside(&target, &suffix))?;
            }
            std::fs::rename(from.join(name), &target)
        })();
        if let Err(error) = moved {
            put_back(folder, programs, &suffix);
            let _ = std::fs::remove_file(folder.join(SWAP_FILE));
            return Err(error).with_context(|| format!("{} couldn't be replaced.", target.display()));
        }
    }
    record.state = "swapped".to_string();
    record.write(folder).context("The update couldn't be recorded.")
}

#[cfg_attr(unix, allow(dead_code))]
fn aside(program: &Path, suffix: &str) -> PathBuf {
    let mut name = program.as_os_str().to_owned();
    name.push(format!(".{suffix}"));
    PathBuf::from(name)
}

/// Puts the old programs back where the new ones are, keeping a new one that can't be moved off.
#[cfg_attr(unix, allow(dead_code))]
fn put_back(folder: &Path, programs: &[&str], suffix: &str) {
    for name in programs {
        let target = folder.join(name);
        let old = aside(&target, suffix);
        if !old.exists() {
            continue;
        }
        if target.exists() {
            let failed = aside(&target, &format!("failed-{}", std::process::id()));
            if std::fs::rename(&target, &failed).is_err() {
                continue;
            }
        }
        if let Err(error) = std::fs::rename(&old, &target) {
            tracing::error!("couldn't put back {}: {error}", target.display());
        }
    }
}

/// Undoes a swap in `folder` that stopped halfway. Nothing while another process swaps.
#[cfg_attr(unix, allow(dead_code))]
fn recover(folder: &Path) -> bool {
    let Some(record) = Swap::read(folder).filter(|record| record.state == "swapping") else { return false };
    let Ok(lock) = std::fs::File::options().create(true).truncate(false).write(true).open(folder.join("update.lock"))
    else {
        return false;
    };
    if lock.try_lock().is_err() {
        return false;
    }
    put_back(folder, &PROGRAMS, &record.suffix);
    let _ = std::fs::remove_file(folder.join(SWAP_FILE));
    true
}

/// Deletes the old programs and unpacked releases updates left, again while something holds them.
#[cfg_attr(unix, allow(dead_code))]
fn remove_leftovers(folder: &Path) {
    for _ in 0..5 {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        let mut left = false;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let leftover =
                name.contains(".exe.old-") || name.contains(".exe.failed-") || name.starts_with(".motile-update-");
            if !leftover {
                continue;
            }
            let removed = match entry.path().is_dir() {
                true => std::fs::remove_dir_all(entry.path()),
                false => std::fs::remove_file(entry.path()),
            };
            left |= removed.is_err();
        }
        if !left {
            return;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(windows)]
pub use windows::install_latest;

#[cfg(windows)]
mod windows {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use anyhow::{Context, bail};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS, OpenProcess,
        PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    use super::{PROGRAMS, SWAP_FILE, Swap, archive, download, put_back, swap};
    use crate::lifetime;

    /// How long the old server may take to exit before the helper goes on.
    const EXIT_WITHIN: Duration = Duration::from_secs(30);
    /// How long the task is run again and again, which does nothing once a server runs.
    const START_FOR: Duration = Duration::from_secs(10);
    /// How long the new server has to say it is ready before the old one is put back.
    const READY_WITHIN: Duration = Duration::from_secs(60);
    const START_EVERY: Duration = Duration::from_millis(250);
    /// How long an update waits for another one in the same folder.
    const LOCK_WITHIN: Duration = Duration::from_secs(120);

    pub async fn install_latest(
        download_url: &str,
        program: &Path,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> anyhow::Result<()> {
        let folder = program.parent().context("The server's program has no folder.")?.to_path_buf();
        let _lock = lock(&folder).await?;
        let unpacked = folder.join(format!(".motile-update-{}", uuid::Uuid::new_v4().simple()));
        tokio::fs::create_dir_all(&unpacked).await?;
        let installed = async {
            let archive_path = unpacked.join("motile.zip");
            download(&format!("{download_url}/{}", archive()?), &archive_path, &mut progress).await?;
            let unzipped = crate::platform::command(tar())
                .arg("-xf")
                .arg(&archive_path)
                .arg("-C")
                .arg(&unpacked)
                .status()
                .await
                .context("tar isn't available on this machine.")?;
            if !unzipped.success() || PROGRAMS.iter().any(|name| !unpacked.join(name).is_file()) {
                bail!("The download couldn't be unpacked.");
            }
            let version = version_of_program(&unpacked.join("motile.exe")).await?;
            let (folder, unpacked) = (folder.clone(), unpacked.clone());
            tokio::task::spawn_blocking(move || swap(&folder, &unpacked, &PROGRAMS, &version)).await?
        };
        let result = installed.await;
        let _ = tokio::fs::remove_dir_all(&unpacked).await;
        result
    }

    /// Windows' own tar, which reads `C:\…` as a path rather than a host as Git's does.
    fn tar() -> std::path::PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        Path::new(&root).join("System32").join("tar.exe")
    }

    async fn version_of_program(program: &Path) -> anyhow::Result<String> {
        let output = crate::platform::command(program).arg("--version").output().await?;
        let said = String::from_utf8_lossy(&output.stdout);
        said.split_whitespace().nth(1).map(str::to_string).context("The new server didn't say its version.")
    }

    /// One update at a time in a folder of programs, which several servers' folders may share.
    async fn lock(folder: &Path) -> anyhow::Result<std::fs::File> {
        let file =
            std::fs::File::options().create(true).truncate(false).write(true).open(folder.join("update.lock"))?;
        let deadline = Instant::now() + LOCK_WITHIN;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                Err(_) => bail!("Another update of this server is under way."),
            }
        }
    }

    /// Starts `motile.exe relaunch` on its own, outside the job the task runs this server in, so it
    /// outlives it.
    pub fn start_helper(folder: &Path, data: &Path, version: &str) -> anyhow::Result<()> {
        let helper = folder.join("motile.exe");
        let spawn = |flags| {
            std::process::Command::new(&helper)
                .args(["relaunch", "--after", &std::process::id().to_string(), "--version", version, "--data-dir"])
                .arg(data)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(flags)
                .spawn()
        };
        let detached = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        spawn(detached | CREATE_BREAKAWAY_FROM_JOB)
            .or_else(|_| spawn(detached))
            .context("The helper couldn't start.")?;
        Ok(())
    }

    pub async fn relaunch(data: &Path, after: u32, version: &str) -> anyhow::Result<()> {
        let folder = std::env::current_exe()?.parent().context("The program has no folder.")?.to_path_buf();
        tokio::task::spawn_blocking(move || wait_for_exit(after)).await?;
        let started = Instant::now();
        let ready = || lifetime::ready_version(data).as_deref() == Some(version);
        while !ready() && started.elapsed() < READY_WITHIN {
            if started.elapsed() < START_FOR || !lifetime::is_running(data) {
                crate::service::run_task();
            }
            tokio::time::sleep(START_EVERY).await;
        }
        if ready() {
            let _ = std::fs::remove_file(folder.join(SWAP_FILE));
            tokio::task::spawn_blocking(move || super::remove_leftovers(&folder)).await?;
            return Ok(());
        }
        tracing::error!(version, "the updated server didn't start; putting the one before back");
        if let Some(record) = Swap::read(&folder) {
            crate::service::stop_server(data);
            put_back(&folder, &PROGRAMS, &record.suffix);
            let _ = std::fs::remove_file(folder.join(SWAP_FILE));
        }
        crate::service::run_task();
        bail!("The updated server didn't start, so the one before is back.")
    }

    fn wait_for_exit(process_id: u32) {
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, process_id) };
        if process.is_null() {
            return;
        }
        unsafe { WaitForSingleObject(process, EXIT_WITHIN.as_millis() as u32) };
        unsafe { CloseHandle(process) };
    }
}
#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use tokio::io::AsyncReadExt;

    use super::*;

    /// Serves `body` to every request, as a release download would.
    #[cfg(unix)]
    async fn serve(body: Vec<u8>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let body = body.clone();
                tokio::spawn(async move {
                    let mut request = [0u8; 2048];
                    let _ = stream.read(&mut request).await;
                    let header =
                        format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });
        format!("http://{address}")
    }

    #[cfg(unix)]
    fn release_with(program: &str) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("motile"), program).unwrap();
        let packed =
            std::process::Command::new("tar").args(["-czf", "release.tar.gz", "motile"]).current_dir(&folder).status();
        assert!(packed.unwrap().success());
        std::fs::read(folder.path().join("release.tar.gz")).unwrap()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_latest_release_takes_the_programs_place_and_says_how_far_it_is() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("motile");
        std::fs::write(&program, "old").unwrap();
        let release = release_with("#!/bin/sh\necho new\n");
        let url = serve(release.clone()).await;
        let mut reports = Vec::new();

        install_latest(&url, &program, |received, total| reports.push((received, total))).await.unwrap();

        assert_eq!(std::fs::read_to_string(&program).unwrap(), "#!/bin/sh\necho new\n");
        assert_eq!(std::fs::metadata(&program).unwrap().permissions().mode() & 0o777, 0o755);
        let size = release.len() as u64;
        assert_eq!(reports.first(), Some(&(0, Some(size))));
        assert_eq!(reports.last(), Some(&(size, Some(size))));
        assert!(!staging_path(&program).exists());
    }

    #[test]
    fn a_releases_address_says_its_version() {
        let address = "https://github.com/motileapp/motile/releases/tag/v0.1.1125";
        assert_eq!(version_of(address).as_deref(), Some("0.1.1125"));
        assert_eq!(version_of("https://github.com/motileapp/motile/releases"), None);
        assert_eq!(version_of("https://github.com/motileapp/motile/releases/tag/vnext"), None);
    }

    #[test]
    fn versions_compare_part_by_part() {
        assert!(is_older("0.1.99", "0.1.100"));
        assert!(is_older("0.1.267", "0.2.0"));
        assert!(!is_older("0.1.100", "0.1.100"));
        assert!(!is_older("1.0.0", "0.9.9"));
    }

    #[test]
    fn windows_machines_get_the_zip_of_their_kind() {
        assert_eq!(archive_for("windows", "x86_64").unwrap(), "motile-x86_64-pc-windows-msvc.zip");
        assert_eq!(archive_for("windows", "aarch64").unwrap(), "motile-aarch64-pc-windows-msvc.zip");
    }

    #[test]
    fn a_swap_keeps_the_old_programs_until_the_new_server_is_ready() {
        let folder = tempfile::tempdir().unwrap();
        let release = tempfile::tempdir().unwrap();
        for name in PROGRAMS {
            std::fs::write(folder.path().join(name), "old").unwrap();
            std::fs::write(release.path().join(name), "new").unwrap();
        }
        swap(folder.path(), release.path(), &PROGRAMS, "9.9.9").unwrap();
        let record = Swap::read(folder.path()).unwrap();
        assert_eq!((record.state.as_str(), record.version.as_str()), ("swapped", "9.9.9"));
        for name in PROGRAMS {
            let program = folder.path().join(name);
            assert_eq!(std::fs::read_to_string(&program).unwrap(), "new");
            assert_eq!(std::fs::read_to_string(aside(&program, &record.suffix)).unwrap(), "old");
        }
        put_back(folder.path(), &PROGRAMS, &record.suffix);
        for name in PROGRAMS {
            assert_eq!(std::fs::read_to_string(folder.path().join(name)).unwrap(), "old");
        }
    }

    #[test]
    fn a_swap_that_stopped_halfway_is_undone() {
        let folder = tempfile::tempdir().unwrap();
        let [first, second] = PROGRAMS.map(|name| folder.path().join(name));
        std::fs::write(aside(&first, "old-7"), "old").unwrap();
        std::fs::write(&first, "new").unwrap();
        std::fs::write(&second, "old").unwrap();
        let record = Swap { state: "swapping".to_string(), suffix: "old-7".to_string(), version: "9.9.9".to_string() };
        record.write(folder.path()).unwrap();

        assert!(recover(folder.path()));

        assert_eq!(std::fs::read_to_string(&first).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "old");
        assert!(Swap::read(folder.path()).is_none());
        assert!(!recover(folder.path()));
    }

    #[test]
    fn a_swap_that_fails_leaves_the_programs_as_they_were() {
        let folder = tempfile::tempdir().unwrap();
        let release = tempfile::tempdir().unwrap();
        for name in PROGRAMS {
            std::fs::write(folder.path().join(name), "old").unwrap();
        }
        std::fs::write(release.path().join(PROGRAMS[0]), "new").unwrap();

        assert!(swap(folder.path(), release.path(), &PROGRAMS, "9.9.9").is_err());

        for name in PROGRAMS {
            assert_eq!(std::fs::read_to_string(folder.path().join(name)).unwrap(), "old");
        }
        assert!(Swap::read(folder.path()).is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_download_that_is_not_a_release_leaves_the_program_alone() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("motile");
        std::fs::write(&program, "old").unwrap();
        let url = serve(b"not an archive".to_vec()).await;

        let failed = install_latest(&url, &program, |_, _| {}).await;

        assert!(failed.is_err());
        assert_eq!(std::fs::read_to_string(&program).unwrap(), "old");
    }
}
