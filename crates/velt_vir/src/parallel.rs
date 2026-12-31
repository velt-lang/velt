//! Work on every core for the compiler's per-function stages: the number of threads
//! (`VELT_JOBS`), and running a function over a slice in chunks with the results in the
//! slice's order, so what is built from them doesn't depend on the number of threads.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The most threads `VELT_JOBS` may ask for, per core: each worker reserves a large stack.
const MAX_JOBS_PER_CORE: usize = 4;

/// Stack of a worker thread.
const WORKER_STACK_BYTES: usize = 32 << 20;

thread_local! {
    /// How many threads work beside this one on something else ([`with_one_beside`]).
    static BESIDE: Cell<usize> = const { Cell::new(0) };
}

/// The number of threads the compiler works on: `VELT_JOBS` when it is a positive number (at
/// most 4 per core), else the machine's available parallelism. Less those that work beside this one.
pub fn jobs() -> usize {
    let cores = || std::thread::available_parallelism().map_or(1, |n| n.get());
    let all = jobs_from(std::env::var("VELT_JOBS").ok().as_deref(), cores);
    all.saturating_sub(BESIDE.get()).max(1)
}

/// One of [`BESIDE`] as long as it lives, also where the work beside it is given up by a panic.
struct Taken;

impl Taken {
    fn one() -> Taken {
        BESIDE.set(BESIDE.get() + 1);
        Taken
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        BESIDE.set(BESIDE.get() - 1);
    }
}

/// `work`, with `other` on a thread of its own beside it, with the checker's stack, as it goes down the
/// checked bodies. In `work` [`jobs`] is one less. `None`: no thread started. A panic of `other` is raised
/// here.
pub(crate) fn with_one_beside<T, R: Send>(
    other: impl FnOnce() -> R + Send,
    work: impl FnOnce() -> T,
) -> (T, Option<R>) {
    std::thread::scope(|s| {
        let thread = std::thread::Builder::new()
            .name("velt-worker".into())
            .stack_size(velt_sema::SEMA_STACK_BYTES);
        let other = thread.spawn_scoped(s, other).ok();
        let out = {
            let _taken = other.is_some().then(Taken::one);
            work()
        };
        let other = other.map(|h| {
            h.join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        });
        (out, other)
    })
}

fn jobs_from(var: Option<&str>, cores: impl FnOnce() -> usize) -> usize {
    let cores = cores();
    match var.map(str::trim).and_then(|v| v.parse::<usize>().ok()) {
        Some(n) if n > 0 => n.min(cores * MAX_JOBS_PER_CORE),
        _ => cores,
    }
}

/// `work(first index, chunk)` over `items` in chunks of `chunk` items, on up to `jobs` threads
/// (the calling thread among them); the results in the chunks' order. Fewer than `min_items`
/// items run on the calling thread alone. A worker's panic is re-raised with its own payload.
pub fn map_chunks<T, R>(
    items: &[T],
    chunk: usize,
    min_items: usize,
    jobs: usize,
    work: impl Fn(usize, &[T]) -> R + Sync,
) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    map_chunks_on(WORKER_STACK_BYTES, items, (chunk, min_items), jobs, work)
}

/// [`map_chunks`] of work that goes down the checked bodies, however deep they are: with the checker's
/// stack.
pub(crate) fn map_chunks_deep<T, R>(
    items: &[T],
    chunk: usize,
    min_items: usize,
    jobs: usize,
    work: impl Fn(usize, &[T]) -> R + Sync,
) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    let stack = velt_sema::SEMA_STACK_BYTES;
    map_chunks_on(stack, items, (chunk, min_items), jobs, work)
}

fn map_chunks_on<T, R>(
    stack: usize,
    items: &[T],
    (chunk, min_items): (usize, usize),
    jobs: usize,
    work: impl Fn(usize, &[T]) -> R + Sync,
) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    let chunk = chunk.max(1);
    let chunks = items.len().div_ceil(chunk);
    let workers = if items.len() < min_items {
        1
    } else {
        jobs.min(chunks)
    };
    if workers <= 1 {
        return (items.chunks(chunk).enumerate())
            .map(|(c, part)| work(c * chunk, part))
            .collect();
    }
    let next = AtomicUsize::new(0);
    let run = || {
        let mut done = Vec::new();
        loop {
            let c = next.fetch_add(1, Ordering::Relaxed);
            if c >= chunks {
                return done;
            }
            let start = c * chunk;
            let end = (start + chunk).min(items.len());
            done.push((c, work(start, &items[start..end])));
        }
    };
    let mut results = std::thread::scope(|scope| {
        // A thread that cannot start leaves its share to the others (the calling thread works
        // too, so every chunk gets done).
        let spawned: Vec<_> = (1..workers)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .name("velt-worker".into())
                    .stack_size(stack)
                    .spawn_scoped(scope, run)
                    .ok()
            })
            .collect();
        let mut results = run();
        for handle in spawned {
            match handle.join() {
                Ok(done) => results.extend(done),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        results
    });
    results.sort_unstable_by_key(|&(c, _)| c);
    results.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn velt_jobs_overrides_the_cores_when_positive() {
        assert_eq!(jobs_from(Some("3"), || 8), 3);
        assert_eq!(jobs_from(Some(" 1 "), || 8), 1);
        assert_eq!(jobs_from(Some("99999"), || 8), 32);
        assert_eq!(jobs_from(Some("0"), || 8), 8);
        assert_eq!(jobs_from(Some("many"), || 8), 8);
        assert_eq!(jobs_from(None, || 8), 8);
    }

    /// What works beside a thread counts: no more than [`jobs`] at once, whatever the work starts.
    #[test]
    fn one_beside_counts_as_a_job() {
        let all = jobs();
        if all < 2 {
            return;
        }
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let work = || {
            most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            (0..200).for_each(|_| std::thread::yield_now());
            now.fetch_sub(1, Ordering::SeqCst);
        };
        let left = AtomicUsize::new(1);
        let other = || {
            most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            while left.load(Ordering::SeqCst) > 0 {
                std::thread::yield_now();
            }
            now.fetch_sub(1, Ordering::SeqCst);
            7
        };
        let (inside, found) = with_one_beside(other, || {
            let inside = jobs();
            map_chunks(&[0; 2_000], 1, 0, inside, |_, _| work());
            left.store(0, Ordering::SeqCst);
            inside
        });
        assert_eq!((inside, found), (all - 1, Some(7)));
        let most = most.load(Ordering::SeqCst);
        assert!(most <= all, "{most} threads worked where {all} may");
        assert_eq!(jobs(), all);
        let given_up = std::panic::catch_unwind(|| with_one_beside(|| (), || panic!("given up")));
        assert!(given_up.is_err() && jobs() == all);
    }

    /// Results come in the chunks' order on any number of threads, each chunk with its first
    /// index.
    #[test]
    fn results_are_in_chunk_order_on_any_number_of_threads() {
        let items: Vec<usize> = (0..1003).collect();
        for jobs in [1, 2, 7, 64] {
            let got = map_chunks(&items, 10, 0, jobs, |start, part| {
                assert_eq!(part[0], start);
                part.to_vec()
            });
            assert_eq!(got.concat(), items, "{jobs} threads");
        }
    }
}
