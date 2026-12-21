//! What the machine is doing: its CPU, memory, network and disk, sampled every few seconds over
//! the last five minutes, for the clients' look at a server.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use motile_protocol::now;
use motile_protocol::wire::{Machine, MachineStats, StatsSample};
use sysinfo::{DiskRefreshKind, Disks, Networks, System};
use tokio::sync::watch;

mod icon;

const EVERY: Duration = Duration::from_secs(3);
const KEPT: usize = 100;
/// Interfaces that loop back, or carry what a real one carries again: a VPN, a bridge, a container's
/// or a VM's. On Linux only where no interface is a device, as in a container.
const NOT_COUNTED: [&str; 16] = [
    "lo",
    "utun",
    "tun",
    "tap",
    "wg",
    "tailscale",
    "zt",
    "veth",
    "docker",
    "br-",
    "virbr",
    "bridge",
    "vmenet",
    "awdl",
    "llw",
    "anpi",
];
/// The same on Windows, which names its interfaces for people, in any case.
const NOT_COUNTED_ON_WINDOWS: [&str; 8] =
    ["loopback", "vethernet", "tailscale", "wireguard", "zerotier", "vmware", "virtualbox", "bluetooth"];

static STATS: LazyLock<watch::Sender<MachineStats>> = LazyLock::new(|| {
    let (sender, _) = watch::channel(MachineStats::default());
    let sampled = sender.clone();
    let home = crate::platform::home_dir().unwrap_or_else(|_| PathBuf::from("/"));
    std::thread::Builder::new()
        .name("stats".into())
        .spawn(move || sample(&sampled, &home))
        .expect("the stats thread starts");
    sender
});

static MACHINE: LazyLock<Machine> = LazyLock::new(|| {
    let os = os();
    let icon = Some(icon::detect().to_string());
    let Ok(mut system) = System::new() else { return Machine { os, icon, ..Machine::default() } };
    system.refresh_cpu_usage();
    system.refresh_memory();
    Machine { os, cores: system.cpus().len() as u32, memory_total: memory(&system).1, icon }
});

/// What the machine has: its system, cores and memory, and which kind of machine it is.
pub fn machine() -> Machine {
    MACHINE.clone()
}

/// Starts sampling, so that the first client to look sees the last minutes.
pub fn start() {
    LazyLock::force(&MACHINE);
    LazyLock::force(&STATS);
}

pub fn watch() -> watch::Receiver<MachineStats> {
    STATS.subscribe()
}

fn sample(stats: &watch::Sender<MachineStats>, home: &Path) {
    let Ok(mut system) = System::new() else {
        return tracing::warn!("couldn't read the machine's stats");
    };
    let mut networks = Networks::new_with_refreshed_list().ok();
    let mut disks = Disks::new_with_refreshed_list().ok();
    system.refresh_cpu_usage();
    let os = os();
    let mut samples = VecDeque::with_capacity(KEPT);
    let mut last = Instant::now();
    loop {
        std::thread::sleep(EVERY);
        let elapsed = last.elapsed().as_secs_f64().max(f64::EPSILON);
        last = Instant::now();
        system.refresh_cpu_usage();
        system.refresh_memory();
        let (received, sent) = networks.as_mut().map(|networks| traffic(networks, elapsed)).unwrap_or_default();
        let (disk_used, disk_total) = disks.as_mut().and_then(|disks| disk_of(disks, home)).unwrap_or_default();
        let (memory_used, memory_total) = memory(&system);
        if samples.len() == KEPT {
            samples.pop_front();
        }
        samples.push_back(StatsSample { at: now(), cpu: system.global_cpu_usage(), memory_used, received, sent });
        stats.send_replace(MachineStats {
            cores: system.cpus().len() as u32,
            memory_total,
            disk_used,
            disk_total,
            uptime_secs: System::uptime().unwrap_or_default(),
            os: os.clone(),
            every_secs: EVERY.as_secs_f64(),
            samples: samples.iter().copied().collect(),
        });
    }
}

/// Short, as the machine's own settings name it: "macOS 27.2", "Ubuntu 26.04".
fn os() -> String {
    let name = if cfg!(target_os = "macos") { Ok("macOS".to_string()) } else { System::name() };
    let version = System::os_version().ok();
    short_os(&name.unwrap_or_default(), version.as_deref().map(without_build))
}

/// Windows' version without the build sysinfo adds: "11" of "11 (26100)".
fn without_build(version: &str) -> &str {
    version.split_once(" (").map_or(version, |(version, _)| version)
}

/// Linux's name as people say it, and no version where it only counts the days of a rolling one.
const SHORT_NAMES: [(&str, &str); 4] = [
    ("Debian GNU/Linux", "Debian"),
    ("Fedora Linux", "Fedora"),
    ("Red Hat Enterprise Linux", "RHEL"),
    ("Alpine Linux", "Alpine"),
];
const ROLLING: [&str; 1] = ["openSUSE Tumbleweed"];

fn short_os(name: &str, version: Option<&str>) -> String {
    let name = SHORT_NAMES.iter().find(|(long, _)| *long == name).map_or(name, |(_, short)| short);
    let name = name.trim_end_matches(" GNU/Linux");
    match version {
        Some(version) if !name.is_empty() && !ROLLING.contains(&name) => format!("{name} {version}"),
        _ => name.to_string(),
    }
}

/// In a container with a memory limit, the container's memory rather than the host's.
fn memory(system: &System) -> (u64, u64) {
    let host = (system.used_memory(), system.total_memory());
    match system.cgroup_limits() {
        Some(limits) if limits.total_memory > 0 && limits.total_memory < host.1 => {
            (limits.total_memory.saturating_sub(limits.free_memory), limits.total_memory)
        }
        _ => host,
    }
}

/// Bytes per second received and sent since the last refresh, on the interfaces that count.
fn traffic(networks: &mut Networks, elapsed: f64) -> (u64, u64) {
    networks.refresh(true);
    let devices = devices(Path::new("/sys/class/net"));
    let counted = networks.iter().filter(|(name, _)| {
        let name = name.to_string_lossy();
        match &devices {
            Some(devices) => devices.iter().any(|device| *device == name),
            None => counts(&name),
        }
    });
    let (received, sent) =
        counted.fold((0, 0), |(received, sent), (_, data)| (received + data.received(), sent + data.transmitted()));
    ((received as f64 / elapsed) as u64, (sent as f64 / elapsed) as u64)
}

/// The interfaces on Linux that are hardware, which alone carry the machine's traffic in and out:
/// a bridge, an overlay or a pod's pair has no device and carries what stays on the machine. None
/// where there are none, as in a container.
fn devices(class_net: &Path) -> Option<Vec<String>> {
    let entries = std::fs::read_dir(class_net).ok()?;
    let devices: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().join("device").exists())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    (!devices.is_empty()).then_some(devices)
}

fn counts(interface: &str) -> bool {
    counts_on(interface, cfg!(windows))
}

fn counts_on(interface: &str, windows: bool) -> bool {
    if windows {
        let interface = interface.to_lowercase();
        return !NOT_COUNTED_ON_WINDOWS.iter().any(|prefix| interface.starts_with(prefix));
    }
    !NOT_COUNTED.iter().any(|prefix| interface.starts_with(prefix))
}

/// Used and total bytes of the volume `home` is on. What is used is what isn't free, which on
/// APFS counts the volumes that share its container, as Finder does. The whole list is refreshed:
/// on macOS a disk refreshed alone keeps reading the space it first read.
fn disk_of(disks: &mut Disks, home: &Path) -> Option<(u64, u64)> {
    disks.refresh_specifics(true, DiskRefreshKind::nothing().with_storage());
    let disk = disks
        .iter()
        .filter(|disk| home.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())?;
    Some((disk.total_space().saturating_sub(disk.available_space()), disk.total_space()))
}

#[cfg(test)]
mod tests {
    use super::{counts_on, devices, short_os, without_build};

    #[test]
    fn a_system_is_named_short() {
        assert_eq!(short_os("macOS", Some("27.2")), "macOS 27.2");
        assert_eq!(short_os("Ubuntu", Some("26.04")), "Ubuntu 26.04");
        assert_eq!(short_os("Debian GNU/Linux", Some("12")), "Debian 12");
        assert_eq!(short_os("Red Hat Enterprise Linux", Some("9.4")), "RHEL 9.4");
        assert_eq!(short_os("Kali GNU/Linux", Some("2025.1")), "Kali 2025.1");
        assert_eq!(short_os("openSUSE Tumbleweed", Some("20261201")), "openSUSE Tumbleweed");
        assert_eq!(short_os("Arch Linux", None), "Arch Linux");
        assert_eq!(short_os("", Some("1")), "");
        assert_eq!(short_os("Windows", Some(without_build("11 (26100)"))), "Windows 11");
        assert_eq!(without_build("27.2"), "27.2");
    }

    #[test]
    fn only_the_interfaces_that_carry_traffic_once_count() {
        for counted in ["en0", "eth0", "enp3s0", "wlan0"] {
            assert!(counts_on(counted, false), "{counted}");
        }
        for skipped in
            ["lo", "lo0", "utun3", "tailscale0", "veth1a2b", "docker0", "br-91ab", "bridge100", "vmenet0", "awdl0"]
        {
            assert!(!counts_on(skipped, false), "{skipped}");
        }
        for counted in ["Ethernet", "Wi-Fi", "Local Area Connection"] {
            assert!(counts_on(counted, true), "{counted}");
        }
        for skipped in ["Loopback Pseudo-Interface 1", "vEthernet (WSL)", "Tailscale", "WireGuard Tunnel"] {
            assert!(!counts_on(skipped, true), "{skipped}");
        }
    }

    #[test]
    fn only_hardware_interfaces_count_on_linux() {
        let class_net = tempfile::tempdir().unwrap();
        for (interface, hardware) in
            [("eth0", true), ("wlan0", true), ("cni0", false), ("flannel.1", false), ("veth1a2b", false), ("lo", false)]
        {
            let interface = class_net.path().join(interface);
            std::fs::create_dir(&interface).unwrap();
            if hardware {
                std::fs::create_dir(interface.join("device")).unwrap();
            }
        }
        let mut found = devices(class_net.path()).unwrap();
        found.sort();
        assert_eq!(found, ["eth0", "wlan0"]);

        let container = tempfile::tempdir().unwrap();
        std::fs::create_dir(container.path().join("eth0")).unwrap();
        assert_eq!(devices(container.path()), None);
    }
}
