//! A process this one started, with all that one started: `velt install` runs git, which runs others
//! in its turn. Only what is known to be below it is ended; in doubt a process is left alone, as a
//! process id is given out again once its process is gone.

use std::process::Child;

/// What ends a child and all below it. Made right after the child was started.
pub(crate) struct Tree {
    #[cfg(windows)]
    job: Option<windows::Job>,
}

impl Tree {
    pub(crate) fn of(child: &Child) -> Tree {
        #[cfg(not(windows))]
        let _ = child;
        Tree {
            #[cfg(windows)]
            job: windows::Job::of(child),
        }
    }

    /// Kills `child`, which this was made for and which hasn't been waited for, and all below it, and
    /// waits for its end.
    pub(crate) fn kill(&self, child: &mut Child) {
        #[cfg(unix)]
        unix::kill_below(child.id());
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.end();
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(windows)]
mod windows {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
    };

    /// A job of the child's own: what it starts is in it too. Closing it ends nothing, so what a
    /// finished child left running stays.
    pub(super) struct Job(OwnedHandle);

    impl Job {
        pub(super) fn of(child: &Child) -> Option<Job> {
            // SAFETY: an anonymous job with default security; the handle is owned by the result.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if job.is_null() {
                return None;
            }
            // SAFETY: as above.
            let job = unsafe { OwnedHandle::from_raw_handle(job) };
            // SAFETY: both handles are valid for the call.
            let put =
                unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) };
            (put != 0).then_some(Job(job))
        }

        pub(super) fn end(&self) {
            // SAFETY: the job is this one's, and only the child and what it started are in it.
            unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
        }
    }
}

#[cfg(unix)]
mod unix {
    use std::time::{Duration, Instant};

    use libc::pid_t;

    /// How long a process may take to stop: one waits in the kernel until a child it started runs its
    /// program, say.
    const STOPS: Duration = Duration::from_secs(1);

    /// Kills all below `top`, a child that hasn't been waited for. Each is stopped before it is asked for
    /// its own: a process that runs could start another that nobody sees, or wait for one, whose id is
    /// another's then. `top` is left stopped.
    pub(super) fn kill_below(top: u32) {
        let Ok(top) = pid_t::try_from(top) else {
            return;
        };
        // From the top down: each stopped, or gone but not waited for.
        let mut all = vec![top];
        let mut ask = match stop(top) {
            true => vec![top],
            false => vec![],
        };
        while let Some(of) = ask.pop() {
            for pid in children(of) {
                if parent(pid) != Some(of) {
                    continue;
                }
                let stopped = stop(pid);
                if parent(pid) != Some(of) {
                    // The parent waits for none, but the system may do so for it (`SIGCHLD` ignored).
                    signal(pid, libc::SIGCONT);
                    continue;
                }
                all.push(pid);
                if stopped {
                    ask.push(pid);
                }
            }
        }
        for &pid in all[1..].iter().rev() {
            signal(pid, libc::SIGKILL);
        }
    }

    pub(super) fn signal(pid: pid_t, signal: libc::c_int) {
        // SAFETY: a plain signal, to a process below a child of ours. Its parent is stopped, so nobody
        // waited for it and the id is still its own.
        unsafe { libc::kill(pid, signal) };
    }

    /// Stops process `pid` and waits until nothing of it runs: whether it came to that in time.
    pub(super) fn stop(pid: pid_t) -> bool {
        signal(pid, libc::SIGSTOP);
        let since = Instant::now();
        while runs(pid) {
            if since.elapsed() > STOPS {
                return false;
            }
            std::thread::sleep(Duration::from_micros(100));
        }
        true
    }

    /// Does a thread of `pid` run, or may it?
    #[cfg(target_os = "linux")]
    fn runs(pid: pid_t) -> bool {
        let threads = std::fs::read_dir(format!("/proc/{pid}/task"));
        let mut threads = threads.into_iter().flatten().flatten();
        threads.any(|t| {
            let state = std::fs::read_to_string(t.path().join("stat"));
            let state = state.ok().and_then(|s| field(&s, 0)?.chars().next());
            state.is_some_and(|s| !"TtZX".contains(s))
        })
    }

    /// The processes whose parent is `of`.
    #[cfg(target_os = "linux")]
    pub(super) fn children(of: pid_t) -> Vec<pid_t> {
        let dirs = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        let pids = dirs.filter_map(|d| d.file_name().to_str()?.parse().ok());
        pids.filter(|&pid| parent(pid) == Some(of)).collect()
    }

    #[cfg(target_os = "linux")]
    fn parent(pid: pid_t) -> Option<pid_t> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        field(&stat, 1)?.parse().ok()
    }

    /// Field `n` of a `stat` file after the name: the state, the parent, …
    #[cfg(target_os = "linux")]
    fn field(stat: &str, n: usize) -> Option<&str> {
        // `pid (name) state parent …`: the name may have any character.
        let (_, after) = stat.rsplit_once(')')?;
        after.split_whitespace().nth(n)
    }

    #[cfg(target_vendor = "apple")]
    fn runs(pid: pid_t) -> bool {
        about(pid).is_some_and(|p| p.pbi_status != libc::SSTOP && p.pbi_status != libc::SZOMB)
    }

    #[cfg(target_vendor = "apple")]
    fn parent(pid: pid_t) -> Option<pid_t> {
        about(pid)?.pbi_ppid.try_into().ok()
    }

    /// What the system knows of `pid`; `None` for one that is gone.
    #[cfg(target_vendor = "apple")]
    fn about(pid: pid_t) -> Option<libc::proc_bsdinfo> {
        // SAFETY: a structure of numbers, for which all zeros is a value.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of_val(&info) as libc::c_int;
        // SAFETY: it writes no more than `size` bytes to `info`.
        let n = unsafe {
            let to = (&raw mut info).cast();
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, to, size)
        };
        (n == size).then_some(info)
    }

    #[cfg(target_vendor = "apple")]
    pub(super) fn children(of: pid_t) -> Vec<pid_t> {
        let mut pids: Vec<pid_t> = vec![0; 4096];
        let room = std::mem::size_of_val(&pids[..]) as libc::c_int;
        // SAFETY: it writes no more than `room` bytes of process ids to `pids`.
        let n = unsafe { libc::proc_listchildpids(of, pids.as_mut_ptr().cast(), room) };
        pids.truncate(usize::try_from(n).unwrap_or(0));
        pids.retain(|&pid| pid > 0);
        pids
    }

    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    fn runs(_: pid_t) -> bool {
        false
    }

    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    fn parent(_: pid_t) -> Option<pid_t> {
        None
    }

    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    pub(super) fn children(_: pid_t) -> Vec<pid_t> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::Tree;

    /// The hang guard: what is left of a tree sleeps longer.
    const GUARD: Duration = Duration::from_secs(30);

    /// Starts `command`, whose output all below it hold open, waits until it says `up`, ends it with
    /// all below it, and sees the output close.
    fn all_end(command: &mut Command) {
        let mut child: Child = command.stdout(Stdio::piped()).spawn().unwrap();
        let tree = Tree::of(&child);
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(out.any(|line| line.unwrap().ends_with("up")));
        tree.kill(&mut child);
        let (tell, closed) = channel();
        std::thread::spawn(move || {
            out.for_each(drop);
            let _ = tell.send(());
        });
        closed.recv_timeout(GUARD).expect("one below it lives on");
    }

    const LEVEL: &str = "VELT_TEST_TREE_LEVEL";

    /// Not a test of its own: a process of the tree of `three_levels_end_with_the_first`.
    #[test]
    fn a_level() {
        let Ok(level) = std::env::var(LEVEL) else {
            return;
        };
        if level == "0" {
            println!("up");
        } else {
            let below = (level.parse::<u32>().unwrap() - 1).to_string();
            let mut next = level_of(&below).spawn().unwrap();
            let _ = next.wait();
        }
        std::thread::sleep(2 * GUARD);
    }

    fn level_of(level: &str) -> Command {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "tree::tests::a_level", "--nocapture"]);
        c.env(LEVEL, level);
        c
    }

    #[test]
    fn three_levels_end_with_the_first() {
        all_end(&mut level_of("2"));
    }

    /// Two processes that start others and wait for them all the time end with all those.
    #[cfg(unix)]
    #[test]
    fn one_that_starts_others_ends_with_them() {
        let turn = "while :; do sleep 100 & kill $!; wait $!; done 2>/dev/null";
        let script = format!("sh -c '{turn}' & sleep 100 & echo up; {turn}");
        for _ in 0..20 {
            all_end(Command::new("sh").args(["-c", &script]));
        }
    }

    /// Once `stop` is back, the processes below stay the ones they are: none is started, and none is
    /// waited for, whose id another could get.
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    #[test]
    fn a_stopped_one_keeps_those_below_it() {
        let turn = "while :; do (:) & (:) & wait; done";
        let mut child = Command::new("sh").args(["-c", turn]).spawn().unwrap();
        let tree = Tree::of(&child);
        let pid = child.id().try_into().unwrap();
        let mut changed = vec![];
        for round in 0..1000 {
            assert!(super::unix::stop(pid));
            let below = super::unix::children(pid);
            std::thread::sleep(Duration::from_micros(500));
            if super::unix::children(pid) != below {
                changed.push(round);
            }
            super::unix::signal(pid, libc::SIGCONT);
            std::thread::sleep(Duration::from_micros(round % 700));
        }
        tree.kill(&mut child);
        assert!(changed.is_empty(), "{changed:?}");
    }
}
