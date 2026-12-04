//! The golden harness's checks of a run's `rc stats` report: the leak check and the heap
//! string and block limits a golden asks for on its first lines.

use std::path::Path;

/// The blocks a golden may leave unfreed when it asks for a leak check: 0 for `// check: no
/// leaks`, N for `// check: unfreed blocks at most N` (on one of its first lines).
pub fn leak_allowance(file: &Path) -> Option<u64> {
    let src = std::fs::read_to_string(file).ok()?;
    src.lines().take(10).find_map(|l| match l.trim() {
        "// check: no leaks" => Some(0),
        l => l
            .strip_prefix("// check: unfreed blocks at most ")
            .map(|n| {
                n.trim()
                    .parse()
                    .expect("a number after `unfreed blocks at most`")
            }),
    })
}

/// The N of a `// check: heap strings at most N` line among the golden's first lines.
pub fn heap_string_limit(file: &Path) -> Option<u64> {
    let src = std::fs::read_to_string(file).ok()?;
    let limit = src
        .lines()
        .take(10)
        .find_map(|l| l.trim().strip_prefix("// check: heap strings at most "))?;
    Some(
        limit
            .trim()
            .parse()
            .expect("a number after `heap strings at most`"),
    )
}

/// The N of a `// check: heap blocks at most N` line among the golden's first lines.
pub fn heap_block_limit(file: &Path) -> Option<u64> {
    let src = std::fs::read_to_string(file).ok()?;
    let limit = src
        .lines()
        .take(10)
        .find_map(|l| l.trim().strip_prefix("// check: heap blocks at most "))?;
    Some(
        limit
            .trim()
            .parse()
            .expect("a number after `heap blocks at most`"),
    )
}

/// More heap blocks allocated than `limit` in a `rc stats: ... blocks=A/F` report, or no
/// report.
pub fn too_many_blocks(stderr: &str, limit: u64) -> Option<String> {
    let allocs = stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("rc stats:"))
        .and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("blocks=")))
        .and_then(|b| b.split_once('/'))
        .and_then(|(a, _)| a.parse::<u64>().ok());
    match allocs {
        Some(n) if n <= limit => None,
        Some(n) => Some(format!(
            "{n} heap blocks allocated, at most {limit} expected"
        )),
        None => Some("heap block check: no `rc stats` report on stderr".into()),
    }
}

/// More heap string buffers allocated than `limit` in a `rc stats: ... alloc=N` report, or no
/// report.
pub fn too_many_strings(stderr: &str, limit: u64) -> Option<String> {
    let allocs = stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("rc stats:"))
        .and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("alloc=")))
        .and_then(|n| n.parse::<u64>().ok());
    match allocs {
        Some(n) if n <= limit => None,
        Some(n) => Some(format!(
            "{n} heap strings allocated, at most {limit} expected"
        )),
        None => Some("heap string check: no `rc stats` report on stderr".into()),
    }
}

/// Whether `line` is one an exit writes before the `rc stats` report when the counts it reports
/// are no leak verdict: a program's own `process.exit` (std/prelude/process.velt `processExit`)
/// and an uncaught error's exit with tasks still live (std/lang/hooks/sched_exit.velt `KEPT`).
fn exit_note(line: &str) -> bool {
    line.starts_with("rc stats: ") && line.ends_with(": no leak verdict")
}

/// The leak in a `rc stats: ... alloc=A free=F blocks=A/F` report: more than `allowed` blocks
/// allocated but not freed, a heap string buffer allocated but not freed (strings have no
/// allowance: nothing keeps one on purpose), or no report.
pub fn leaked_blocks(stderr: &str, allowed: u64) -> Option<String> {
    // The program ended itself with `process.exit`, or an uncaught error ended it with tasks
    // live: the frames and tasks live then keep what they hold, as Node runs no cleanup there,
    // and the report says so in place of a verdict (`exit_note`).
    // It is the line just before the report: the same text printed anywhere else is the
    // program's own output.
    let mut last = stderr
        .lines()
        .rev()
        .skip_while(|l| !l.starts_with("rc stats: retain="));
    let Some(report) = last.next() else {
        return Some("leak check: no `rc stats` report on stderr".into());
    };
    if last.next().is_some_and(exit_note) {
        return None;
    }
    let field = |name: &str| report.split_whitespace().find_map(|w| w.strip_prefix(name));
    let unfreed = |a: &str, f: &str| a.parse::<u64>().ok()?.checked_sub(f.parse().ok()?);
    let blocks = match field("blocks=").and_then(|b| b.split_once('/')) {
        Some((a, f)) if unfreed(a, f).is_some_and(|n| n <= allowed) => None,
        Some((a, f)) => Some(format!("leak: {a} blocks allocated, {f} freed")),
        None => Some("leak check: no block counts in the `rc stats` report".into()),
    };
    let strings = match (field("alloc="), field("free=")) {
        (Some(a), Some(f)) if unfreed(a, f) == Some(0) => None,
        (Some(a), Some(f)) => Some(format!("leak: {a} heap strings allocated, {f} freed")),
        _ => Some("leak check: no string counts in the `rc stats` report".into()),
    };
    blocks.or(strings)
}
