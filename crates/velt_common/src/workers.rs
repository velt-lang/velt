//! The compiler's worker threads, kept for the whole run: a stage that splits its work asks for
//! helpers with [`run_on`], and the threads that helped the stage before help this one. A check runs
//! dozens of short passes over a program's modules; new threads for each cost more than they
//! saved in a small program.

use std::any::Any;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Stack of a worker: the checker's passes recurse over the program's trees, as deep as on the
/// checking thread. Only what a worker uses of it takes memory.
const STACK_BYTES: usize = 64 << 20;

/// How long a worker waits for more work before it ends: the stages of a build follow each other
/// at once, and a program the compiler goes on to run has no thread of ours beside its own.
const KEPT_FOR: Duration = Duration::from_millis(200);

/// The most workers of a process, whatever is asked for by how many threads.
const MOST: usize = 256;

/// The work of one [`run_on`], made to look `'static`: it is called only while `run_on` waits.
#[derive(Clone, Copy)]
struct Work(&'static (dyn Fn() + Sync));

struct Job {
    id: u64,
    work: Work,
    /// The helpers that may still join.
    open: usize,
    /// Those at work.
    busy: usize,
    /// What the first of them that panicked said.
    panic: Option<Box<dyn Any + Send>>,
}

struct Pool {
    jobs: Vec<Job>,
    last_id: u64,
    /// The workers there are, and those of them that wait for work.
    workers: usize,
    idle: usize,
}

static POOL: Mutex<Pool> = Mutex::new(Pool {
    jobs: Vec::new(),
    last_id: 0,
    workers: 0,
    idle: 0,
});
/// A job came.
static CAME: Condvar = Condvar::new();
/// A job's last helper is done.
static DONE: Condvar = Condvar::new();

fn pool() -> MutexGuard<'static, Pool> {
    POOL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs `work` on this thread and on up to `helpers` workers at once, and returns when each of these
/// calls has. `work` takes the parts of what is to be done one by one until none is left, so it may
/// run on fewer threads than asked for: this thread does not wait for a worker that hasn't begun.
/// A panic of `work` goes on here, this thread's own first.
pub fn run_on(helpers: usize, work: &(dyn Fn() + Sync)) {
    if helpers == 0 {
        return work();
    }
    // SAFETY: only the lifetime changes. A worker calls `work` only while its job counts it as
    // busy, and `Open` ends the job and waits for the last of them before this function is left,
    // by a panic too.
    let lasting = Work(unsafe {
        std::mem::transmute::<&(dyn Fn() + Sync), &'static (dyn Fn() + Sync)>(work)
    });
    let mut open = Open(offer(helpers, lasting), None);
    work();
    open.close();
    if let Some(panic) = open.1.take() {
        resume_unwind(panic);
    }
}

/// Adds the job and sees to it that workers come; the job's id.
fn offer(helpers: usize, work: Work) -> u64 {
    let mut p = pool();
    p.last_id += 1;
    let id = p.last_id;
    p.jobs.push(Job {
        id,
        work,
        open: helpers,
        busy: 0,
        panic: None,
    });
    let new = helpers.saturating_sub(p.idle).min(MOST - p.workers);
    p.workers += new;
    let wake = helpers.min(p.idle);
    drop(p);
    (0..wake).for_each(|_| CAME.notify_one());
    for i in 0..new {
        let started = std::thread::Builder::new()
            .name("velt-worker".into())
            .stack_size(STACK_BYTES)
            .spawn(worker);
        if started.is_err() {
            // None may start: the others do its share.
            pool().workers -= new - i;
            break;
        }
    }
    id
}

/// A job that workers may join, and its panic once it is closed.
struct Open(u64, Option<Box<dyn Any + Send>>);

impl Open {
    /// Nobody joins the job from here on; waits for those who did.
    fn close(&mut self) {
        let mut p = pool();
        loop {
            let Some(i) = p.jobs.iter().position(|j| j.id == self.0) else {
                return;
            };
            p.jobs[i].open = 0;
            if p.jobs[i].busy == 0 {
                self.1 = p.jobs.swap_remove(i).panic;
                return;
            }
            p = DONE.wait(p).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.close();
    }
}

fn worker() {
    let mut p = pool();
    loop {
        if let Some(job) = p.jobs.iter_mut().find(|j| j.open > 0) {
            job.open -= 1;
            job.busy += 1;
            let (id, work) = (job.id, job.work);
            drop(p);
            let result = catch_unwind(AssertUnwindSafe(work.0));
            p = pool();
            // The job stays while a helper of it is busy.
            if let Some(job) = p.jobs.iter_mut().find(|j| j.id == id) {
                if let Err(panic) = result {
                    job.panic.get_or_insert(panic);
                }
                job.busy -= 1;
                if job.busy == 0 {
                    DONE.notify_all();
                }
            }
            continue;
        }
        p.idle += 1;
        let (woken, waited) =
            (CAME.wait_timeout(p, KEPT_FOR)).unwrap_or_else(PoisonError::into_inner);
        p = woken;
        p.idle -= 1;
        if waited.timed_out() && p.jobs.iter().all(|j| j.open == 0) {
            p.workers -= 1;
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Barrier;

    use super::*;

    /// The threads that ran a job which every one of `helpers + 1` threads must join.
    fn all_join(helpers: usize) -> HashSet<std::thread::ThreadId> {
        let (met, seen) = (Barrier::new(helpers + 1), Mutex::new(HashSet::new()));
        run_on(helpers, &|| {
            met.wait();
            seen.lock().unwrap().insert(std::thread::current().id());
        });
        seen.into_inner().unwrap()
    }

    /// One job after another gets the same helpers: a run of passes starts no thread per pass.
    #[test]
    fn the_next_job_has_the_threads_of_the_last() {
        let mut seen = HashSet::new();
        for _ in 0..200 {
            let ran = all_join(3);
            assert_eq!(ran.len(), 4);
            assert!(ran.contains(&std::thread::current().id()));
            seen.extend(ran);
        }
        // Tests of this process that ask at the same time may take some of them.
        assert!(seen.len() < 100, "{} threads for 200 jobs", seen.len());
    }

    /// The caller goes on once its helpers are done, not before: what the job borrows is its own.
    #[test]
    fn no_helper_outlives_the_job() {
        for _ in 0..500 {
            let (left, inside) = (AtomicUsize::new(100), AtomicUsize::new(0));
            run_on(4, &|| {
                inside.fetch_add(1, Ordering::SeqCst);
                while (left.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)))
                    .is_ok()
                {}
                inside.fetch_sub(1, Ordering::SeqCst);
            });
            assert_eq!(inside.load(Ordering::SeqCst), 0);
        }
    }

    /// A job inside a job, on a worker too, ends though every worker may be taken.
    #[test]
    fn jobs_may_ask_for_help_themselves() {
        let ran = AtomicUsize::new(0);
        run_on(3, &|| {
            run_on(3, &|| {
                ran.fetch_add(1, Ordering::SeqCst);
            });
        });
        assert!(ran.load(Ordering::SeqCst) >= 1);
    }

    /// A helper's panic reaches the caller, after the others are done, and the pool goes on.
    #[test]
    fn a_helper_s_panic_reaches_the_caller() {
        let (caller, met) = (std::thread::current().id(), Barrier::new(3));
        let result = catch_unwind(AssertUnwindSafe(|| {
            run_on(2, &|| {
                met.wait();
                if std::thread::current().id() != caller {
                    panic!("ICE: a helper");
                }
            })
        }));
        let said = result.expect_err("no panic");
        assert_eq!(said.downcast_ref::<&str>(), Some(&"ICE: a helper"));
        assert_eq!(all_join(2).len(), 3);
    }

    /// The caller's own panic waits for the helpers, which still use what it borrowed.
    #[test]
    fn the_caller_s_panic_waits_for_the_helpers() {
        let (caller, met) = (std::thread::current().id(), Barrier::new(2));
        let done = AtomicUsize::new(0);
        let result = catch_unwind(AssertUnwindSafe(|| {
            run_on(1, &|| {
                met.wait();
                if std::thread::current().id() == caller {
                    panic!("ICE: the caller");
                }
                (0..1000).for_each(|_| std::thread::yield_now());
                done.fetch_add(1, Ordering::SeqCst);
            })
        }));
        assert!(result.is_err());
        assert_eq!(done.load(Ordering::SeqCst), 1);
    }
}
