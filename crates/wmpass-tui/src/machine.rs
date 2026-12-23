//! What this computer has, where the engine cannot look for itself.

/// The computer's memory in GiB, which a new vault's key settings follow, or `None` where there
/// is no plain way to ask. The engine then uses its default.
pub fn memory_gib() -> Option<f64> {
    // Tests make vaults by the dozen, and the default is dear enough.
    if cfg!(test) {
        return None;
    }
    kib().filter(|kib| *kib > 0).map(|kib| u32::try_from(kib / 1024).map_or(f64::MAX, f64::from) / 1024.0)
}

#[cfg(target_os = "linux")]
fn kib() -> Option<u64> {
    meminfo_kib(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(target_os = "macos")]
fn kib() -> Option<u64> {
    let out = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    std::str::from_utf8(&out.stdout).ok()?.trim().parse::<u64>().ok().map(|bytes| bytes / 1024)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn kib() -> Option<u64> {
    None
}

/// The whole of the memory, from the text of `/proc/meminfo`.
#[cfg(any(target_os = "linux", test))]
fn meminfo_kib(text: &str) -> Option<u64> {
    text.lines().find_map(|line| line.strip_prefix("MemTotal:"))?.split_whitespace().next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_memory_is_read_not_what_is_free() {
        let text = "MemFree:          123456 kB\nMemTotal:       16316412 kB\nMemAvailable:    9000000 kB\n";
        assert_eq!(meminfo_kib(text), Some(16_316_412));
        assert_eq!(meminfo_kib("nothing here"), None);
        assert_eq!(meminfo_kib("MemTotal: many kB"), None);
    }
}
