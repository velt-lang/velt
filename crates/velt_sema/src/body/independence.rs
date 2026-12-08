//! `VELT_SEMA_BODY_STATS=1`: how the bodies the checker checks would fall into waves, if each
//! body were checked on a thread of its own against a frozen view of the declarations and of the
//! bodies checked in earlier waves (#2943, "a parallel front end", step 2). Counting only:
//! nothing the check does or gives changes. The report goes to stderr at the end of the bodies'
//! check.
//!
//! Every body is counted with its own time (the bodies checked inside it are theirs, not its)
//! and its wave: 0 when its check needed no other definition's check, else one more than the
//! highest wave of what it needed. Needing a module constant's initializer or a std module
//! added mid-check counts as needing a wave-0 definition; the module's bodies count on their
//! own. A body checked again (recursion, literal locals) is one body.
//!
//! Not counted against a body: interning types and making definitions of its own (closures,
//! shapes), which a body's own overlay would hold, and reading bodies checked before it.

use std::cell::RefCell;
use std::time::{Duration, Instant};

thread_local! {
    static STATS: RefCell<Stats> = RefCell::default();
}

/// One body being checked.
struct Frame {
    started: Instant,
    /// The time of the bodies checked inside it.
    nested: Duration,
    /// The highest wave of what it needed; `None` when it needed nothing.
    needs: Option<usize>,
}

#[derive(Default)]
struct Stats {
    frames: Vec<Frame>,
    /// Per wave: the bodies and their own time.
    waves: Vec<(u32, Duration)>,
}

/// Whether the counts are kept (`VELT_SEMA_BODY_STATS`).
fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_SEMA_BODY_STATS").is_some())
}

fn update(f: impl FnOnce(&mut Stats)) {
    if on() {
        STATS.with(|s| f(&mut s.borrow_mut()));
    }
}

/// The body being checked needed something of wave `wave`.
fn needs(s: &mut Stats, wave: usize) {
    if let Some(top) = s.frames.last_mut() {
        top.needs = Some(top.needs.map_or(wave, |w| w.max(wave)));
    }
}

/// A body's check begins.
pub(super) fn body_started() {
    update(|s| {
        s.frames.push(Frame {
            started: Instant::now(),
            nested: Duration::ZERO,
            needs: None,
        });
    });
}

/// A body's check ends.
pub(super) fn body_done() {
    update(|s| {
        let Some(f) = s.frames.pop() else { return };
        let took = f.started.elapsed();
        let own = took.saturating_sub(f.nested);
        let wave = f.needs.map_or(0, |w| w + 1);
        if s.waves.len() <= wave {
            s.waves.resize(wave + 1, (0, Duration::ZERO));
        }
        s.waves[wave].0 += 1;
        s.waves[wave].1 += own;
        if let Some(parent) = s.frames.last_mut() {
            parent.nested += took;
        }
        needs(s, wave);
    });
}

/// The body being checked needed a module constant's initializer or a std module added
/// mid-check.
pub(crate) fn needed_outside() {
    update(|s| needs(s, 0));
}

/// Print the counts (stderr) and start again.
pub(super) fn report() {
    if !on() {
        return;
    }
    let s = STATS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let all = ms(s.waves.iter().map(|w| w.1).sum()).max(f64::MIN_POSITIVE);
    let waves: Vec<String> = (s.waves.iter().enumerate())
        .map(|(i, (n, d))| format!("{i}: {n} ({:.1} ms, {:.0}%)", ms(*d), 100.0 * ms(*d) / all))
        .collect();
    eprintln!(
        "velt-sema: bodies by wave (own time): {}; {:.1} ms in all",
        waves.join(", "),
        all
    );
}
