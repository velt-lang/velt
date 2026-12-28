//! A body that asked something of the whole program before the answer was known is checked again in
//! the same round (velt_sema `asked_facts`), where the whole program was checked once more: one
//! round fewer, and the same program. Whole and by std's unit.

mod no_window;

use std::path::Path;

/// Goldens whose only reason for another round is a body that asked too early.
const ONE_ROUND: &[&str] = &[
    // Whether the program makes a view of a union (`union_views`).
    "lang/union_view_class.velt",
    "lang/union_view_forms.velt",
    "lang/union_view_generic.velt",
    "lang/union_view_literal_stale_panics.velt",
    "lang/union_view_same_object.velt",
    "lang/union_view_stale_panics.velt",
    "lang/union_view_whole.velt",
];

/// Those where that takes another round after all: a body checked again throws something else and
/// another one had read its errors, or the question comes from outside the bodies.
const FALLS_BACK: &[&str] = &[
    "lang/union_view_literal.velt",
    "lang/union_view_literal_annotated.velt",
];

/// The VIR of golden `name`, and how many rounds its check took: `round` as before, by
/// `VELT_ASKED_ROUND=1`; `units`: `VELT_UNITS`.
fn built(name: &str, round: bool, units: &str) -> (String, usize) {
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--emit=vir", name])
        .current_dir(goldens)
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS", units)
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_ASKED_ROUND");
    if round {
        cmd.env("VELT_ASKED_ROUND", "1");
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{name}: {said}");
    let starts = |l: &&str| l.starts_with("velt-sema: round ") && l.contains(" starts: ");
    let rounds = said.lines().filter(starts).count();
    (String::from_utf8_lossy(&out.stdout).into_owned(), rounds)
}

/// [`ONE_ROUND`], each way of `units`.
fn one_round_and_the_same_program(units: &str) {
    for name in ONE_ROUND {
        let (now, rounds) = built(name, false, units);
        let (before, more) = built(name, true, units);
        assert_eq!((rounds, more), (1, 2), "{name}, VELT_UNITS={units}");
        assert!(now == before, "{name}, VELT_UNITS={units}: other VIR");
    }
}

#[test]
fn what_cannot_be_checked_again_alone_takes_a_round() {
    for name in FALLS_BACK {
        let (now, rounds) = built(name, false, "off");
        let (before, _) = built(name, true, "off");
        assert!(rounds > 1, "{name}: {rounds} rounds");
        assert!(now == before, "{name}: other VIR");
    }
}

#[test]
fn whole() {
    one_round_and_the_same_program("off");
}

#[test]
fn by_the_unit() {
    one_round_and_the_same_program("always");
}

/// Errors, in the order they are reported, of golden `union_view_whole` with one in a body that asks too
/// early and one in a body after it that doesn't, and how many rounds the check took.
fn errors(dir: &Path, round: bool) -> (Vec<String>, usize) {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "errors.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_ASKED_ROUND");
    if round {
        cmd.env("VELT_ASKED_ROUND", "1");
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let errors = said.lines().filter(|l| l.contains(": error: "));
    let starts = |l: &&str| l.starts_with("velt-sema: round ") && l.contains(" starts: ");
    let rounds = said.lines().filter(starts).count();
    (errors.map(str::to_string).collect(), rounds)
}

#[test]
fn errors_are_in_the_order_of_a_whole_round() {
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang/union_view_whole.velt");
    let source = std::fs::read_to_string(golden).unwrap();
    let asks = "function desc(s: State<number>): string {\n";
    let after = "const m = new Machine<number>();\n";
    assert!(source.contains(asks) && source.contains(after));
    let source = source
        .replace(asks, &format!("{asks}  const x: string = 1;\n"))
        .replace(
            after,
            &format!("function plain(): void {{\n  const y: number = false;\n  console.log(y);\n}}\n{after}plain();\n"),
        );
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("errors.velt"), source).unwrap();
    let (now, rounds) = errors(dir.path(), false);
    let (before, more) = errors(dir.path(), true);
    assert_eq!(now.len(), 2, "{now:?}");
    assert_eq!(now, before);
    assert!(rounds < more, "{rounds} rounds, {more} before");
}
