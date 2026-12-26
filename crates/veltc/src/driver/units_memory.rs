//! Whether this machine has the memory to make a unit of std in the background
//! ([`super::units_background`]): that takes about 900 MB, beside the programs its user works with.

/// The memory that must be available, where the system says how much is.
const AVAILABLE: u64 = 2 << 30;

/// The memory the machine must have, where it doesn't (macOS).
const TOTAL: u64 = 8 << 30;

/// What the system says of its memory, in bytes.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(test), allow(dead_code))] // Each system makes one of them.
enum Memory {
    Available(u64),
    Total(u64),
    Unknown,
}

/// Is there enough to make a unit? Else why not. A system that says nothing has not.
pub(super) fn enough() -> Result<(), String> {
    enough_of(memory())
}

fn enough_of(memory: Memory) -> Result<(), String> {
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    match memory {
        Memory::Available(n) if n >= AVAILABLE => Ok(()),
        Memory::Total(n) if n >= TOTAL => Ok(()),
        Memory::Available(n) => Err(format!("{:.1} GB of memory are available", gb(n))),
        Memory::Total(n) => Err(format!("the machine has {:.1} GB of memory", gb(n))),
        Memory::Unknown => Err("the system does not say how much memory it has".into()),
    }
}

/// `MemAvailable` of /proc/meminfo, what programs can take without swapping; in a container that is
/// the host's, so no more than its limits leave ([`limits_leave`]).
#[cfg(target_os = "linux")]
fn memory() -> Memory {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let of = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let left = limits_leave(std::path::Path::new("/sys/fs/cgroup"), &of);
    match available_in(&text) {
        Some(n) => Memory::Available(left.map_or(n, |l| l.min(n))),
        None => Memory::Unknown,
    }
}

/// What the memory limits of the control groups this process is in (`of`: /proc/self/cgroup) leave
/// of it, below `root` (/sys/fs/cgroup): its own group's, and of those around it. `None` without a
/// limit. In a container its own group is often `root` itself, whatever the path says.
#[cfg(any(target_os = "linux", test))]
fn limits_leave(root: &std::path::Path, of: &str) -> Option<u64> {
    let read = |p: std::path::PathBuf| -> Option<u64> {
        // `max` without a limit; version 1 says a number near the largest there is.
        std::fs::read_to_string(p).ok()?.trim().parse().ok()
    };
    let mut least: Option<u64> = None;
    for line in of.lines() {
        // `<number>:<controllers>:<path>`, no controllers in version 2.
        let mut parts = line.splitn(3, ':').skip(1);
        let (Some(controllers), Some(path)) = (parts.next(), parts.next()) else {
            continue;
        };
        let (base, limit, used) = match controllers {
            "" => (root.to_path_buf(), "memory.max", "memory.current"),
            c if c.split(',').any(|c| c == "memory") => (
                root.join("memory"),
                "memory.limit_in_bytes",
                "memory.usage_in_bytes",
            ),
            _ => continue,
        };
        let own = base.join(path.trim_start_matches('/'));
        for group in own.ancestors().take_while(|g| g.starts_with(&base)) {
            let Some(limit) = read(group.join(limit)) else {
                continue;
            };
            let left = limit.saturating_sub(read(group.join(used)).unwrap_or(0));
            least = Some(least.map_or(left, |l| l.min(left)));
        }
    }
    least
}

#[cfg(any(target_os = "linux", test))]
fn available_in(meminfo: &str) -> Option<u64> {
    let line = (meminfo.lines()).find_map(|l| l.strip_prefix("MemAvailable:"))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kb.checked_mul(1024)
}

#[cfg(target_os = "macos")]
fn memory() -> Memory {
    let (mut bytes, mut size) = (0u64, std::mem::size_of::<u64>());
    // SAFETY: the name is a C string, and `bytes` and `size` are the value `hw.memsize` has (64
    // bits) and its size.
    let failed = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    match failed {
        0 => Memory::Total(bytes),
        _ => Memory::Unknown,
    }
}

#[cfg(windows)]
fn memory() -> Memory {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a `MEMORYSTATUSEX` that says its size, as the function asks.
    match unsafe { GlobalMemoryStatusEx(&raw mut status) } {
        0 => Memory::Unknown,
        _ => Memory::Available(status.ullAvailPhys),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn memory() -> Memory {
    Memory::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_machine_makes_no_unit() {
        let gb = 1u64 << 30;
        assert_eq!(enough_of(Memory::Available(2 * gb)), Ok(()));
        assert_eq!(enough_of(Memory::Total(8 * gb)), Ok(()));
        let little = enough_of(Memory::Available(gb));
        assert_eq!(little, Err("1.0 GB of memory are available".into()));
        assert!(enough_of(Memory::Total(4 * gb)).is_err());
        assert!(enough_of(Memory::Unknown).is_err());
    }

    #[test]
    fn what_linux_says_is_available_is_read() {
        let text =
            "MemTotal:       16473000 kB\nMemFree:         100 kB\nMemAvailable:    2097152 kB\n";
        assert_eq!(available_in(text), Some(2 << 30));
        assert_eq!(available_in("MemTotal: 5 kB\n"), None);
    }

    #[test]
    fn a_container_s_limit_counts_of_either_version() {
        let tmp = tempfile::tempdir().unwrap();
        let put = |path: &str, text: &str| {
            let path = tmp.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        assert_eq!(limits_leave(tmp.path(), "0::/a/b\n"), None);
        // Version 2: the least of the group's own and of those around it.
        put("a/b/memory.max", "max\n");
        put("a/b/memory.current", "5\n");
        assert_eq!(limits_leave(tmp.path(), "0::/a/b\n"), None);
        put("a/memory.max", "1000\n");
        put("a/memory.current", "400\n");
        assert_eq!(limits_leave(tmp.path(), "0::/a/b\n"), Some(600));
        // The path is the host's: the container sees its own group as the root.
        put("memory.max", "900\n");
        put("memory.current", "1000\n");
        assert_eq!(limits_leave(tmp.path(), "0::/docker/x\n"), Some(0));
        // Version 1.
        put("memory/j/memory.limit_in_bytes", "700\n");
        put("memory/j/memory.usage_in_bytes", "100\n");
        let of = "3:cpu,cpuacct:/j\n2:memory:/j\n1:name=systemd:/j\n";
        assert_eq!(limits_leave(tmp.path(), of), Some(600));
    }

    /// This system says something.
    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    fn this_machine_s_memory_is_known() {
        assert!(!matches!(memory(), Memory::Unknown));
    }
}
