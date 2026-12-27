//! The compiler's table of open files is large before it has threads (`veltc::open_files`), so no
//! build waits for the system to enlarge it.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};

mod no_window;
mod test_dir;

/// A build that waits for its turn, as another has the output's lock: what the system says of it.
/// `limit` is the number of files it may have open.
fn waiting(limit: Option<libc::rlim_t>) -> (usize, Vec<i32>, String) {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    std::fs::write(dir.join("a.velt"), "console.log(\"hi\");\n").unwrap();
    let lock = std::fs::File::create(dir.join("a.std.lock")).unwrap();
    lock.lock().unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "a.velt", "-o", "a", "-v"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(n) = limit {
        let set = move || {
            let l = libc::rlimit {
                rlim_cur: n,
                rlim_max: n,
            };
            // SAFETY: a plain system call, allowed between fork and exec.
            match unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &l) } {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            }
        };
        // SAFETY: `set` only makes that call.
        unsafe { cmd.pre_exec(set) };
    }
    let mut child = cmd.spawn().unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let mut said = String::new();
    while !said.contains("waiting for another build") {
        assert_ne!(err.read_line(&mut said).unwrap(), 0, "no wait: {said}");
    }
    let (size, open) = table(&child);
    drop(lock);
    std::io::Read::read_to_string(&mut err, &mut said).unwrap();
    assert!(child.wait().unwrap().success(), "{said}");
    (size, open, said)
}

/// The size of the table of `child`, and the files it has open.
fn table(child: &Child) -> (usize, Vec<i32>) {
    (size_of(child.id()), files_of(child.id()))
}

/// The files the process `id` has open.
fn files_of(id: u32) -> Vec<i32> {
    let open = std::fs::read_dir(format!("/proc/{id}/fd")).unwrap();
    let number = |e: std::io::Result<std::fs::DirEntry>| e.unwrap().file_name();
    let open = open.map(|e| number(e).to_str().unwrap().parse().unwrap());
    open.collect()
}

/// The size of the table of the process `id`.
fn size_of(id: u32) -> usize {
    let status = std::fs::read_to_string(format!("/proc/{id}/status")).unwrap();
    let size = (status.lines()).find_map(|l| l.strip_prefix("FDSize:"));
    size.unwrap().trim().parse().unwrap()
}

#[test]
fn the_table_is_large_from_the_start() {
    let (size, open, _) = waiting(None);
    assert!(size >= 256, "room for {size} files");
    // What made it large is closed again. (Files of this process may be open there too.)
    let own = files_of(std::process::id());
    let left: Vec<_> = (open.iter().filter(|n| **n >= 64 && !own.contains(n))).collect();
    assert!(left.is_empty(), "{left:?} of {open:?}, {own:?} here");
}

/// A limit under it takes what there is, without a word. (The build begins with a table of the size
/// this process has, where that has many files open.)
#[test]
fn a_low_limit_is_no_error() {
    let own = size_of(std::process::id());
    for limit in [64, 256] {
        let (size, _, said) = waiting(Some(limit));
        let most = own.max(limit as usize);
        assert!(
            size <= most,
            "room for {size} files of {limit}, {own} before"
        );
        assert!(
            !said.contains("error") && !said.contains("warning"),
            "{said}"
        );
    }
}
