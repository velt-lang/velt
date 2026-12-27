//! A trial, not for a release: how long work over many functions takes when N processes made by
//! `fork` each do a share, the answers thrown away (`VELT_FORK_TRIAL=1,2,4`).

use crate::ctx::Ctx;
use crate::defs::{BodyState, FnSource};
use crate::hir::DefId;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

#[repr(C)]
struct Timespec {
    s: i64,
    ns: i64,
}

unsafe extern "C" {
    fn fork() -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn _exit(code: i32) -> !;
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(at: *mut u8, len: usize) -> i32;
    fn clock_gettime(clock: i32, to: *mut Timespec) -> i32;
    fn getrusage(who: i32, to: *mut i64) -> i32;
}

fn clock(id: i32) -> u64 {
    let mut t = Timespec { s: 0, ns: 0 };
    unsafe { clock_gettime(id, &mut t) };
    t.s as u64 * 1_000_000_000 + t.ns as u64
}
/// Wall time and this process's processor time.
fn wall() -> u64 {
    clock(1)
}
fn cpu() -> u64 {
    clock(2)
}
fn faults() -> u64 {
    let mut r = [0i64; 32];
    unsafe { getrusage(0, r.as_mut_ptr()) };
    r[8] as u64
}

const WORKERS: usize = 16;

#[repr(C)]
struct Shared {
    next: AtomicUsize,
    began: [AtomicU64; WORKERS],
    ended: [AtomicU64; WORKERS],
    cpu: [AtomicU64; WORKERS],
    faults: [AtomicU64; WORKERS],
    items: [AtomicU64; WORKERS],
}

fn counts() -> Vec<usize> {
    let v = std::env::var("VELT_FORK_TRIAL").unwrap_or_default();
    v.split(',').filter_map(|n| n.parse().ok()).filter(|n| (1..=WORKERS).contains(n)).collect()
}

pub(crate) fn on() -> bool {
    !counts().is_empty()
}

/// `work` of each of `n` items, the first ones first, by each number of processes asked for, three
/// times over. `before`: what every process does first.
pub(crate) fn run(cx: &mut Ctx, name: &str, n: usize, before: impl Fn(&mut Ctx), work: impl Fn(&mut Ctx, usize)) {
    let ms = |ns: u64| ns as f64 / 1e6;
    for round in 0..3 {
        for &procs in &counts() {
            let size = std::mem::size_of::<Shared>();
            let at = unsafe { mmap(std::ptr::null_mut(), size, 3, 0x21, -1, 0) };
            assert!(at as isize != -1, "ICE: no shared memory");
            let shared = unsafe { &*(at as *const Shared) };
            let start = wall();
            let mut pids = vec![];
            for w in 0..procs {
                let pid = unsafe { fork() };
                assert!(pid >= 0, "ICE: no fork");
                if pid == 0 {
                    shared.began[w].store(wall(), Relaxed);
                    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        before(cx);
                        loop {
                            let i = shared.next.fetch_add(1, Relaxed);
                            if i >= n {
                                break;
                            }
                            work(cx, i);
                            shared.items[w].fetch_add(1, Relaxed);
                        }
                    }));
                    shared.cpu[w].store(cpu(), Relaxed);
                    shared.faults[w].store(faults(), Relaxed);
                    shared.ended[w].store(wall(), Relaxed);
                    unsafe { _exit(i32::from(ok.is_err())) }
                }
                pids.push(pid);
            }
            let forked = wall();
            let mut bad = 0;
            for p in pids {
                let mut status = 0;
                unsafe { waitpid(p, &mut status, 0) };
                bad += i32::from(status != 0);
            }
            let gone = wall();
            let all = |a: &[AtomicU64; WORKERS]| (0..procs).map(|w| a[w].load(Relaxed)).collect::<Vec<_>>();
            let last = all(&shared.ended).into_iter().max().unwrap_or(0);
            let first = all(&shared.began).into_iter().max().unwrap_or(0);
            let took: Vec<String> = (0..procs)
                .map(|w| format!("{:.0}", ms(shared.ended[w].load(Relaxed).saturating_sub(shared.began[w].load(Relaxed)))))
                .collect();
            eprintln!(
                "fork-trial: {name} run {round} N={procs} items {n}: wall {:.1} ms (first fork to last end), forks {:.1} ms (last began at {:.1}), ends reaped at {:.1}; each {} ms; cpu {:.1} ms, faults {}, failed {bad}",
                ms(last.saturating_sub(start)), ms(forked - start), ms(first.saturating_sub(start)), ms(gone - start), took.join("/"),
                ms(all(&shared.cpu).iter().sum()), all(&shared.faults).iter().sum::<u64>()
            );
            unsafe { munmap(at, size) };
        }
    }
}

/// The share of a child that runs a whole pass: how many share, which one it is, and whether the
/// lists of `lazy_std::walked` are shared out as well as those of `Ctx::unit_fns`.
static SHARE: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// Is function `i` of this process's share?
pub(crate) fn mine(i: usize) -> bool {
    let n = SHARE[0].load(Relaxed);
    n < 2 || i % n == SHARE[1].load(Relaxed)
}

/// [`mine`], in a list of `lazy_std::walked`.
pub(crate) fn mine_walked(cx: &Ctx, i: usize) -> bool {
    SHARE[2].load(Relaxed) == 0 || mine(i) || !matches!(cx.info.get(i), Some(crate::defs::DefInfo::Fn(_)))
}

/// The pass `f`, run by children of which each has its share of the functions, before it is run.
pub(crate) fn pass(cx: &mut Ctx, name: &str, f: impl Fn(&mut Ctx)) {
    if std::env::var_os("VELT_FORK_PASSES").is_none() || SHARE[0].load(Relaxed) != 0 {
        return;
    }
    let mut out = format!("fork-pass: {name}");
    for (procs, walked) in [(1, 0), (2, 1), (4, 0), (4, 1)] {
        let mut times: Vec<u64> = (0..3)
            .map(|_| {
                let size = std::mem::size_of::<Shared>();
                let at = unsafe { mmap(std::ptr::null_mut(), size, 3, 0x21, -1, 0) };
                assert!(at as isize != -1, "ICE: no shared memory");
                let shared = unsafe { &*(at as *const Shared) };
                let start = wall();
                let pids: Vec<i32> = (0..procs)
                    .map(|w| {
                        let pid = unsafe { fork() };
                        assert!(pid >= 0, "ICE: no fork");
                        if pid == 0 {
                            SHARE[0].store(procs, Relaxed);
                            SHARE[1].store(w, Relaxed);
                            SHARE[2].store(walked, Relaxed);
                            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(cx)));
                            shared.ended[w].store(wall(), Relaxed);
                            unsafe { _exit(i32::from(ok.is_err())) }
                        }
                        pid
                    })
                    .collect();
                let mut bad = false;
                for p in pids {
                    let mut status = 0;
                    unsafe { waitpid(p, &mut status, 0) };
                    bad |= status != 0;
                }
                let last = (0..procs).map(|w| shared.ended[w].load(Relaxed)).max().unwrap_or(0);
                unsafe { munmap(at, size) };
                if bad { u64::MAX } else { last.saturating_sub(start) }
            })
            .collect();
        times.sort_unstable();
        let kind = if walked == 1 { "w" } else { "" };
        out += &match times[1] {
            u64::MAX => format!(" | N={procs}{kind} failed"),
            t => format!(" | N={procs}{kind} {:.1}", t as f64 / 1e6),
        };
    }
    eprintln!("{out}");
}

/// Every body this check has checked, checked again. `first`: how long the first time took.
pub(crate) fn bodies(cx: &mut Ctx, from: u32, first: std::time::Duration) {
    if !on() {
        return;
    }
    let mut fns: Vec<(usize, DefId)> = vec![];
    for &d in &cx.fn_defs {
        let f = cx.fn_info(d);
        let Some(src) = f.source.get() else { continue };
        if f.state != BodyState::Done || d.0 < from {
            continue;
        }
        let span = match src {
            FnSource::Decl(d) => d.body.span,
            FnSource::Default(_, b) => b.span,
        };
        fns.push(((span.hi - span.lo) as usize, d));
    }
    fns.sort_by_key(|f| std::cmp::Reverse(f.0));
    let bytes: usize = fns.iter().map(|f| f.0).sum();
    eprintln!("fork-trial: check_bodies itself took {:.1} ms; {} bodies, {bytes} bytes of source, the largest {}; defs {}", first.as_secs_f64() * 1e3, fns.len(), fns.first().map_or(0, |f| f.0), cx.defs.len());
    let (t, mut w) = (std::time::Instant::now(), crate::units::codec::Writer::new());
    let mut sizes: Vec<usize> = (fns.iter())
        .map(|f| crate::units::codec::encoded_len(&cx.defs[f.1 .0 as usize], &mut w))
        .collect();
    sizes.sort_unstable();
    let sum: usize = sizes.iter().sum();
    eprintln!("fork-trial: the checked bodies encoded: {sum} bytes, median {}, largest {}, in {:.1} ms", sizes.get(sizes.len() / 2).unwrap_or(&0), sizes.last().unwrap_or(&0), t.elapsed().as_secs_f64() * 1e3);
    let warm = std::env::var_os("VELT_FORK_EMPTY").is_none();
    run(cx, "bodies", fns.len(), |cx| if !warm { forget(cx) }, |cx, i| {
        let d = fns[i].1;
        cx.fn_info_mut(d).state = BodyState::Unchecked;
        crate::body::ensure_body(cx, d);
    });
}

/// The memos a body's check fills, emptied.
fn forget(cx: &mut Ctx) {
    crate::units::codec::unit::clear_memos(cx);
    // What a body's first check decides for its next one.
    cx.literal_types = Default::default();
    cx.any_uses = Default::default();
    cx.late_returns = Default::default();
    cx.key_bodies = Default::default();
}
