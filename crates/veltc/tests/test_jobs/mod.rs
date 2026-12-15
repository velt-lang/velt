//! `VELT_TEST_JOBS=<n>`: the most workers each `velt test` that `veltc`'s tests start may run at
//! once (its `--jobs <n>`, #4924). Several test binaries running together (nextest's threads) then
//! don't each start one worker per core. Unset, or not a positive number: `velt test` chooses, one
//! worker per core, as before.

use std::process::Command;

/// Adds `--jobs <n>` to `command`, a `velt test`, when `VELT_TEST_JOBS` holds a positive number.
pub fn cap(command: &mut Command) {
    cap_with(command, std::env::var("VELT_TEST_JOBS").ok().as_deref());
}

/// [`cap`] with `value` as the variable's value.
fn cap_with(command: &mut Command, value: Option<&str>) {
    let jobs = value.and_then(|v| v.trim().parse::<usize>().ok());
    if let Some(n) = jobs.filter(|&n| n > 0) {
        command.arg("--jobs").arg(n.to_string());
    }
}

#[test]
fn the_variable_s_value_reaches_the_command_as_jobs() {
    let args = |value: Option<&str>| {
        let mut command = Command::new("velt");
        command.arg("test");
        cap_with(&mut command, value);
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        args
    };
    assert_eq!(args(Some("3")), ["test", "--jobs", "3"]);
    assert_eq!(args(Some(" 2 ")), ["test", "--jobs", "2"]);
    assert_eq!(args(None), ["test"]);
    assert_eq!(args(Some("0")), ["test"]);
    assert_eq!(args(Some("many")), ["test"]);
}
