//! The compiler's processes: so many at once, over all libraries this process builds ([`leave_cores`]),
//! and ended when nobody wants what they make ([`Stop`]).

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// The most compiles at once, whatever the machine's core count.
pub(super) const MAX_JOBS: usize = 16;

struct Runs {
    running: usize,
    /// Cores the rest of the process has work for.
    others: usize,
}

static RUNS: Mutex<Runs> = Mutex::new(Runs {
    running: 0,
    others: 0,
});
static ENDED: Condvar = Condvar::new();

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// So many compiles at once beside `others` busy threads: always one.
fn most(cores: usize, others: usize) -> usize {
    cores.saturating_sub(others).clamp(1, MAX_JOBS)
}

/// This process works on `n` cores itself from now on: the compiles that begin leave it those. One goes
/// on always.
pub fn leave_cores(n: usize) {
    lock(&RUNS).others = n;
    ENDED.notify_all();
}

/// One of the compiles that may run, until it is dropped.
struct Turn;

impl Turn {
    fn wait() -> Turn {
        let cores = cores();
        let mut runs = lock(&RUNS);
        while runs.running >= most(cores, runs.others) {
            runs = ENDED.wait(runs).unwrap_or_else(|e| e.into_inner());
        }
        runs.running += 1;
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        lock(&RUNS).running -= 1;
        ENDED.notify_all();
    }
}

/// Ends a build: no other file is compiled, and those that are being compiled are given up.
#[derive(Clone, Default)]
pub struct Stop(Arc<Stopped>);

#[derive(Default)]
struct Stopped {
    said: AtomicBool,
    running: Mutex<Vec<Arc<Mutex<Child>>>>,
}

impl Stop {
    pub fn stop(&self) {
        let running = lock(&self.0.running);
        self.0.said.store(true, Ordering::Release);
        for child in running.iter() {
            // One that has ended is left alone (`Child::kill` knows it once it was waited for).
            let _ = lock(child).kill();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.0.said.load(Ordering::Acquire)
    }

    /// Starts `command`, unless it was stopped.
    fn start(&self, command: &mut Command) -> std::io::Result<Arc<Mutex<Child>>> {
        let mut running = lock(&self.0.running);
        if self.is_stopped() {
            return Err(std::io::Error::other("the build was stopped"));
        }
        let child = Arc::new(Mutex::new(command.spawn()?));
        running.push(child.clone());
        Ok(child)
    }

    fn ended(&self, child: &Arc<Mutex<Child>>) {
        lock(&self.0.running).retain(|c| !Arc::ptr_eq(c, child));
    }
}

/// Runs `command` when it is its turn: whether it did its work, and what it said of errors.
pub(super) fn run(command: &mut Command, stop: &Stop) -> std::io::Result<(bool, String)> {
    let _turn = Turn::wait();
    let child = stop.start(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped()),
    )?;
    let said = lock(&child).stderr.take();
    let mut text = Vec::new();
    let read = said.map_or(Ok(0), |mut said| said.read_to_end(&mut text));
    let status = lock(&child).wait();
    stop.ended(&child);
    read?;
    Ok((
        status?.success(),
        String::from_utf8_lossy(&text).into_owned(),
    ))
}

/// `work` of each number under `n`, in their order, on as many threads as compiles may run: the first
/// error in that order, whichever came first. After one no further number is begun.
pub(super) fn each(
    n: usize,
    work: impl Fn(usize) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let next = Mutex::new(0..n);
    let failed: Mutex<Option<(usize, String)>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..n.min(most(cores(), 0)) {
            scope.spawn(|| loop {
                let Some(at) = lock(&next).next() else {
                    return;
                };
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(at)));
                let done = done.unwrap_or_else(|_| Err("a compile's thread panicked".to_string()));
                if let Err(why) = done {
                    lock(&next).by_ref().for_each(drop);
                    let mut failed = lock(&failed);
                    if failed.as_ref().is_none_or(|(first, _)| at < *first) {
                        *failed = Some((at, why));
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap_or_else(|e| e.into_inner());
    failed.map_or(Ok(()), |(_, why)| Err(why))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_leave_the_others_their_cores() {
        assert_eq!(most(10, 0), 10);
        assert_eq!(most(10, 1), 9);
        assert_eq!(most(64, 1), MAX_JOBS);
        assert_eq!((most(4, 4), most(4, usize::MAX), most(1, 1)), (1, 1, 1));
    }

    /// The first in the files' order is told, though a later one failed before it.
    #[test]
    fn the_first_error_in_order_is_told() {
        for _ in 0..20 {
            let later = std::sync::Barrier::new(2);
            let both = most(cores(), 0) > 1;
            let told = each(40, |at| match at {
                3 | 4 => {
                    if both {
                        later.wait();
                    }
                    Err(format!("{at}"))
                }
                _ => Ok(()),
            });
            assert_eq!(told, Err("3".to_string()));
        }
        assert_eq!(each(0, |_| Err("none".into())), Ok(()));
    }

    #[cfg(unix)]
    #[test]
    fn a_stopped_build_ends_what_runs_and_begins_nothing() {
        let stop = Stop::default();
        let began = std::time::Instant::now();
        std::thread::scope(|scope| {
            let sleeps = scope.spawn(|| run(Command::new("sleep").arg("600"), &stop));
            while lock(&stop.0.running).is_empty() {
                std::thread::yield_now();
            }
            stop.stop();
            assert!(!sleeps.join().unwrap().unwrap().0);
        });
        assert!(began.elapsed().as_secs() < 300);
        assert!(run(&mut Command::new("true"), &stop).is_err());
        assert!(run(&mut Command::new("true"), &Stop::default()).unwrap().0);
    }
}
