//! Which of the servers' icons the machine is: a Mac by its model's name, a Linux machine by what
//! its owner set in `/etc/machine-info`, by being a container, a DGX Spark or a virtual machine, or
//! by the chassis its firmware names, as `hostnamectl` does, and a Windows PC by whether it has a
//! battery.

use motile_protocol::auth_api::DEFAULT_SERVER_ICON;

#[cfg(target_os = "macos")]
pub fn detect() -> &'static str {
    mac::product_name().or_else(mac::model_identifier).map_or(DEFAULT_SERVER_ICON, |name| mac::of_mac(&name))
}

#[cfg(target_os = "linux")]
pub fn detect() -> &'static str {
    linux::of_linux(&|path| std::fs::read_to_string(path).ok())
}

/// A laptop when it has a battery, otherwise a desktop.
#[cfg(windows)]
pub fn detect() -> &'static str {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return DEFAULT_SERVER_ICON;
    }
    match status.BatteryFlag {
        NO_BATTERY | UNKNOWN => "monitor",
        _ => "laptop",
    }
}

#[cfg(any(target_os = "macos", test))]
mod mac {
    use super::DEFAULT_SERVER_ICON;

    /// The model's name, "Mac mini (M6)": only Apple's chips have it.
    #[cfg(target_os = "macos")]
    pub fn product_name() -> Option<String> {
        let listed = run("/usr/sbin/ioreg", &["-p", "IODeviceTree", "-r", "-n", "product", "-d", "1"])?;
        let line = listed.lines().find(|line| line.contains("\"product-name\""))?;
        let name = line.split_once("<\"")?.1.split_once("\">")?.0;
        Some(name.to_string())
    }

    /// The model's identifier, which names the family on Intel ("Macmini8,1") but not on Apple's chips
    /// ("Mac14,3").
    #[cfg(target_os = "macos")]
    pub fn model_identifier() -> Option<String> {
        run("/usr/sbin/sysctl", &["-n", "hw.model"])
    }

    #[cfg(target_os = "macos")]
    fn run(program: &str, args: &[&str]) -> Option<String> {
        let output = std::process::Command::new(program).args(args).output().ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        output.status.success().then(|| text.trim().to_string())
    }

    const MACS: [(&str, &str); 8] = [
        ("MacBook", "laptop"),
        ("Mac mini", "mac-mini"),
        ("Macmini", "mac-mini"),
        ("Mac Studio", "mac-studio"),
        ("iMac", "monitor"),
        ("Mac Pro", "pc-case"),
        ("MacPro", "pc-case"),
        ("VirtualMac", "cloud"),
    ];

    pub fn of_mac(name: &str) -> &'static str {
        let found = MACS.iter().find(|(start, _)| name.starts_with(start));
        found.map_or(DEFAULT_SERVER_ICON, |(_, icon)| icon)
    }
}

#[cfg(any(target_os = "linux", test))]
mod linux {
    use super::DEFAULT_SERVER_ICON;

    /// What the firmware of a virtual machine names its maker or model with.
    const VIRTUAL: [&str; 18] = [
        "QEMU",
        "KVM",
        "Amazon EC2",
        "Google",
        "DigitalOcean",
        "Hetzner",
        "VMware",
        "innotek",
        "VirtualBox",
        "Parallels",
        "Xen",
        "Virtual Machine",
        "Virtualization",
        "Linode",
        "Vultr",
        "Scaleway",
        "OpenStack",
        "Bochs",
    ];

    pub fn of_linux(read: &dyn Fn(&str) -> Option<String>) -> &'static str {
        let set = read("/etc/machine-info").and_then(|info| {
            let line = info.lines().find_map(|line| line.trim().strip_prefix("CHASSIS="))?;
            of_chassis_name(line.trim_matches(|character| character == '"' || character == '\''))
        });
        if let Some(icon) = set {
            return icon;
        }
        if read("/.dockerenv").is_some() || read("/run/.containerenv").is_some() {
            return "container";
        }
        let firmware =
            ["sys_vendor", "product_name"].map(|file| read(&format!("/sys/class/dmi/id/{file}")).unwrap_or_default());
        if firmware[1].replace('_', " ").contains("DGX Spark") {
            return "dgx-spark";
        }
        let hypervisor = read("/proc/cpuinfo").is_some_and(|cpus| {
            cpus.lines()
                .any(|line| line.starts_with("flags") && line.split_whitespace().any(|flag| flag == "hypervisor"))
        });
        if hypervisor || VIRTUAL.iter().any(|name| firmware.iter().any(|text| text.contains(name))) {
            return "cloud";
        }
        let chassis =
            read("/sys/class/dmi/id/chassis_type").and_then(|text| text.trim().parse().ok()).and_then(of_chassis_type);
        if let Some(icon) = chassis {
            return icon;
        }
        if read("/proc/device-tree/model").is_some() {
            return "cpu";
        }
        DEFAULT_SERVER_ICON
    }

    /// `CHASSIS` in `/etc/machine-info`, as `hostnamectl set-chassis` writes it.
    fn of_chassis_name(name: &str) -> Option<&'static str> {
        match name {
            "desktop" => Some("monitor"),
            "laptop" | "convertible" | "tablet" => Some("laptop"),
            "server" => Some("server"),
            "vm" => Some("cloud"),
            "container" => Some("container"),
            "embedded" => Some("cpu"),
            _ => None,
        }
    }

    /// SMBIOS's chassis types. "Other" and "Unknown" say nothing.
    fn of_chassis_type(kind: u32) -> Option<&'static str> {
        match kind {
            3 | 4 | 13 | 15 | 24 => Some("monitor"),
            6 | 7 => Some("pc-case"),
            8 | 9 | 10 | 11 | 14 | 30 | 31 | 32 => Some("laptop"),
            17 | 23 | 25 | 28 | 29 => Some("server"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::linux::of_linux;
    use super::mac::of_mac;

    fn linux(files: &[(&str, &str)]) -> &'static str {
        let files: HashMap<String, String> =
            files.iter().map(|(path, text)| (path.to_string(), text.to_string())).collect();
        of_linux(&|path| files.get(path).cloned())
    }

    #[test]
    fn a_mac_is_known_by_its_models_name_or_identifier() {
        assert_eq!(of_mac("Mac mini (M6)"), "mac-mini");
        assert_eq!(of_mac("Mac Studio (2025)"), "mac-studio");
        assert_eq!(of_mac("MacBook Pro (14-inch, 2024)"), "laptop");
        assert_eq!(of_mac("iMac (24-inch, 2024)"), "monitor");
        assert_eq!(of_mac("Macmini8,1"), "mac-mini");
        assert_eq!(of_mac("MacPro7,1"), "pc-case");
        assert_eq!(of_mac("VirtualMac2,1"), "cloud");
        assert_eq!(of_mac("Mac14,3"), "server");
    }

    #[test]
    fn a_linux_machine_is_known_by_its_chassis() {
        assert_eq!(linux(&[("/sys/class/dmi/id/chassis_type", "10\n")]), "laptop");
        assert_eq!(linux(&[("/sys/class/dmi/id/chassis_type", "3\n")]), "monitor");
        assert_eq!(linux(&[("/sys/class/dmi/id/chassis_type", "7\n")]), "pc-case");
        assert_eq!(linux(&[("/sys/class/dmi/id/chassis_type", "23\n")]), "server");
        assert_eq!(linux(&[("/sys/class/dmi/id/chassis_type", "2\n")]), "server");
        assert_eq!(linux(&[("/proc/device-tree/model", "Raspberry Pi 5 Model B Rev 1.0\0")]), "cpu");
        assert_eq!(linux(&[]), "server");
    }

    #[test]
    fn a_virtual_machine_or_a_container_is_known_before_its_chassis() {
        let chassis = ("/sys/class/dmi/id/chassis_type", "1\n");
        assert_eq!(linux(&[chassis, ("/sys/class/dmi/id/sys_vendor", "Amazon EC2\n")]), "cloud");
        assert_eq!(linux(&[chassis, ("/sys/class/dmi/id/product_name", "Virtual Machine\n")]), "cloud");
        assert_eq!(linux(&[chassis, ("/proc/cpuinfo", "flags\t\t: fpu vme hypervisor lahf_lm\n")]), "cloud");
        assert_eq!(linux(&[("/.dockerenv", ""), ("/sys/class/dmi/id/sys_vendor", "QEMU\n")]), "container");
    }

    #[test]
    fn a_dgx_spark_is_known_by_its_firmwares_product_name() {
        let spark =
            [("/sys/class/dmi/id/product_name", "NVIDIA_DGX_Spark\n"), ("/sys/class/dmi/id/chassis_type", "3\n")];
        assert_eq!(linux(&spark), "dgx-spark");
        assert_eq!(linux(&[("/sys/class/dmi/id/product_name", "NVIDIA DGX Spark\n")]), "dgx-spark");
    }

    #[test]
    fn what_the_owner_set_comes_first() {
        let files = [("/etc/machine-info", "PRETTY_HOSTNAME=Den\nCHASSIS=\"desktop\"\n"), ("/.dockerenv", "")];
        assert_eq!(linux(&files), "monitor");
        assert_eq!(linux(&[("/etc/machine-info", "CHASSIS=watch\n"), ("/.dockerenv", "")]), "container");
    }
}
