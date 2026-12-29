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

/// Are `bytes` more there to take without swapping? Else why not: also where the system doesn't say.
pub(crate) fn leaves(bytes: u64) -> Result<(), String> {
    leaves_of(available()?, bytes)
}

fn leaves_of(available: u64, bytes: u64) -> Result<(), String> {
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    match available >= bytes {
        true => Ok(()),
        false => Err(format!(
            "{:.1} GB of memory are available, and it may take {:.1}",
            gb(available),
            gb(bytes)
        )),
    }
}

/// The bytes programs can take without swapping; else why that isn't known.
#[cfg(not(target_os = "macos"))]
pub(crate) fn available() -> Result<u64, String> {
    match memory() {
        Memory::Available(n) => Ok(n),
        Memory::Total(_) | Memory::Unknown => Err(UNSAID.into()),
    }
}

/// The bytes programs can take without swapping, by the kernel's count of its pages ([`free_of`]).
#[cfg(target_os = "macos")]
pub(crate) fn available() -> Result<u64, String> {
    let (mut pressure, mut size) = (0i32, std::mem::size_of::<i32>());
    // SAFETY: the name is a C string, and `pressure` and `size` are the value it has (an int) and its
    // size.
    let failed = unsafe {
        libc::sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            (&raw mut pressure).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    let pressure = (failed == 0).then_some(pressure);
    // SAFETY: a structure of numbers, for which zeros are values.
    let mut pages: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let (mut count, mut size) = (libc::HOST_VM_INFO64_COUNT, 0);
    // SAFETY: `pages` is what `HOST_VM_INFO64` fills, `count` its size in `integer_t`s, and `size` the
    // kernel's size of a page (the process's own, `vm_page_size`, is another under Rosetta). The right
    // to `host` is this call's own, given back once.
    #[allow(deprecated)] // The crate it points to is a dependency for these calls alone.
    let known = unsafe {
        let host = libc::mach_host_self();
        let info = (&raw mut pages).cast();
        let counted = libc::host_statistics64(host, libc::HOST_VM_INFO64, info, &raw mut count);
        let sized = host_page_size(host, &raw mut size);
        mach_port_deallocate(libc::mach_task_self(), host);
        counted == libc::KERN_SUCCESS && sized == libc::KERN_SUCCESS
    };
    let pages = known.then_some([pages.free_count, pages.inactive_count]);
    free_of(pressure, pages, size as u64)
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    /// The size of the pages the kernel counts.
    fn host_page_size(host: libc::mach_port_t, size: *mut libc::vm_size_t) -> libc::kern_return_t;
    /// Gives back a right of `task` to the port `name`.
    fn mach_port_deallocate(
        task: libc::mach_port_t,
        name: libc::mach_port_t,
    ) -> libc::kern_return_t;
}

/// What macOS has free: its free and its inactive `pages`, of `size` bytes each, while its memory
/// `pressure` is normal (1; 2 warns, 4 is critical). `None`: the call for it failed.
///
/// The free ones count the speculative ones already, and purgeable ones are among the active and the
/// inactive: adding either would count pages twice.
#[cfg(any(target_os = "macos", test))]
fn free_of(pressure: Option<i32>, pages: Option<[u32; 2]>, size: u64) -> Result<u64, String> {
    match (pressure, pages) {
        (Some(1), Some([free, inactive])) => {
            Ok((u64::from(free) + u64::from(inactive)).saturating_mul(size))
        }
        (Some(level), Some(_)) => Err(format!(
            "the system is short of memory (pressure level {level})"
        )),
        _ => Err(UNSAID.into()),
    }
}

/// Why nothing is known of the memory.
const UNSAID: &str = "the system does not say how much memory is available";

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
///
/// What a group has used counts the files its programs read, which the kernel keeps while nobody needs
/// the memory: they are taken off ([`kept_files`]). `MemAvailable` leaves them out too.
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
        let (base, limit, used, files) = match controllers {
            "" => (
                root.to_path_buf(),
                "memory.max",
                "memory.current",
                ["inactive_file", "active_file"],
            ),
            // Its own names without `total_` leave out the groups within, which the use counts.
            c if c.split(',').any(|c| c == "memory") => (
                root.join("memory"),
                "memory.limit_in_bytes",
                "memory.usage_in_bytes",
                ["total_inactive_file", "total_active_file"],
            ),
            _ => continue,
        };
        let own = base.join(path.trim_start_matches('/'));
        for group in own.ancestors().take_while(|g| g.starts_with(&base)) {
            let Some(limit) = read(group.join(limit)) else {
                continue;
            };
            let stat = std::fs::read_to_string(group.join("memory.stat")).unwrap_or_default();
            let used = read(group.join(used)).unwrap_or(0);
            let used = used.saturating_sub(kept_files(&stat, files));
            let left = limit.saturating_sub(used);
            least = Some(least.map_or(left, |l| l.min(left)));
        }
    }
    least
}

/// The bytes of the files the kernel keeps for a group, by the `names` its `memory.stat` has them
/// under; 0 where it doesn't say.
#[cfg(any(target_os = "linux", test))]
fn kept_files(stat: &str, names: [&str; 2]) -> u64 {
    let of = |name: &str| -> Option<u64> {
        let mut lines = stat.lines().filter_map(|l| l.split_once(' '));
        lines.find(|l| l.0 == name)?.1.trim().parse().ok()
    };
    names
        .into_iter()
        .filter_map(of)
        .fold(0, u64::saturating_add)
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
    fn a_second_compiler_needs_room() {
        let gb = 1u64 << 30;
        assert_eq!(leaves_of(2 * gb, 2 * gb), Ok(()));
        let little = "2.0 GB of memory are available, and it may take 3.0";
        assert_eq!(leaves_of(2 * gb, 3 * gb), Err(little.into()));
    }

    #[test]
    fn what_macos_has_free_is_counted_in_pages() {
        let pages = Some([100_000, 31_072]);
        assert_eq!(free_of(Some(1), pages, 16384), Ok(2 << 30));
        // More pages than 32 bits count.
        let most = Some([u32::MAX, u32::MAX]);
        assert_eq!(
            free_of(Some(1), most, 4096),
            Ok((u64::from(u32::MAX) * 2) * 4096)
        );
        for level in [0, 2, 4] {
            let short = format!("the system is short of memory (pressure level {level})");
            assert_eq!(free_of(Some(level), pages, 16384), Err(short));
        }
        for (pressure, pages) in [(None, pages), (Some(1), None), (Some(4), None)] {
            assert_eq!(free_of(pressure, pages, 16384), Err(UNSAID.into()));
        }
    }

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

    /// Files that were read fill a container's memory until somebody needs it: they leave it
    /// free. What its programs have doesn't.
    #[test]
    fn files_a_container_read_are_no_use_of_its_memory() {
        let tmp = tempfile::tempdir().unwrap();
        let put = |path: &str, text: &str| {
            let path = tmp.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let left = |of: &str| limits_leave(tmp.path(), of);
        // Version 2: 900 used, 850 of it files.
        put("a/b/memory.max", "1000\n");
        put("a/b/memory.current", "900\n");
        assert_eq!(left("0::/a/b\n"), Some(100));
        let stat = "anon 40\nfile 860\nshmem 10\ninactive_file 600\nactive_file 250\n";
        put("a/b/memory.stat", stat);
        assert_eq!(left("0::/a/b\n"), Some(950));
        // The group around it is the tighter one, and its programs have the memory.
        put("a/memory.max", "2000\n");
        put("a/memory.current", "1900\n");
        put(
            "a/memory.stat",
            "anon 1800\ninactive_file 60\nactive_file 40\n",
        );
        assert_eq!(left("0::/a/b\n"), Some(200));
        // Counted a moment apart, the files may be more than the use.
        put("a/b/memory.current", "800\n");
        assert_eq!(left("0::/a/b\n"), Some(200));
        put("a/memory.max", "max\n");
        assert_eq!(left("0::/a/b\n"), Some(1000));
        // Version 1, whose use counts the groups within.
        put("memory/j/memory.limit_in_bytes", "1000\n");
        put("memory/j/memory.usage_in_bytes", "900\n");
        put(
            "memory/j/memory.stat",
            "cache 860\ninactive_file 1\nactive_file 1\ntotal_inactive_file 600\ntotal_active_file 250\n",
        );
        assert_eq!(left("2:memory:/j\n"), Some(950));
        put(
            "memory/j/memory.stat",
            "total_inactive_file 10\ntotal_active_file 0\n",
        );
        assert_eq!(left("2:memory:/j\n"), Some(110));
    }

    /// This system says something.
    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    fn this_machine_s_memory_is_known() {
        assert!(!matches!(memory(), Memory::Unknown));
    }
}
