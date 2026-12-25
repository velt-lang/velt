//! Where `check_crossing_changes` spends its time (a measuring branch, not for main).
use std::cell::Cell;
use std::time::Instant;

const NAMES: [&str; 8] = [
    "locals reached",
    "views held",
    "bodies copied",
    "new values",
    "dispatch",
    "types that hold",
    "targets of calls",
    "text",
];

thread_local! {
    static PHASE: Cell<usize> = const { Cell::new(0) };
    static SPENT: Cell<[[(u64, u32); 8]; 2]> = const { Cell::new([[(0, 0); 8]; 2]) };
    static IN: Cell<u32> = const { Cell::new(0) };
}

pub(super) fn phase(p: usize) {
    PHASE.set(p);
}

/// Counted once where `i` is within itself.
pub(super) fn timed<T>(i: usize, f: impl FnOnce() -> T) -> T {
    let bit = 1 << i;
    let outer = IN.get();
    if outer & bit != 0 {
        return f();
    }
    IN.set(outer | bit);
    let t = Instant::now();
    let r = f();
    let ns = t.elapsed().as_nanos() as u64;
    IN.set(outer);
    let mut s = SPENT.get();
    let x = &mut s[PHASE.get()][i];
    *x = (x.0 + ns, x.1 + 1);
    SPENT.set(s);
    r
}

pub(super) fn take() -> String {
    let s = SPENT.replace([[(0, 0); 8]; 2]);
    let mut out = String::new();
    for (p, what) in ["asking", "walks for messages"].iter().enumerate() {
        out += &format!("velt-crossing:   {what}:");
        for (n, (ns, k)) in NAMES.iter().zip(s[p]).filter(|x| x.1 .1 > 0) {
            out += &format!(" {n} {:.0} ms x{k};", ns as f64 / 1e6);
        }
        out.push('\n');
    }
    out
}
