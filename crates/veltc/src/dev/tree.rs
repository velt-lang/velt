//! A process with all it started: `velt install` runs git, which runs others in its turn.

use std::process::Child;

/// Kills `child`, which hasn't been waited for, and every process below it, and waits for its end.
pub(super) fn kill(child: &mut Child) {
    #[cfg(unix)]
    unix::kill_below(child.id());
    #[cfg(windows)]
    {
        // Windows tells no parent of a process that is gone: the tree while it stands.
        let id = child.id().to_string();
        let mut all = std::process::Command::new("taskkill");
        let _ = all.args(["/T", "/F", "/PID", &id]).output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
mod unix {
    use libc::pid_t;

    /// Stops `top` and then kills what is below it, each stopped before it is asked for its own: one that
    /// runs could start another that nobody sees.
    pub(super) fn kill_below(top: u32) {
        let Ok(top) = pid_t::try_from(top) else {
            return;
        };
        let mut all = vec![top];
        let mut next = 0;
        while let Some(&pid) = all.get(next) {
            next += 1;
            // SAFETY: a plain signal; `top` is a child that hasn't been waited for, and the others are
            // below it: a parent that is stopped waits for none, so their ids are still theirs.
            unsafe { libc::kill(pid, libc::SIGSTOP) };
            all.extend(children(pid));
        }
        for &pid in all[1..].iter().rev() {
            // SAFETY: as above.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }

    /// The processes whose parent is `of`.
    #[cfg(target_os = "linux")]
    fn children(of: pid_t) -> Vec<pid_t> {
        let dirs = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        let pids = dirs.filter_map(|d| d.file_name().to_str()?.parse().ok());
        pids.filter(|&pid| parent(pid) == Some(of)).collect()
    }

    #[cfg(target_os = "linux")]
    fn parent(pid: pid_t) -> Option<pid_t> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // `pid (name) state parent …`: the name may have any character.
        let (_, after) = stat.rsplit_once(')')?;
        after.split_whitespace().nth(1)?.parse().ok()
    }

    #[cfg(target_vendor = "apple")]
    fn children(of: pid_t) -> Vec<pid_t> {
        let mut pids: Vec<pid_t> = vec![0; 4096];
        let room = std::mem::size_of_val(&pids[..]) as libc::c_int;
        // SAFETY: it writes no more than `room` bytes of process ids to `pids`.
        let n = unsafe { libc::proc_listchildpids(of, pids.as_mut_ptr().cast(), room) };
        pids.truncate(usize::try_from(n).unwrap_or(0));
        pids.retain(|&pid| pid > 0);
        pids
    }

    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    fn children(_: pid_t) -> Vec<pid_t> {
        vec![]
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    #[test]
    fn all_below_a_process_end_with_it() {
        // Three levels; the last ones hold the output open, which ends with them.
        let script = "sh -c 'sleep 600 & echo up; wait' & sleep 600";
        let mut child = Command::new("sh")
            .args(["-c", script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        assert_eq!(out.next().unwrap().unwrap(), "up");
        super::kill(&mut child);
        assert!(out.next().is_none(), "the output closed");
    }
}
