//! The golden harness's checks of a run's stderr: a report of std's checking allocator, and of the
//! `rc stats` report the leak check and the heap string and block limits a golden asks for on its
//! first lines.

use std::path::Path;

/// How many of a golden's lines the harness reads its `// check:` lines on.
pub const FIRST_LINES: usize = 10;

/// The `// check:` lines of a golden's source that no check reads, with what is wrong: one past the
/// first lines, or one that asks for nothing known. Such a line looks like a check and is none.
pub fn unread_checks(src: &str) -> Vec<String> {
    (src.lines().enumerate())
        .filter_map(|(i, l)| {
            let l = l.trim();
            let comment = l.strip_prefix("//")?.trim_start();
            comment.to_ascii_lowercase().strip_prefix("check:")?;
            let why = if !known_check(l) {
                "is no check the harness knows (tests/golden.rs lists them)"
            } else if i >= FIRST_LINES {
                "is not read: move it to the first 10 lines"
            } else {
                return None;
            };
            Some(format!("line {}, `{l}`, {why}", i + 1))
        })
        .collect()
}

/// Whether `line` is a `// check:` line as the harness reads it.
fn known_check(line: &str) -> bool {
    let number = |n: &str| n.trim().parse::<u64>().is_ok();
    let vars = |v: &str| {
        let mut all = v.split_whitespace().peekable();
        all.peek().is_some() && all.all(|kv| kv.split_once('=').is_some_and(|(n, _)| !n.is_empty()))
    };
    let Some(asked) = line.strip_prefix("// check: ") else {
        return false;
    };
    asked == "no leaks"
        || (asked.strip_prefix("unfreed blocks at most ")).is_some_and(number)
        || (asked.strip_prefix("heap blocks at most ")).is_some_and(number)
        || (asked.strip_prefix("also with ")).is_some_and(vars)
        || (asked.strip_prefix("only with ")).is_some_and(vars)
}

#[test]
fn a_check_line_that_is_not_read_is_reported() {
    let read = [
        "// check: no leaks",
        "// check: heap blocks at most 5",
        "// check: also with A=1 B=2",
        "// check: only with A=1",
        "// check: unfreed blocks at most 12",
        "// checked elsewhere",
    ];
    assert_eq!(unread_checks(&read.join("\n")), Vec::<String>::new());
    assert_eq!(unread_checks(&read.join("\r\n")), Vec::<String>::new());
    let at = |lines: usize| format!("{}// check: no leaks", "//\n".repeat(lines));
    assert_eq!(unread_checks(&at(FIRST_LINES - 1)).len(), 0);
    let late = unread_checks(&at(FIRST_LINES));
    assert!(
        late[0].starts_with("line 11, `// check: no leaks`, is not read"),
        "{late:?}"
    );
    for unknown in [
        "// check: no leak",
        "// check: no leaks of any kind",
        "// check:no leaks",
        "//check: no leaks",
        "// Check: no leaks",
        "// check: heap blocks at most few",
        "// check: also with",
        "// check: only with VELT_THREADS",
    ] {
        assert_eq!(unread_checks(unknown).len(), 1, "{unknown}");
    }
}

/// The blocks a golden may leave unfreed when it asks for a leak check: 0 for `// check: no
/// leaks`, N for `// check: unfreed blocks at most N` (on one of its first lines).
pub fn leak_allowance(file: &Path) -> Option<u64> {
    let src = std::fs::read_to_string(file).ok()?;
    src.lines().take(FIRST_LINES).find_map(|l| match l.trim() {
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

/// The N of a `// check: heap blocks at most N` line among the golden's first lines.
pub fn heap_block_limit(file: &Path) -> Option<u64> {
    let src = std::fs::read_to_string(file).ok()?;
    let limit = src
        .lines()
        .take(FIRST_LINES)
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

/// Whether `line` is one an exit writes before the `rc stats` report when the counts it reports
/// are no leak verdict: a program's own `process.exit` (std/prelude/process.velt `processExit`)
/// and an uncaught error's exit with tasks still live (std/lang/hooks/sched_exit.velt `KEPT`).
fn exit_note(line: &str) -> bool {
    line.starts_with("rc stats: ") && line.ends_with(": no leak verdict")
}

/// The leak in a `rc stats: ... alloc=A free=F blocks=A/F` report: more than `allowed` blocks and
/// heap string buffers together allocated but not freed, or more freed than allocated (a free of
/// something nobody counted), or no report. The two counts balance only together, as std frees
/// buffers the runtime made (`rc_stats.rs`).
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
    if field("alloc=").is_none() || field("free=").is_none() {
        return Some("leak check: no string counts in the `rc stats` report".into());
    }
    match crate::rc_stats::balance(report) {
        Some((a, f)) if a.checked_sub(f).is_some_and(|n| n <= allowed) => None,
        Some((a, f)) => Some(format!(
            "leak: {a} blocks and heap strings allocated, {f} freed"
        )),
        None => Some("leak check: no block counts in the `rc stats` report".into()),
    }
}

/// A report of std's checking allocator (std/lang/hooks/heap_check_report.velt) on `stderr`: a
/// double free, a write after free, a use after free or a buffer overrun, each a release too many
/// or a freed block still in use (#662). It aborts the program, but a run fails on the report
/// itself, whatever the exit code, so that a golden expecting an exit code other than 0 can't
/// pass with one.
pub fn alloc_report(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .find(|l| l.starts_with("velt debug-alloc: "))
        .map(|l| format!("checking allocator: {l}"))
}

/// Compare the complete diagnostics, including names, labels and notes. The .err file checks
/// only selected lines of a build. A check can have fewer std bodies than a build.
pub fn compare_check(
    velt: &str,
    file: &Path,
    rel: &str,
    work: &Path,
    built: &str,
) -> Option<String> {
    let path = rel.replace('\\', "/");
    let path = path.strip_prefix("tests/golden/")?;
    let always = matches!(
        path,
        "lang/errors/closure_by_any_of_sent_object.velt" | "std/isolate_callbacks_in_any.velt"
    );
    let all = path.starts_with("lang/errors/") && std::env::var_os("VELT_GOLDEN_CHECK").is_some();
    if !always && !all {
        return None;
    }
    let out = crate::no_window::command(velt)
        .arg("check")
        .arg(file)
        .current_dir(work)
        .output()
        .unwrap();
    let checked = crate::norm(&String::from_utf8_lossy(&out.stderr));
    // #5139: these errors first appear while lowering, which a check doesn't do.
    if out.status.success()
        && matches!(
            path.trim_start_matches("lang/errors/"),
            "define_property_any_cast_lacks_other.velt"
                | "generic_fn_value_compared.velt"
                | "lock_hidden_param_any.velt"
                | "lock_shared_by_value.velt"
                | "lock_shared_by_value_generic.velt"
                | "mutex_with_generic_resource_from_caller.velt"
                | "object_is_frozen_generic_refused.velt"
                | "spread_type_param_instance.velt"
                | "type_too_large.velt"
                | "undefined_lowering.velt"
        )
    {
        return None;
    }
    // A check accepts a module without main. Two modules with duplicate exports also
    // have later errors that a build doesn't reach.
    let errors = |s: &str| {
        s.lines()
            .filter(|l| !l.starts_with("velt-units: "))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .split("\n\n")
            .filter(|e| !e.contains("error: `main` function not found in the root module"))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let (a, b) = (errors(&checked), errors(built));
    let more = matches!(
        path,
        "lang/errors/default_type_beside_expression.velt"
            | "lang/errors/export_star_as_default_twice.velt"
    );
    if out.status.code() == Some(1) && (a == b || more && a.starts_with(&format!("{b}\n\n"))) {
        return None;
    }
    Some(format!(
        "{rel}: check and build differ\n--- check ---\n{checked}\n--- build ---\n{built}"
    ))
}
