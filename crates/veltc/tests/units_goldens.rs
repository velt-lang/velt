//! A run by units with std a unit of its own (`VELT_UNITS=2`) prints what a whole-program run
//! does: one golden for each way std's unit, checked before any program is known, could decide
//! something that is the program's (velt_sema `units`, #2943). The nightly's `golden-units` runs
//! every golden this way; these guard the causes on pull requests.

mod no_window;
mod test_dir;

use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// How long one `velt` run here may take, and (on Linux) how much memory it may hold: a check
/// whose rounds never end grows by hundreds of megabytes a second, and one took the memory of
/// the CI runner it ran on (#4710). The goldens here take a few seconds and under 1 GB.
const LIMIT: Duration = Duration::from_secs(300);
const LIMIT_RSS_MB: u64 = 4096;

trait Bounded {
    /// The command's output, as `output()` gives it; it is stopped, failing the test, past
    /// [`LIMIT`] or [`LIMIT_RSS_MB`].
    fn bounded(&mut self, what: &str) -> Output;
}

impl Bounded for Command {
    fn bounded(&mut self, what: &str) -> Output {
        use std::io::Read;
        let mut child = (self.stdout(Stdio::piped()).stderr(Stdio::piped()))
            .spawn()
            .unwrap();
        let drain = |mut r: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut b = vec![];
                r.read_to_end(&mut b).map(|_| b).unwrap_or_default()
            })
        };
        let out = drain(Box::new(child.stdout.take().unwrap()));
        let err = drain(Box::new(child.stderr.take().unwrap()));
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            let rss = rss_mb(child.id());
            if start.elapsed() > LIMIT || rss.is_some_and(|mb| mb > LIMIT_RSS_MB) {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "{what}: stopped after {:.1} s holding {} MB",
                    start.elapsed().as_secs_f64(),
                    rss.unwrap_or(0)
                );
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        let (stdout, stderr) = (out.join().unwrap(), err.join().unwrap());
        Output {
            status,
            stdout,
            stderr,
        }
    }
}

/// The resident memory of process `pid` in MB: Linux's `/proc`, `ps` on the other Unixes, none
/// on Windows.
fn rss_mb(pid: u32) -> Option<u64> {
    let kb = match std::fs::read_to_string(format!("/proc/{pid}/status")) {
        Ok(status) => {
            let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
            line.split_whitespace().nth(1)?.to_owned()
        }
        Err(_) if cfg!(unix) => {
            let ps = Command::new("ps")
                .args(["-o", "rss=", "-p", &pid.to_string()])
                .output()
                .ok()?;
            String::from_utf8_lossy(&ps.stdout).trim().to_owned()
        }
        Err(_) => return None,
    };
    Some(kb.parse::<u64>().ok()? / 1024)
}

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
            .env("VELT_DEBUG_ALLOC", "1")
            .env_remove("VELT_UNITS_FREEZE")
            .env_remove("VELT_STD_SUMMARY_EAGER")
            .bounded(g);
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
            let ran = cmd.bounded(g);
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

/// A std body checked again for the program makes its closures again in their definitions, under
/// their names: new ones left the earlier ones behind, of the program's unit but made by no body,
/// and the local-async check took a stream's `pull` that changes what it captured as stored where
/// another task may run it.
#[test]
fn std_s_bodies_checked_again_make_their_closures_once() {
    run_by_units(&["std/streams_order_async_pull"]);
}

/// `velt run` of `src` by units (std's unit kept in `disk`) or as a whole program: its stdout.
fn run_src(src: &str, units: Option<&std::path::Path>) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "main.velt"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::null())
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    if let Some(disk) = units {
        cmd.env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", disk)
            .env("VELT_UNITS_MAKE", "1");
    }
    let ran = cmd.bounded("main.velt");
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "units={}: {err}", units.is_some());
    String::from_utf8_lossy(&ran.stdout).replace('\r', "")
}

/// A field's object read through an interface's getter (`r.mid.leaf`), compared with another
/// read of it whose getter runs after the first is held, is one object: the hold shares it
/// rather than copying it (velt_vir `expr_held_compared`), by units as in a whole-program run.
/// A whole-program build counted the object's type for glue it builds besides, and so answered
/// `true`; by units it held a copy and answered `false` (#5063).
#[test]
fn an_object_held_for_a_comparison_by_identity_is_the_object() {
    run_by_units(&["lang/any_object_iface_part_write_view"]);
    let src = "interface Leaf {\n  n: number;\n}\n\ninterface Mid {\n  tag: string;\n  leaf: Leaf;\n}\n\ninterface Root {\n  mid: Mid;\n  go(): void;\n}\n\nfunction main(): void {\n  const lit = { mid: { tag: \"m\", leaf: { n: 1 } }, go: () => {} };\n  const r = lit as unknown as Root;\n  r.mid.leaf.n = 7;\n  console.log(r.mid === r.mid, r.mid.leaf === r.mid.leaf);\n  console.log(lit.mid.leaf.n);\n}\n";
    // `Object.is` holds its first operand too.
    let is = src.replace(
        "r.mid.leaf === r.mid.leaf",
        "Object.is(r.mid.leaf, r.mid.leaf)",
    );
    let disk = test_dir::TestDir::new();
    for src in [src.to_string(), is] {
        // Node 22 prints this.
        let want = "true true\n7\n";
        assert_eq!(run_src(&src, None), want, "whole program:\n{src}");
        assert_eq!(run_src(&src, Some(disk.path())), want, "by units:\n{src}");
    }
}
