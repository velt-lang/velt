//! The fixed copies of std, seen in their window (#5322): their pauses make a scan during them
//! likely, not certain, and a run whose scan came before or after the pause prints as it should
//! without having tested anything; in [`super::FOLLOWS`] no scan came during the pauses at all
//! (the server ends with the wait still linked, which wakes no worker 0 since #4540). Each pause
//! on worker 1 (the worker of each program's subject) wakes worker 0, so it scans then, and marks
//! itself in the process static `ENV_OWN` while it lasts; worker 0's scan, reading the
//! references, waits and workers (sched_end.velt `busy`), says so on stderr when it finds the mark
//! ([`SCAN_SEEN`]); the program's end does the same for the last-task copy ([`END_SEEN`]). A
//! copy must print its output in every run and be seen in its window in one run at least.

use super::{patch, ENV_OWN_IMPORT, WRITE_IMPORT};

/// Written by a std copy's scan that found worker 1 in a pause.
pub(super) const SCAN_SEEN: &str = "scan in window\n";

/// Written by the last-task copy's end when it found worker 1 in the pause after the count.
pub(super) const END_SEEN: &str = "end in pause\n";

/// Batches of runs of one copy before it counts as never seen in its window.
const BATCHES: usize = 4;

/// The bit of `ENV_OWN` a pause on worker 1 holds (4, 8 and 16 are the other copies' stages).
const PAUSING: u32 = 32;

/// The bit of `ENV_OWN` set once [`SCAN_SEEN`] is written.
const SEEN: u32 = 64;

/// Appends to the std file `text` the pause [`super::PAUSE`] that marks itself on worker 1, its
/// clock read as `clock`.
pub(super) fn marked_pause(text: &mut String, clock: &str) {
    text.insert_str(
        0,
        &format!(
            "{ENV_OWN_IMPORT}import * as marks from \"./sched_task\";\nimport * as pokes from \"./sched_lead\";\n"
        ),
    );
    text.push_str(&format!(
        "
function pause(ms: u64): void {{
  const marked = marks.exec() === marks.worker(1);
  if (marked) {{
    ENV_OWN.or({PAUSING}, \"acqrel\");
    // Worker 0, woken, scans during the pause: no program has to end a task in it.
    pokes.unpark(marks.worker(0));
  }}
  const until = {clock} + ms * 1000000;
  while ({clock} < until) {{}}
  if (marked) {{
    ENV_OWN.and(~PAUSING, \"acqrel\");
  }}
}}
const PAUSING: u32 = {PAUSING};
"
    ));
}

/// sched_end.velt's copy `end`: worker 0's scan writes [`SCAN_SEEN`] (once) when it begins to
/// read while worker 1 is in a pause.
pub(super) fn marked_scan(end: &mut String) {
    end.insert_str(0, &format!("{ENV_OWN_IMPORT}{WRITE_IMPORT}"));
    let held = "    dbg.handlePause(dbg.END_WINDOW);\n";
    patch(end, held, &format!("    scanSeen(self);\n{held}"));
    end.push_str(&format!(
        "
function scanSeen(self: usize): void {{
  const own = ENV_OWN.load(\"acquire\");
  if (self === t.worker(0) && (own & {PAUSING}) !== 0 && (own & {SEEN}) === 0) {{
    ENV_OWN.or({SEEN}, \"acqrel\");
    processWrite(2, \"{}\\n\");
  }}
}}
",
        SCAN_SEEN.trim_end()
    ));
}

/// heap_check.velt's copy `end` (its `ENV_OWN` imported): the program's end, as it freezes the
/// block counts, writes [`END_SEEN`] when worker 1 is in a pause.
pub(super) fn marked_end(end: &mut String) {
    end.insert_str(0, WRITE_IMPORT);
    let frozen = "    q.freeze(s);\n";
    patch(
        end,
        frozen,
        &format!(
            "{frozen}    if ((ENV_OWN.load(\"acquire\") & {PAUSING}) !== 0) {{\n      processWrite(2, \"{}\\n\");\n    }}\n",
            END_SEEN.trim_end()
        ),
    );
}

/// Judges a fixed copy's runs, `batch` giving a batch of them: one at least wrote `mark`
/// ([`until_seen`]), and each prints `want` once `mark` is taken out.
pub(super) fn judge(what: &str, mark: &str, want: &str, batch: impl FnMut() -> Vec<String>) {
    let mut runs = vec![];
    until_seen(what, mark, &mut runs, batch);
    for (i, run) in runs.iter().enumerate() {
        assert_eq!(run.replacen(mark, "", 1), want, "{what}, run {}", i + 1);
    }
}

/// Adds batches of runs (`batch`) to `runs` until one of them wrote `mark`, up to [`BATCHES`] in
/// all; fails when none did, except under a repeat's load (`VELT_UNDER_LOAD`), where a copy never
/// seen in its window is reported, as std_scheduler_rescue.rs `sleeper_rounds` does.
pub(super) fn until_seen(
    what: &str,
    mark: &str,
    runs: &mut Vec<String>,
    mut batch: impl FnMut() -> Vec<String>,
) {
    for _ in 0..BATCHES {
        if runs.iter().any(|r| r.contains(mark)) {
            return;
        }
        runs.extend(batch());
    }
    if runs.iter().any(|r| r.contains(mark)) {
        return;
    }
    let n = runs.len();
    if std::env::var_os("VELT_UNDER_LOAD").is_some() {
        eprintln!("{what}: skipped, no run of {n} in its window under repeat's load");
        return;
    }
    panic!("{what}: no run of {n} was seen in its window ({mark:?} never written): {runs:#?}");
}
