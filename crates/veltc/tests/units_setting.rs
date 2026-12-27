//! The values of `VELT_UNITS` (`driver::all_std`): those that turn a check by units off do, a value
//! that is none of its own is refused instead of choosing one, and `always` says so when no unit of
//! std is there to go by.

mod no_window;
mod test_dir;

/// `velt <args>` with `VELT_UNITS=units` and no unit of std on disk: its exit code and what it
/// writes on the standard error.
fn velt(args: &[&str], units: &str) -> (Option<i32>, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), "console.log(1);\n").unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir.path())
        .env("VELT_UNITS", units)
        .env("VELT_UNITS_DISK", dir.path().join("units"))
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_SAY")
        .env_remove("VELT_UNITS_MAKE")
        .env_remove("VELT_STD_SUMMARY_EAGER")
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const NO_UNIT: &str = "velt-units: no std unit on disk for these std sources";

#[test]
fn the_values_that_mean_off_turn_units_off() {
    for off in ["off", "0", "no", "false", ""] {
        // A check by units would say that it finds no unit, as this one does.
        assert_eq!(
            velt(&["check", "main.velt"], off),
            (Some(0), String::new()),
            "{off}"
        );
    }
    let (code, said) = velt(&["check", "main.velt"], "2");
    assert!(code == Some(0) && said.contains(NO_UNIT), "{said}");
}

#[test]
fn a_value_that_is_none_is_refused() {
    for slip in ["on", "yes", "3", "alwyas"] {
        for args in [
            &["check", "main.velt"][..],
            &["build", "main.velt"],
            &["run", "main.velt"],
            &["test"],
            &["dev", "main.velt"],
        ] {
            let (code, said) = velt(args, slip);
            assert_eq!(code, Some(2), "{args:?} {slip}: {said}");
            let refused = format!("`VELT_UNITS` is `{slip}`");
            assert_eq!(said.matches(&refused).count(), 1, "{args:?}: {said}");
            assert!(said.contains("`always`"), "{said}");
        }
    }
    // What another program asks `velt` first still gets its answer.
    assert_eq!(velt(&["--version"], "on"), (Some(0), String::new()));
}

#[test]
fn always_says_that_no_unit_is_on_disk() {
    let (code, said) = velt(&["check", "main.velt"], "always");
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(said.matches(NO_UNIT).count(), 1, "{said}");
    // `auto` leaves it at the whole-program check, without a word.
    assert_eq!(
        velt(&["check", "main.velt"], "auto"),
        (Some(0), String::new())
    );
}
