//! Where the checker spends its time: with `VELT_SEMA_TIMINGS` set, each check prints the time
//! of every pass and of every round of the whole program (`crate::check_on_current_thread`) to
//! stderr. Off, a pass costs one thread-local read.

use std::cell::RefCell;
use std::time::{Duration, Instant};

thread_local! {
    /// The passes timed in this check, in order, with their time; `None` when timing is off.
    static PASSES: RefCell<Option<Vec<(&'static str, Duration)>>> = const { RefCell::new(None) };
}

/// The rounds of the whole program checked by this process (`crate::check_rounds`).
static ROUNDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One more round of the whole program.
fn note_round() {
    ROUNDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// How many rounds one check may take. Each round is there because the one before found something,
/// so they end by themselves (the most seen is 69, in a large program that gives up what throws):
/// this only stops a check whose rounds find the same again and again, before it takes all memory.
const MOST_ROUNDS: usize = 250;

/// The rounds of one check, counted as each starts.
#[derive(Default)]
pub(crate) struct Rounds(std::cell::Cell<usize>);

impl Rounds {
    /// Round `name` starts.
    #[track_caller]
    pub(crate) fn start(&self, name: &'static str) {
        velt_common::give_up::point();
        let nth = self.0.get() + 1;
        self.0.set(nth);
        note_lately(name);
        // As it comes: a check that stops in the middle prints no totals. Not by the name the totals
        // have it under, which tests count.
        if PASSES.with(|p| p.borrow().is_some()) {
            let what = name.strip_prefix("round: ").unwrap_or(name);
            eprintln!("velt-sema: round {nth} starts: {what}");
        }
        assert!(
            nth <= MOST_ROUNDS,
            "ICE: the check doesn't end: it started over {MOST_ROUNDS} times, the last time for `{name}`"
        );
        note_round();
    }
}

thread_local! {
    /// The last rounds and marks of this thread's check, for an internal error ([`lately`]).
    static LATELY: RefCell<std::collections::VecDeque<&'static str>> = RefCell::default();
}

/// How many of them are kept.
const LATELY_KEPT: usize = 12;

fn note_lately(name: &'static str) {
    LATELY.with(|l| {
        let mut l = l.borrow_mut();
        if l.len() == LATELY_KEPT {
            l.pop_front();
        }
        l.push_back(name);
    });
}

/// The last rounds and marks, the oldest first.
pub(crate) fn lately() -> String {
    LATELY.with(|l| {
        let names: Vec<String> = l.borrow().iter().map(|n| format!("`{n}`")).collect();
        names.join(", ")
    })
}

/// How many times this process has checked a whole program so far (a new `Ctx` per round, each
/// (a2) round, generator round or sharing retry included): what `--timings` reports.
pub fn check_rounds() -> usize {
    ROUNDS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The bodies of std's functions this process has checked (`crate::std_bodies`).
static STD_BODIES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Those the check by std's unit left to the unit, and one; 0 where none did (`crate::std_bodies_left`).
static STD_BODIES_LEFT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Whether the check by std's unit reached the executor's own modules (`crate::executor_reached`).
static EXECUTOR_REACHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How many bodies of std's functions this process has checked so far, each as often as it was.
pub fn std_bodies() -> usize {
    STD_BODIES.load(std::sync::atomic::Ordering::Relaxed)
}

/// How many functions of std the check since [`forget_std_bodies_left`] found the program to use, whose
/// bodies it left to std's unit; `None` for one that went without the unit. Not the number a whole one
/// checks: that has a function for each type it is called with, and only those that code it has seen
/// calls.
pub fn std_bodies_left() -> Option<usize> {
    STD_BODIES_LEFT
        .load(std::sync::atomic::Ordering::Relaxed)
        .checked_sub(1)
}

/// Does the program of the check since [`forget_std_bodies_left`], one by std's unit, use functions of
/// the executor's own modules (velt_common `prebuilt::private`)? A whole check of it loads them all;
/// most programs with `async` code call the prebuilt executor by its hooks alone.
pub fn executor_reached() -> bool {
    EXECUTOR_REACHED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Another check starts ([`std_bodies_left`]).
pub fn forget_std_bodies_left() {
    STD_BODIES_LEFT.store(0, std::sync::atomic::Ordering::Relaxed);
    note_executor_reached(false);
}

/// One more body of std is checked ([`std_bodies`]).
pub(crate) fn note_std_body() {
    STD_BODIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The check by std's unit uses `n` bodies of it ([`std_bodies_left`]).
pub(crate) fn note_std_bodies_left(n: usize) {
    STD_BODIES_LEFT.store(n + 1, std::sync::atomic::Ordering::Relaxed);
}

/// The check by std's unit uses the executor's own modules, or not ([`executor_reached`]).
pub(crate) fn note_executor_reached(yes: bool) {
    EXECUTOR_REACHED.store(yes, std::sync::atomic::Ordering::Relaxed);
}

/// The steps of a pass one after another (for measuring).
pub(crate) struct Laps(Began);

pub(crate) fn laps() -> Laps {
    Laps(now())
}

impl Laps {
    pub(crate) fn at(&mut self, name: &'static str) {
        record(name, self.0.elapsed());
        self.0 = now();
    }
}

/// Start timing the passes of a check on this thread, when `VELT_SEMA_TIMINGS` is set.
pub(crate) fn start() {
    let on = std::env::var_os("VELT_SEMA_TIMINGS").is_some();
    PASSES.with(|p| *p.borrow_mut() = on.then(Vec::new));
}

/// Run `f`, the pass `name`, timing it when timing is on. The check may be told to stop before it
/// (`velt_common::give_up`).
#[track_caller]
pub(crate) fn pass<T>(name: &'static str, f: impl FnOnce() -> T) -> T {
    velt_common::give_up::point();
    if PASSES.with(|p| p.borrow().is_none()) {
        return f();
    }
    let t = now();
    let r = f();
    record(name, t.elapsed());
    r
}

/// When something began: by the clock, or by the instructions run so far (`velt_common::count`).
pub(crate) struct Began(Instant, Option<u64>);

pub(crate) fn now() -> Began {
    Began(Instant::now(), velt_common::count::now())
}

impl Began {
    /// The time since. Where instructions are counted, a million of them is a millisecond.
    pub(crate) fn elapsed(&self) -> Duration {
        match (self.1, velt_common::count::now()) {
            (Some(was), Some(is)) => Duration::from_nanos(is - was),
            _ => self.0.elapsed(),
        }
    }
}

thread_local! {
    /// The time of the bodies checked inside the one being checked ([`own`]).
    static INSIDE: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

/// Run `f` as part of the pass `name`, counting only its own time: not what [`own`] times inside.
pub(crate) fn own<T>(name: &'static str, f: impl FnOnce() -> T) -> T {
    if PASSES.with(|p| p.borrow().is_none()) {
        return f();
    }
    let outer = INSIDE.replace(Duration::ZERO);
    let t = now();
    let r = f();
    let all = t.elapsed();
    record(name, all.saturating_sub(INSIDE.get()));
    INSIDE.set(outer + all);
    r
}

/// Record `d` as the time of the pass `name`, when timing is on.
pub(crate) fn record(name: &'static str, d: Duration) {
    PASSES.with(|p| {
        if let Some(v) = p.borrow_mut().as_mut() {
            v.push((name, d));
        }
    });
}

/// A pass that a reload could have asked of the edited functions alone goes over the whole program,
/// because of `why`.
pub(crate) fn whole_again(why: &str) {
    if PASSES.with(|p| p.borrow().is_some()) {
        eprintln!("velt-sema: over the whole program: {why}");
    }
}

/// The start of the name of an event [`mark`] records.
const MARK: &str = "mark: ";

/// Record that the event `name` (starting with [`MARK`]) happened, when timing is on: the
/// totals show how many times.
pub(crate) fn mark(name: &'static str) {
    debug_assert!(name.starts_with(MARK));
    note_lately(name);
    record(name, Duration::ZERO);
}

/// Print what `text` says as it comes, when timing is on.
pub(crate) fn say(text: impl FnOnce() -> String) {
    if PASSES.with(|p| p.borrow().is_some()) {
        eprintln!("velt-sema: {}", text());
    }
}

/// Print the first error of `diags`, what a check starts over for, when timing is on.
pub(crate) fn started_over_for(diags: &[velt_common::Diagnostic]) {
    if std::env::var_os("VELT_WHY").is_some() {
        for d in diags.iter().filter(|d| d.is_error()) {
            eprintln!(
                "OVER {} {:?} {:?}",
                d.message,
                d.labels
                    .iter()
                    .map(|l| (l.span, l.message.clone()))
                    .collect::<Vec<_>>(),
                d.notes
            );
        }
    }
    if PASSES.with(|p| p.borrow().is_none()) {
        return;
    }
    if let Some(d) = diags.iter().find(|d| d.is_error()) {
        eprintln!("velt-sema: started over for: {}", d.message);
        for l in d.labels.iter().skip(1) {
            eprintln!("velt-sema:   {}", l.message);
        }
    }
}

/// The name of a round for grown throws sets (`sets`), or for views of unions alone.
pub(crate) fn grown_round(sets: bool) -> &'static str {
    match sets {
        true => "round: grown throws sets",
        false => "round: grown union views",
    }
}

/// Print the passes timed since [`start`]: those that took at least a millisecond, in order,
/// then the total of each pass over all rounds, slowest first.
pub(crate) fn finish() {
    let Some(passes) = PASSES.with(|p| p.borrow_mut().take()) else {
        return;
    };
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let mut out = String::from("velt-sema: passes in order (>= 1 ms)\n");
    for (name, d) in passes.iter().filter(|(_, d)| ms(*d) >= 1.0) {
        out.push_str(&format!("velt-sema:   {name:<32} {:>10.1} ms\n", ms(*d)));
    }
    let mut totals: Vec<(&str, Duration, usize)> = Vec::new();
    for &(name, d) in &passes {
        match totals.iter_mut().find(|(n, ..)| *n == name) {
            Some(t) => {
                t.1 += d;
                t.2 += 1;
            }
            None => totals.push((name, d, 1)),
        }
    }
    totals.sort_by_key(|t| std::cmp::Reverse(t.1));
    out.push_str("velt-sema: totals\n");
    let shown = |name: &str, d: Duration| ms(d) >= 1.0 || name.starts_with(MARK);
    for (name, d, n) in totals.iter().filter(|(name, d, _)| shown(name, *d)) {
        out.push_str(&format!(
            "velt-sema:   {name:<32} {:>10.1} ms  x{n}\n",
            ms(*d)
        ));
    }
    eprint!("{out}");
}
