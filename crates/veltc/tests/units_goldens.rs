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
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_RT_DEBUG_ALLOC", "1")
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
        "std/set_algebra_receiver_changes",
        "std/date_subclass_text",
        "lang/spread_class_iterator",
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

/// A program has the globals std loads on demand (`Proxy`, functions with a `this`) that it names
/// (`SourceModule::extra`), and std's code that asks whether it has `Proxy` is checked for it.
#[test]
fn a_program_has_the_globals_it_names() {
    run_by_units(&[
        "lang/any_fn_members",
        "lang/any_to_object_optional",
        "lang/any_generator_return_finally",
        "lang/closure_params_passed_on",
    ]);
}

/// What a program's value can hold is worked out from the subclasses the program has: its own,
/// and std's of the modules it loads.
#[test]
fn a_class_s_subclasses_are_those_the_program_has() {
    run_by_units(&[
        "lang/inspect_cycle_route_generic_subclass_made",
        "lang/rwlock_read_caught_error",
    ]);
}

/// A type std writes out (`IteratorResult<number>`) is not one the program does.
#[test]
fn std_s_types_are_not_the_program_s() {
    run_by_units(&[
        "lang/any_iterator_next_values",
        "lang/any_iterator_concrete_result",
    ]);
}

/// The passes over a unit's bodies run on std's bodies checked again for the program: without
/// the moves of one, an object's rest was freed twice. (The second golden's std unit is loaded
/// from disk, as the first one's check left it.)
#[test]
fn std_s_bodies_checked_again_get_every_pass() {
    run_by_units(&["std/typed_array_species_copy", "lang/any_object_rest_more"]);
}

/// An override of a std class's method that throws, caught where the program calls it (#3776).
#[test]
fn a_std_class_s_override_throws() {
    run_by_units(&["lang/map_override_get_throws"]);
}

/// The errors of each of `goldens` (paths below tests/golden) by units are a whole-program
/// check's, with their notes and in their order.
fn errors_by_units(goldens: &[&str]) {
    let dir = test_dir::TestDir::new();
    for g in goldens {
        let file = root().join("tests/golden").join(g);
        let check = |units: bool| {
            let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
            cmd.arg("check")
                .arg(file.file_name().unwrap())
                .current_dir(file.parent().unwrap())
                .env_remove("VELT_UNITS")
                .env("VELT_BUILD_CACHE", "off");
            if units {
                cmd.env("VELT_UNITS", "2")
                    .env("VELT_UNITS_DISK", dir.path())
                    .env("VELT_UNITS_MAKE", "1");
            }
            let ran = cmd.output().unwrap();
            let err = String::from_utf8_lossy(&ran.stderr).into_owned();
            let lines = err.lines().filter(|l| !l.starts_with("velt-units"));
            (ran.status.code(), lines.collect::<Vec<_>>().join("\n"))
        };
        let whole = check(false);
        assert_ne!(whole.0, Some(0), "{g} has errors");
        assert_eq!(check(true), whole, "{g}");
    }
}

/// The JSON pass reports in source order: which round of its fixed point finds a requirement
/// depends on how the functions are numbered, and std's come first by units.
#[test]
fn the_json_pass_reports_in_source_order() {
    errors_by_units(&["lang/errors/c_pointer_rules/main.velt"]);
}

/// Methods stored in object literals are reported in source order, not the order the bodies
/// were checked in.
#[test]
fn stored_methods_are_reported_in_source_order() {
    errors_by_units(&["lang/errors/iface_method_value_this.velt"]);
}

/// A bad `Record` key is reported with the program's function that brought it in, not std's,
/// whichever the fixed point meets first.
#[test]
fn a_bad_record_key_names_the_program_s_function() {
    errors_by_units(&["lang/errors/record_key_errors.velt"]);
}

/// std's proxy traps keep their error-set variables in its unit (`throws::traps`): a promise
/// and a closure that throw them convert as where the program has no traps.
#[test]
fn std_s_trap_variables_throw_nothing_of_their_own() {
    run_by_units(&[
        "lang/any_function_properties_life",
        "lang/generic_fn_values_forms",
    ]);
}

/// The passes over the conversions that copy an object read the program's code, not std's
/// frozen bodies (#4275).
#[test]
fn the_program_s_conversions_write_nothing_of_std() {
    run_by_units(&[
        "lang/any_view_forms",
        "lang/callback_wider_params",
        "lang/cast_view_write_seen",
        "lang/copy_conversion_view",
    ]);
}
