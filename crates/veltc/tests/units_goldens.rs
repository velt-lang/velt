//! A run by units with std a unit of its own (`VELT_UNITS=2`) prints what a whole-program run
//! does: one golden for each way std's unit, checked before any program is known, could decide
//! something that is the program's (velt_sema `units`, #2943). The nightly's `golden-units` runs
//! every golden this way; these guard the causes on pull requests.

mod no_window;
mod test_dir;

/// The repository.
fn root() -> std::path::PathBuf {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    crates.and_then(|c| c.parent()).unwrap().to_path_buf()
}

/// Runs each of `goldens` (paths below tests/golden, without `.velt`) by units, std's unit kept
/// on disk between them, and compares its output and exit status with the golden's.
fn run_by_units(goldens: &[&str]) {
    let dir = test_dir::TestDir::new();
    let mut failed = String::new();
    for g in goldens {
        let path = root().join("tests/golden").join(g);
        let read = |ext: &str| std::fs::read_to_string(path.with_extension(ext)).ok();
        let ran = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("run")
            .arg(path.with_extension("velt"))
            .current_dir(root())
            .stdin(std::process::Stdio::null())
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", dir.path())
            .env("VELT_BUILD_CACHE", "off")
            .env_remove("VELT_UNITS_FREEZE")
            .env_remove("VELT_STD_SUMMARY_EAGER")
            .output()
            .unwrap();
        let code = read("code").map_or(0, |c| c.trim().parse::<i32>().unwrap());
        let out = String::from_utf8_lossy(&ran.stdout).replace('\r', "");
        let want = read("out").unwrap_or_default().replace('\r', "");
        if out != want || ran.status.code() != Some(code) {
            failed += &format!(
                "{g}: {}\n--- stdout ---\n{out}--- stderr ---\n{}\n",
                ran.status,
                String::from_utf8_lossy(&ran.stderr)
            );
        }
        // Nothing is said of writes to std's frozen unit: there are none (#4275).
        let err = String::from_utf8_lossy(&ran.stderr).into_owned();
        if err.contains("writes to frozen definitions") {
            failed += &format!("{g}: writes std's frozen unit:\n{err}\n");
        }
    }
    assert!(failed.is_empty(), "{failed}");
}

/// std's bodies that dispatch over the program's classes are checked again with them, and throw
/// what those do (`units::glue`, `throws::std_callers`).
#[test]
fn std_dispatches_over_the_program_s_classes() {
    run_by_units(&[
        "lang/class_object_print",
        "lang/any_to_primitive",
        "std/species_copy_classes",
        "std/regex_subclass_exec_throws",
    ]);
}

/// Calls through `any` that std makes for the program throw what the program's do.
#[test]
fn std_s_calls_through_any_throw_the_program_s_errors() {
    run_by_units(&[
        "lang/any_call_caught_this_fn_calls",
        "lang/any_call_caught_sort_method",
        "lang/format_slot_throws_bound",
        "lang/proxy_getter_brand_receiver",
    ]);
}

/// What std's own code reads of an `any` gives a program no member slots unless it has that
/// code, whose absence a conversion's shape check tells.
#[test]
fn std_s_member_reads_are_not_the_program_s() {
    run_by_units(&[
        "lang/iface_any_args_write_check",
        "lang/any_to_union_object_member_panics",
    ]);
}

/// The program's declarations are collected as in a whole-program check.
#[test]
fn the_program_s_declarations_are_collected_as_its_own() {
    run_by_units(&[
        "lang/default_export_of_import",
        "lang/union_view_assigned",
        "lang/iface_nested_writes",
    ]);
}

/// std's classes of modules the program doesn't load have no values, and no code.
#[test]
fn std_s_unloaded_classes_are_no_subclasses() {
    run_by_units(&[
        "lang/catch_type_error_paths",
        "lang/async_override_default_throws",
    ]);
}
