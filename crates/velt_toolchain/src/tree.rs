//! A process this one started, with all that one started: `velt install` runs git, which runs others
//! in its turn. Only what is known to be below it is ended; in doubt a process is left alone, as a
//! process id is given out again once its process is gone.

use std::process::{Child, Command};
use std::time::Duration;

/// How long all below a child is looked for: one that can't be stopped (another user's) may start others for good.
const LOOKS: Duration = Duration::from_secs(5);

/// What ends a child and all below it.
pub(crate) struct Tree {
    #[cfg(windows)]
    job: Option<windows::Job>,
}

impl Tree {
    /// Starts `command` as one that is to be ended with all it starts. It has a session of its own, without the
    /// terminal: while those below are stopped and killed, the system may send all of their process group a hangup
    /// (macOS does), and this process is not to be among them. So a terminal's Ctrl-C doesn't reach them: who
    /// starts one ends it. (Ctrl-\, which nobody catches, ends it no more: it goes on to its end by itself.) And
    /// what asks something at the terminal, as ssh does for a passphrase or an unknown host, fails at once.
    pub(crate) fn start(command: &mut Command) -> std::io::Result<(Child, Tree)> {
        #[cfg(unix)]
        {
            let own_session = || {
                // SAFETY: a plain system call; it fails for none that was just forked.
                match unsafe { libc::setsid() } {
                    -1 => Err(std::io::Error::last_os_error()),
                    _ => Ok(()),
                }
            };
            // SAFETY: `setsid` may be called between fork and exec, and nothing else is.
            unsafe { std::os::unix::process::CommandExt::pre_exec(command, own_session) };
        }
        let child = command.spawn()?;
        let tree = Tree::of(&child);
        Ok((child, tree))
    }

    fn of(child: &Child) -> Tree {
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
        self.kill_within(child, LOOKS);
    }

    fn kill_within(&self, child: &mut Child, looks: Duration) {
        #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
        let _ = looks;
        #[cfg(target_os = "linux")]
        below::kill(child.id(), looks);
        #[cfg(target_vendor = "apple")]
        {
            let _killed = below::kill(child.id(), looks);
            #[cfg(test)]
            tests::KILLED.set(format!("{_killed:?}"));
        }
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

#[cfg(target_os = "linux")]
mod below {
    use std::time::{Duration, Instant};

    use libc::pid_t;

    /// How long a process may take to stop: one waits in the kernel until a child it started runs its
    /// program, say.
    const STOPS: Duration = Duration::from_secs(1);

    /// One that is stopped, and when it started: with its process id that tells it from a later one.
    pub(super) struct One {
        pub(super) pid: pid_t,
        born: Option<u64>,
    }

    /// Kills all below `top`, a child that hasn't been waited for and is left stopped. They are looked for
    /// `looks` long at most.
    pub(super) fn kill(top: u32, looks: Duration) {
        if let Ok(top) = pid_t::try_from(top) {
            end(&stop_all(top, looks));
        }
    }

    /// Stops `top` and all below it. Each is stopped before it is asked for its own: a process that runs
    /// could start another that nobody sees, or wait for one, whose id is another's then.
    pub(super) fn stop_all(top: pid_t, looks: Duration) -> Vec<One> {
        let since = Instant::now();
        let born_top = born(top);
        stop(top);
        // From the top down.
        let mut all = vec![One {
            pid: top,
            born: born_top,
        }];
        let mut known = 0;
        // Until a look finds none that is new: one that was in the kernel when it was stopped comes out
        // with the child it was starting.
        while known != all.len() && since.elapsed() < looks {
            known = all.len();
            let mut next = 0;
            while let Some(of) = all.get(next).map(|one| one.pid) {
                next += 1;
                for pid in children(of) {
                    let born_at = born(pid);
                    if all.iter().any(|one| one.pid == pid) || parent(pid) != Some(of) {
                        continue;
                    }
                    stop(pid);
                    if born_at.is_some() && born(pid) == born_at {
                        all.push(One { pid, born: born_at });
                    } else {
                        // It ended meanwhile, and another has its id.
                        signal(pid, libc::SIGCONT);
                    }
                }
            }
        }
        all
    }

    /// Kills all but the first of `all`, from the last up, each if it is still the one that was stopped.
    pub(super) fn end(all: &[One]) {
        for one in all[1..].iter().rev() {
            if born(one.pid) == one.born {
                signal(one.pid, libc::SIGKILL);
            }
        }
    }

    pub(super) fn signal(pid: pid_t, signal: libc::c_int) {
        // SAFETY: a plain signal, to a process that was just seen below a child of ours.
        unsafe { libc::kill(pid, signal) };
    }

    /// Stops process `pid` and waits until nothing of it runs: whether it came to that in time.
    pub(super) fn stop(pid: pid_t) -> bool {
        signal(pid, libc::SIGSTOP);
        let since = Instant::now();
        while runs(pid) && since.elapsed() < STOPS {
            std::thread::sleep(Duration::from_micros(100));
        }
        !runs(pid)
    }

    /// Does a thread of `pid` run, or may it?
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
    pub(super) fn children(of: pid_t) -> Vec<pid_t> {
        let dirs = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        let pids = dirs.filter_map(|d| d.file_name().to_str()?.parse().ok());
        pids.filter(|&pid| parent(pid) == Some(of)).collect()
    }

    fn parent(pid: pid_t) -> Option<pid_t> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        field(&stat, 1)?.parse().ok()
    }

    /// When `pid` started, in the system's ticks.
    fn born(pid: pid_t) -> Option<u64> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        field(&stat, 19)?.parse().ok()
    }

    /// Field `n` of a `stat` file after the name: the state, the parent, …
    fn field(stat: &str, n: usize) -> Option<&str> {
        // `pid (name) state parent …`: the name may have any character.
        let (_, after) = stat.rsplit_once(')')?;
        after.split_whitespace().nth(n)
    }
}

/// macOS numbers its processes a second time, and never gives such a number out again: by them one is
/// told from a later one with its process id. While its parent lives, a process says the number of that; once
/// the parent is gone it says launchd's. What stays is the version the parent had when it started this
/// one (a process has a new version with each program it runs), which is unique as well.
///
/// So all below are found and stopped while their parents live, and then killed. One that was being
/// started meanwhile is known by its first parent's version.
#[cfg(target_vendor = "apple")]
mod below {
    use std::time::{Duration, Instant};

    use libc::{c_int, pid_t};

    /// How long one that was killed may take to be gone.
    const GOES: Duration = Duration::from_secs(1);

    /// How long a process may give no answer: one that is starting its program has none for a moment.
    const ANSWERS: Duration = Duration::from_millis(100);

    /// `struct proc_uniqidentifierinfo` of XNU's `bsd/sys/proc_info.h`, which `libc` doesn't have.
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub(super) struct Unique {
        uuid: [u8; 16],
        id: u64,
        started_by: u64,
        version: i32,
        first_parent_version: i32,
        rest: [u64; 2],
    }

    const PROC_PIDUNIQIDENTIFIERINFO: c_int = 17;

    /// One that is to end.
    #[derive(Debug)]
    pub(super) struct One {
        pub(super) pid: pid_t,
        pub(super) id: u64,
        /// All it was seen to have: it may have started others in each.
        pub(super) versions: Vec<i32>,
        /// How often it was killed: a signal that comes while it starts its program may be lost.
        pub(super) killed: u32,
    }

    impl One {
        fn new(pid: pid_t, p: &Unique) -> One {
            One {
                pid,
                id: p.id,
                versions: vec![p.version],
                killed: 0,
            }
        }

        fn signal(&self, signal: c_int) {
            // SAFETY: a plain signal, to a child of ours or a process just seen to be started by one
            // below it.
            unsafe { libc::kill(self.pid, signal) };
        }

        /// Stops it if it is still there.
        fn stop(&self) {
            if unique(self.pid).is_some_and(|p| p.id == self.id) {
                self.signal(libc::SIGSTOP);
            }
        }

        /// Kills it if it is still there: whether it was.
        fn end(&mut self) -> bool {
            let Some(p) = unique(self.pid).filter(|p| p.id == self.id) else {
                return false;
            };
            self.saw(&p);
            self.signal(libc::SIGKILL);
            self.killed += 1;
            true
        }

        fn saw(&mut self, p: &Unique) {
            if !self.versions.contains(&p.version) {
                self.versions.push(p.version);
            }
        }

        fn started(&self, p: &Unique) -> bool {
            let version = p.first_parent_version;
            p.started_by == self.id || version != 0 && self.versions.contains(&version)
        }
    }

    /// Kills `top`, a child that hasn't been waited for, and all below it, looked for twice `looks` at
    /// most: those it killed.
    pub(super) fn kill(top: u32, looks: Duration) -> Vec<One> {
        let mut all: Vec<One> = vec![];
        let Ok(top) = pid_t::try_from(top) else {
            return all;
        };
        let Some(first) = unique(top) else {
            return all;
        };
        let first = One::new(top, &first);
        first.stop();
        all.push(first);
        find(&mut all, looks, |all, new| {
            all[new..].iter().for_each(One::stop)
        });
        find(&mut all, looks, |all, _| {
            let since = Instant::now();
            let mut there = || {
                all.iter_mut()
                    .filter_map(|one| one.end().then_some(()))
                    .count()
            };
            while there() > 0 && since.elapsed() < GOES {
                std::thread::sleep(Duration::from_micros(500));
            }
        });
        all
    }

    /// Adds to `all` what those in it started, until two looks in a row find none. Before each look, `then`
    /// does what is to be done to them; those from the number it is given on are new.
    fn find(all: &mut Vec<One>, looks: Duration, then: impl Fn(&mut [One], usize)) {
        let mut nothing: Option<Instant> = None;
        let mut quiet = 0;
        let mut new = all.len();
        let since = Instant::now();
        while quiet < 2 && since.elapsed() < looks {
            then(all, new);
            new = all.len();
            let mut silent = false;
            for pid in pids() {
                let Some(p) = unique(pid) else {
                    // SAFETY: no signal, only the question whether one could be sent.
                    silent |= unsafe { libc::kill(pid, 0) } == 0;
                    continue;
                };
                if let Some(one) = all.iter_mut().find(|one| one.id == p.id) {
                    one.saw(&p);
                } else if all.iter().any(|one| one.started(&p)) {
                    all.push(One::new(pid, &p));
                }
            }
            if all.len() > new {
                nothing = None;
                quiet = 0;
                continue;
            }
            // One that is starting its program gives no answer for a moment.
            let from = *nothing.get_or_insert_with(Instant::now);
            if !(silent && from.elapsed() < ANSWERS) {
                quiet += 1;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    /// The numbers of `pid` and of the one that started it; `None` for one that is gone.
    pub(super) fn unique(pid: pid_t) -> Option<Unique> {
        let mut info = Unique {
            uuid: [0; 16],
            id: 0,
            started_by: 0,
            version: 0,
            first_parent_version: 0,
            rest: [0; 2],
        };
        let size = std::mem::size_of::<Unique>() as c_int;
        // SAFETY: it writes no more than `size` bytes to `info`, a structure of numbers.
        let n = unsafe {
            let to = (&raw mut info).cast();
            libc::proc_pidinfo(pid, PROC_PIDUNIQIDENTIFIERINFO, 0, to, size)
        };
        (n == size).then_some(info)
    }

    /// All processes.
    fn pids() -> Vec<pid_t> {
        let mut room = 1024;
        loop {
            let mut pids: Vec<pid_t> = vec![0; room];
            let size = std::mem::size_of_val(&pids[..]) as c_int;
            // SAFETY: it writes no more than `size` bytes of process ids to `pids`.
            let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
            let n = usize::try_from(n).unwrap_or(0);
            if n < room {
                pids.truncate(n);
                return pids;
            }
            room *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::Tree;

    /// The hang guard: what is left of a tree sleeps longer.
    const GUARD: Duration = Duration::from_secs(30);

    /// Starts `command`, whose output all below it hold open, waits until it says `up`, ends it with
    /// all below it, and sees the output close.
    fn all_end(command: &mut Command) {
        let (mut child, tree) = Tree::start(command.stdout(Stdio::piped())).unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(out.any(|line| line.unwrap().ends_with("up")));
        tree.kill(&mut child);
        let (tell, closed) = channel();
        std::thread::spawn(move || {
            out.for_each(drop);
            let _ = tell.send(());
        });
        if closed.recv_timeout(GUARD).is_err() {
            panic!("one below it lives on:\n{}", left());
        }
    }

    #[cfg(target_vendor = "apple")]
    thread_local! {
        /// What the last `Tree::kill` of this thread ended.
        pub(super) static KILLED: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }

    /// The processes that sleep, for the report of a failure.
    fn left() -> String {
        let all = Command::new("ps")
            .args(["-A", "-o", "pid,ppid,stat,args"])
            .output();
        let all = all.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        let mut said = String::new();
        for line in all.unwrap_or_default().lines() {
            if !line.contains("sleep") {
                continue;
            }
            said += &format!("{line}\n");
            #[cfg(target_vendor = "apple")]
            {
                let pid = line.split_whitespace().next().and_then(|p| p.parse().ok());
                said += &format!("  {:?}\n", pid.and_then(super::below::unique));
            }
        }
        #[cfg(target_vendor = "apple")]
        {
            said += &format!("killed: {}\n", KILLED.with_borrow(String::clone));
        }
        said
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

    /// Where the time for the looks is over, the first ends all the same, and none is left stopped: the
    /// sleep goes on to its end.
    #[cfg(unix)]
    #[test]
    fn the_looks_have_an_end() {
        let mut sleeps = Command::new("sh");
        sleeps.args(["-c", "sleep 3 & echo up; wait"]);
        let (mut child, tree) = Tree::start(sleeps.stdout(Stdio::piped())).unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        assert_eq!(out.next().unwrap().unwrap(), "up");
        tree.kill_within(&mut child, Duration::ZERO);
        assert!(child.try_wait().unwrap().is_some());
        let (tell, closed) = channel();
        std::thread::spawn(move || tell.send(out.count()));
        assert_eq!(closed.recv_timeout(GUARD), Ok(0), "it is stopped");
    }

    /// One whose parent somebody else ends between the stop and the kill ends too.
    #[cfg(target_os = "linux")]
    #[test]
    fn one_whose_parent_is_gone_ends() {
        let mut child = Command::new("sh")
            .args(["-c", "sh -c 'sleep 100 & echo up; wait' & wait"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
        assert_eq!(out.next().unwrap().unwrap(), "up");
        let all = super::below::stop_all(child.id().try_into().unwrap(), super::LOOKS);
        assert_eq!(all.len(), 3);
        super::below::signal(all[1].pid, libc::SIGKILL);
        std::thread::sleep(Duration::from_millis(50));
        super::below::end(&all);
        child.kill().unwrap();
        child.wait().unwrap();
        let (tell, closed) = channel();
        std::thread::spawn(move || tell.send(out.count()));
        assert_eq!(closed.recv_timeout(GUARD), Ok(0), "it lives on");
    }

    /// Once `stop` is back, the processes below stay the ones they are: none is started, and none is
    /// waited for, whose id another could get.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_stopped_one_keeps_those_below_it() {
        let turn = "while :; do (:) & (:) & wait; done";
        let mut child = Command::new("sh").args(["-c", turn]).spawn().unwrap();
        let tree = Tree::of(&child);
        let pid = child.id().try_into().unwrap();
        let mut changed = vec![];
        for round in 0..1000 {
            assert!(super::below::stop(pid));
            let below = super::below::children(pid);
            std::thread::sleep(Duration::from_micros(500));
            if super::below::children(pid) != below {
                changed.push(round);
            }
            super::below::signal(pid, libc::SIGCONT);
            std::thread::sleep(Duration::from_micros(round % 700));
        }
        tree.kill(&mut child);
        assert!(changed.is_empty(), "{changed:?}");
    }
}
