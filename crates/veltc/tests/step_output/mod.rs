//! The steps of a test that builds and runs programs (`velt run`, zig's clang), each with a limit:
//! one that hangs fails the test saying which step it was, what it had printed and which processes
//! still ran, instead of holding the job until its own limit with nothing said.

use std::process::{Command, Output, Stdio};
use std::time::Duration;

use crate::timed_output::output_within;

/// How long one step may take. A hang guard, not a measure: the slowest known, a build in which zig
/// first makes the C runtime for Windows on arm64, takes 2 to 3 minutes.
const LIMIT: Duration = Duration::from_secs(600);

/// The output of `cmd`, one step of a test, which fails if the step still runs after [`LIMIT`].
pub fn step_output(cmd: &mut Command) -> Output {
    step_within(cmd, LIMIT)
}

/// [`step_output`] with `limit`. Its standard input is empty, as `Command::output`'s is.
pub fn step_within(cmd: &mut Command, limit: Duration) -> Output {
    let (o, killed) = output_within(cmd.stdin(Stdio::null()), limit);
    if killed {
        let words = std::iter::once(cmd.get_program()).chain(cmd.get_args());
        let step: Vec<_> = words.map(|w| w.to_string_lossy()).collect();
        let dir = cmd.get_current_dir().map(|d| d.display().to_string());
        panic!(
            "this step hung: `{}` in {}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            step.join(" "),
            dir.as_deref().unwrap_or("."),
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
    }
    o
}
