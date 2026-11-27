//! What the desktop runner reports to `device.*` and `hardware.*` (`engine-api.md` §6.10):
//! read from `/proc` and `/sys` on Linux; anything unreadable stays empty (or 0).
//! `hardware.gpu` comes from `GL_RENDERER` once a window or offscreen context exists.

use std::fs;

use murka_core::DeviceInfo;

/// The machine's facts (cheap: a few small files).
pub fn desktop_device() -> DeviceInfo {
    let read = |path: &str| {
        fs::read_to_string(path)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };
    DeviceInfo {
        model: read("/sys/devices/virtual/dmi/id/product_name"),
        manufacturer: read("/sys/devices/virtual/dmi/id/sys_vendor"),
        os: "Linux".to_owned(),
        os_version: read("/proc/sys/kernel/osrelease"),
        cpu: cpu_name(&read("/proc/cpuinfo")),
        gpu: String::new(),
        ram_mb: total_ram_mb(&read("/proc/meminfo")),
    }
}

/// The first `model name` of `/proc/cpuinfo` (x86), or its `Hardware` line (ARM boards).
fn cpu_name(cpuinfo: &str) -> String {
    ["model name", "Hardware"]
        .iter()
        .find_map(|key| {
            cpuinfo.lines().find_map(|line| {
                let (k, v) = line.split_once(':')?;
                (k.trim() == *key).then(|| v.trim().to_owned())
            })
        })
        .unwrap_or_default()
}

/// `MemTotal` of `/proc/meminfo` (in kB there) in MB.
fn total_ram_mb(meminfo: &str) -> u64 {
    meminfo
        .lines()
        .find_map(|line| {
            let rest = line.strip_prefix("MemTotal:")?;
            rest.split_whitespace().next()?.parse::<u64>().ok()
        })
        .map_or(0, |kb| kb / 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_files() {
        let cpuinfo = "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 7 5800X 8-Core Processor\n\nprocessor\t: 1\nmodel name\t: other\n";
        assert_eq!(cpu_name(cpuinfo), "AMD Ryzen 7 5800X 8-Core Processor");
        assert_eq!(
            cpu_name("Processor\t: ARMv7\nHardware\t: BCM2835\n"),
            "BCM2835"
        );
        assert_eq!(cpu_name(""), "");
        assert_eq!(
            total_ram_mb("MemTotal:       32768000 kB\nMemFree: 1 kB\n"),
            32000
        );
        assert_eq!(total_ram_mb("nothing"), 0);
        let d = desktop_device();
        assert_eq!(d.os, "Linux");
        assert!(d.gpu.is_empty());
    }
}
