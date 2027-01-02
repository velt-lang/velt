//! A run by units with std a unit of its own (`VELT_UNITS=2`) prints what a whole-program run
//! does: one golden for each way std's unit, checked before any program is known, could decide
//! something that is the program's (velt_sema `units`, #2943). The nightly's `golden-units` runs
//! every golden this way; these guard the causes on pull requests.

mod no_window;
mod test_dir;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// How long one `velt` run here may take, and (on Linux) how much memory it may hold: a check
/// whose rounds never end grows by hundreds of megabytes a second, and one took the memory of
/// the CI runner it ran on (#4710). The goldens here take a few seconds and under 1 GB.
const LIMIT: Duration = Duration::from_secs(300);
const LIMIT_RSS_MB: u64 = 4096;

/// [`LIMIT`], three times as long in a run of `cargo xtask repeat`, which loads the machine on
/// purpose (`VELT_UNDER_LOAD`): one golden there passed 300 s with 8 copies of this file at once
/// beside a spinning thread per core (#5176). The memory limit stays.
fn limit() -> Duration {
    match std::env::var_os("VELT_UNDER_LOAD") {
        Some(_) => LIMIT * 3,
        None => LIMIT,
    }
}

trait Bounded {
    /// The command's output, as `output()` gives it; it is stopped, failing the test, past
    /// [`limit`] or [`LIMIT_RSS_MB`].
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
            if start.elapsed() > limit() || rss.is_some_and(|mb| mb > LIMIT_RSS_MB) {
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
fn root() -> PathBuf {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    crates.and_then(|c| c.parent()).unwrap().to_path_buf()
}

/// `velt run` of `file` with `VELT_UNITS=<mode>`, std's units kept in `disk` between the runs.
fn velt_run(file: &Path, mode: &str, disk: &Path) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("run")
        .arg(file)
        .current_dir(root())
        .stdin(Stdio::null())
        .env("VELT_UNITS", mode)
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_DEBUG_ALLOC", "1")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER")
        .bounded(&file.display().to_string())
}

/// Runs each of `goldens` (paths below tests/golden, without `.velt`) by units, std's unit kept
/// on disk between them, and compares its output and exit status with the golden's.
fn run_by_units(goldens: &[&str]) {
    run_by_units_in("2", goldens);
}

/// [`run_by_units`] in the mode `VELT_UNITS` gives: `"2"` with std a unit of its own, `"1"` with
/// std and the program checked in one context.
fn run_by_units_in(mode: &str, goldens: &[&str]) {
    let dir = test_dir::TestDir::new();
    let mut failed = String::new();
    for g in goldens {
        let path = root().join("tests/golden").join(g);
        let read = |ext: &str| std::fs::read_to_string(path.with_extension(ext)).ok();
        let ran = velt_run(&path.with_extension("velt"), mode, dir.path());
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

/// `Proxy`, declared before the program's classes and not after them, is no class a proxy's
/// `constructor` or `Object.prototype.toString` finds before its target's.
#[test]
fn a_proxy_has_its_target_s_class() {
    run_by_units(&[
        "lang/any_proxy_target_class",
        "lang/any_class_without_proxy",
        "lang/any_proxy_tag",
        "lang/any_proxy_text_traps",
    ]);
}

/// `Proxy`'s own bodies ask whether a value may be a typed proxy, which only a program makes
/// (`Question::TypedProxies`): a descriptor that is one is read by its traps.
#[test]
fn a_typed_proxy_answers_std_by_its_traps() {
    run_by_units(&["lang/proxy_descriptor_typed_traps"]);
}

/// A std body with a `catch` that only the program's generated code reaches (`ownToJSON` of
/// `JSON.stringify`) asks what the functions it calls throw for the program (`glue::before_throws`).
#[test]
fn a_catch_generated_code_reaches_has_the_program_s_errors() {
    run_by_units(&["lang/proxy_throws_reason_one"]);
}

/// A function `toJSON` of an object's own, which the walk of the program's code finds, is called.
#[test]
fn an_object_s_own_to_json_is_called() {
    run_by_units(&[
        "lang/json_own_tojson",
        "lang/json_own_tojson_getter",
        "lang/json_own_tojson_throws",
    ]);
}

/// std's calls through an interface the program implements reject with what the program's
/// implementations throw: a `Promise<T, E>` std's unit typed without those is typed again.
#[test]
fn std_s_promises_reject_with_the_program_s_errors() {
    run_by_units(&["std/net_tls_transport_error"]);
}

/// The functions a program may hold as `any` are its own and those of the std code it has: one of
/// another std module that takes more parameters refuses no conversion of the program's
/// (`fn_hiding::boxed_fns`).
#[test]
fn std_s_functions_held_as_any_refuse_no_conversion() {
    run_by_units(&[
        "lang/fewer_param_hiding_any",
        "lang/fewer_param_hiding_dynamic",
        "lang/generic_fn_values_casts",
        "lang/hidden_args_paths",
        "std/or_any_typed_uses",
    ]);
}

/// A function of std that hides a parameter, which the program doesn't reach, hides none in it: the
/// program's closure passed where a type lists more parameters is no dynamic value.
#[test]
fn std_s_hidden_parameters_are_not_the_program_s() {
    run_by_units(&["std/closure_beside_rest_branch"]);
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

/// The keys the program's `Object.defineProperty` calls hide are the program's: std's own check,
/// which asks for them first, knows none, and its answer is not kept for the program.
#[test]
fn the_program_s_define_property_brands_hide_their_keys() {
    let brands = [
        "std/define_property_brands",
        "std/define_property_brand_params",
        "std/define_property_redefine",
        "std/define_property_in_place",
        "std/object_assign_brands",
    ];
    run_by_units(&brands);
    run_by_units_in("1", &brands[..1]);
}

/// std's JSON writer of a proxy, which a build by units has in every program that writes an `any`
/// as JSON, holds the proxy it is given as `any`: that makes no proxy, so a program without one
/// converts its values from `any` as a whole-program build does.
#[test]
fn std_s_proxy_json_writer_makes_no_program_have_proxies() {
    run_by_units(&[
        "lang/any_cast_failed_caught_literal_members",
        "lang/any_object_extra_keys_fn_source",
        "lang/any_object_extra_keys_async",
    ]);
}

/// A check in one context answers what depends on the std code a program has from lazy std's live
/// walk, as the app's stage of a check by units does (`lazy_std::program_walk`, #5128): std code
/// the program never reaches makes no closure of its own stay on its task (a closure that may be
/// made an `any`, one stored in an `IteratorHelper`), no `with` callback use module state, and no
/// `any` a `Weak`.
#[test]
fn a_check_in_one_context_asks_only_the_std_code_the_program_has() {
    run_by_units_in(
        "1",
        &[
            "lang/async_closure_generic_subclass",
            "lang/channel_mutex_result_subclass_as_base",
            "std/json_stringify_view_subclass",
            "std/record_getter_http_client",
            "std/record_getter_http_client_no_watch",
        ],
    );
}

/// A check in one context infers std's error types alone first, then the program's with the std
/// code it has (`throws::infer_all`, #5128): a program's `Map.get` override that throws makes no
/// std caller of `Map.get` the program never reaches throw more than its `throws` clause or the
/// function type it is used as allows.
#[test]
fn a_check_in_one_context_infers_std_s_error_types_alone() {
    run_by_units_in("1", &["lang/map_override_get_throws"]);
}

/// A check in one context reports the program's closures that cross and modify what they captured,
/// though the decision's first pass, over all of std, reported them before with its reports
/// dropped (`lazy_std::std_then_program` puts back what that reporting took, #5128).
#[test]
fn a_check_in_one_context_reports_the_program_s_crossing_closures() {
    let mut failed = String::new();
    for g in [
        "lang/errors/async_closure_crosses",
        "lang/errors/async_closure_capture_assigned_in_closure",
    ] {
        let path = root().join("tests/golden").join(g);
        let ran = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("check")
            .arg(path.with_extension("velt"))
            .current_dir(root())
            .stdin(std::process::Stdio::null())
            .env("VELT_UNITS", "1")
            .env("VELT_BUILD_CACHE", "off")
            .bounded(g);
        let err = String::from_utf8_lossy(&ran.stderr).replace('\r', "");
        let want = std::fs::read_to_string(path.with_extension("err")).unwrap();
        // Each error the golden expects, by its place and message (the file's path differs).
        let missing: Vec<&str> = (want.lines())
            .filter(|l| l.contains(": error: "))
            .filter_map(|l| l.split_once(".velt").map(|(_, rest)| rest))
            .filter(|rest| !err.contains(rest))
            .collect();
        if ran.status.success() || !missing.is_empty() {
            failed += &format!("{g}: {}, missing {missing:?}\n{err}\n", ran.status);
        }
    }
    assert!(failed.is_empty(), "{failed}");
}

/// An object type std's code has too (`{ name?: string }`), in a module the program doesn't load,
/// is the program's own where it writes one: what is asked of every type is asked of it
/// (`lazy_std::defs_of`), and it has no name of std's (`units::own_names`).
#[test]
fn a_shape_std_has_too_is_the_program_s() {
    run_by_units(&["lang/frozen_view_other_fields"]);
    errors_by_units(&["lang/errors/bound_narrower_fields.velt"]);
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

/// A generator's `toArray()` is the `IteratorHelper`'s of std, which a check by units has from the
/// start and loads for nothing (#6458).
#[test]
fn a_generator_s_to_array_alone_is_found() {
    run_by_units(&["lang/generator_to_array_alone"]);
}

/// std's members that a program's class inherits and implements an interface with keep their modes
/// beside std's frozen unit (`units::raised`, `Ctx::fix_modes`): the unit is not written.
#[test]
fn a_class_implements_an_interface_with_std_s_members() {
    run_by_units(&[
        "lang/iface_inherited_std_members",
        "std/error_own_keys",
        "std/set_map_return_this",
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
/// check's, with their notes and in their order: of the check that makes std's unit and of one
/// that loads it from disk, which has only what the unit saves.
fn errors_by_units(goldens: &[&str]) {
    let dir = test_dir::TestDir::new();
    for g in goldens {
        let file = root().join("tests/golden").join(g);
        let check = |units: bool| {
            let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
            cmd.arg("check")
                .arg(file.file_name().unwrap())
                .current_dir(file.parent().unwrap())
                .env("VELT_UNITS", "off")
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
        assert_eq!(check(true), whole, "{g}, std's unit made");
        assert_eq!(check(true), whole, "{g}, std's unit from disk");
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

/// A generic cast whose value lacks an optional member of the target, in a program that writes
/// through it, is a view of the value by units too (#5001): the app's round that first expected
/// views stopped before the object copies' check (its throws sets grew), so no write was known
/// there, the views were refused for good, and the cast was an error or a copy.
#[test]
fn a_generic_cast_s_view_is_decided_by_a_round_that_saw_the_writes() {
    run_by_units(&[
        "lang/generic_cast_fill_written",
        "lang/generic_cast_fill_written_class",
        "lang/generic_cast_fill_source_written",
        "lang/generic_cast_view_slots",
    ]);
}

/// A program that keeps the `void` members of its unions (`hir::Program::void_members_kept`) and
/// ones that don't, each beside std's unit as its own check made it: the unit kept on disk for the
/// one is not served to the other (`units::disk::path`).
#[test]
fn a_programs_void_members_are_the_same_beside_stds_unit() {
    run_by_units(&[
        "lang/void_type_argument",
        "lang/void_type_argument_nullable",
        "lang/void_type_argument_async",
        "lang/in_on_function",
    ]);
}

/// A field std's TLS code writes through `any`, which the program never reaches, is no write of the
/// program's: it kept the copy a view sees a copy, which showed too few fields and missed a write.
#[test]
fn a_write_in_std_out_of_the_program_s_reach_keeps_no_copy() {
    let golden = ["lang/object_view_of_copy"];
    run_by_units(&golden);
    run_by_units_in("1", &golden);
}

/// The program's own `ProxyHandler<T>` is the type std's `Proxy` takes in a round without error-set
/// variables too: the seeded errors of the traps in one and their variable in the other were two
/// types, and the round after the report lost what the traps throw.
#[test]
fn a_handler_of_the_program_is_the_type_std_s_proxy_takes() {
    run_by_units(&[
        "lang/proxy_typed_field_handler_destructured",
        "lang/proxy_rest_throws",
        "lang/proxy_trap_throws_async",
    ]);
}

/// The closures std puts around the traps of a handler held as `any` throw what the program's traps
/// do: std's unit had them throwing nothing, and a call through the trap read a result they never
/// wrote.
#[test]
fn std_s_closures_around_traps_throw_the_program_s_errors() {
    run_by_units(&["lang/proxy_method_throws", "lang/proxy_json_key_list_reads"]);
}

/// Which object types may keep keys they lack (#5360) is asked by std's generators, of what the
/// program's live code converts an `any` to: by units the walk that knows had put its state away, so
/// `JSON.stringify` and a deep comparison left such keys out.
#[test]
fn the_generators_know_the_types_that_keep_keys() {
    run_by_units(&[
        "lang/any_object_extra_keys_equal",
        "lang/any_object_extra_keys_spread",
        "lang/any_object_extra_keys_written",
        "lang/record_view_deep_equal",
    ]);
}

/// The symbol constants that name the program's members (`Ctx::symbol_members`) are found with the
/// program's code: std's check asked first, found none, and `{ ...o }` of an `any` lost them.
#[test]
fn a_spread_of_an_any_keeps_the_members_symbols_name() {
    let golden = ["lang/any_spread_symbol_keys"];
    run_by_units(&golden);
    run_by_units_in("1", &golden);
}

/// A call that a `catch` may take the `RangeError` of asks for the variant of the std method that
/// throws it as the body is checked: no call names that function, and the walk for the code the
/// program has of std's unit started without what the bodies had asked for (#7093).
#[test]
fn a_catch_takes_the_range_errors_of_std() {
    run_by_units(&[
        "lang/range_error_any_args",
        "lang/range_error_any_catch",
        "lang/range_error_any_values",
        "lang/range_error_caught",
        "lang/range_error_lengths",
        "lang/range_error_shapes",
        "lang/range_error_wider_catch",
        "lang/any_catch_generic_generator",
    ]);
}

/// An object type that std's code has too is the program's as soon as the program has it, also as an
/// instance of a generic one of its own (`velt_sema` `shared_shapes`): what its objects keep beside
/// their type is not lost.
#[test]
fn an_object_type_that_std_has_too_is_the_program_s() {
    run_by_units(&["lang/generic_spread_extra_keys", "lang/shared_shape_of_std"]);
}

/// What std says of a use of an `any` it has no code for.
const UNSUPPORTED: &str = "not supported yet";

/// The goldens below `dir` that run (they have a `.out`) and name [`UNSUPPORTED`] in their source
/// or in what they are to print, without their extension.
fn goldens_that_name_unsupported(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            goldens_that_name_unsupported(&path, found);
        } else if path.extension().is_some_and(|e| e == "out") {
            let names = |ext: &&str| {
                std::fs::read_to_string(path.with_extension(ext))
                    .is_ok_and(|s| s.contains(UNSUPPORTED))
            };
            if ["velt", "out", "stderr"].iter().any(names) {
                found.push(path.with_extension(""));
            }
        }
    }
}

/// std refuses by units what it refuses in a whole-program run, and nothing else: which classes a
/// body of std's knows, and in what order, is the program's, and an arm taken too early said
/// "not supported yet" of a `Proxy` whose target answers.
#[test]
fn std_supports_by_units_what_it_does_whole() {
    let mut goldens = vec![];
    goldens_that_name_unsupported(&root().join("tests/golden"), &mut goldens);
    goldens.sort();
    assert!(goldens.len() > 20, "found only {goldens:?}");
    let disk = test_dir::TestDir::new();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let said = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::Mutex::new(String::new());
    let work = || {
        while let Some(g) = goldens.get(next.fetch_add(1, Relaxed)) {
            let [units, whole] = ["2", "off"].map(|mode| {
                let ran = velt_run(&g.with_extension("velt"), mode, disk.path());
                let text = |b: &[u8]| String::from_utf8_lossy(b).replace('\r', "");
                let refusals: Vec<String> = (text(&ran.stderr).lines())
                    .filter(|l| l.contains(UNSUPPORTED))
                    .map(str::to_owned)
                    .collect();
                (ran.status.code(), text(&ran.stdout), refusals)
            });
            said.fetch_add(usize::from(!whole.2.is_empty()), Relaxed);
            if units != whole {
                *failed.lock().unwrap() +=
                    &format!("{}:\nby units: {units:?}\nwhole: {whole:?}\n", g.display());
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(work);
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{failed}");
    assert!(said.into_inner() > 0, "no golden was refused anything");
}

/// What a program gets with nothing set: std's unit from the disk `velt cache warm` left it on, where
/// that costs less than a whole check. A small program is checked whole whatever it does, so these
/// load much of std (a `Response`) beside a `Proxy`, whose target has the class `constructor`
/// gives, and whose `has` trap is asked for each field of a descriptor.
#[test]
fn a_program_has_the_unit_and_node_s_answers_of_a_proxy() {
    let dir = test_dir::TestDir::new();
    let (file, disk) = (dir.path().join("main.velt"), dir.path().join("units"));
    let velt = |args: &[&str], mode: Option<&str>| {
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(args)
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .env("VELT_STD", root().join("std"))
            .env("VELT_UNITS_DISK", &disk)
            .env("VELT_UNITS_SAY", "1")
            .env("VELT_BUILD_CACHE", "off");
        for v in ["VELT_UNITS", "VELT_UNITS_MAKE", "VELT_STD_SUMMARY_EAGER"] {
            cmd.env_remove(v);
        }
        let ran = (cmd.envs(mode.map(|m| ("VELT_UNITS", m)))).bounded(&args.join(" "));
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace('\r', "");
        let (out, err) = (text(&ran.stdout), text(&ran.stderr));
        assert!(ran.status.success(), "{args:?} {mode:?}: {out}{err}");
        (out, err)
    };
    velt(&["cache", "warm"], None);
    let class = "class Z { a: number = 1; }\n\
                 const p: any = new Proxy(new Z(), {});\n\
                 const c: any = p.constructor;\n\
                 console.log(c === Z, typeof c);\n";
    let descriptor = "const d = new Proxy<PropertyDescriptor>(\n  \
                      { value: 7, enumerable: true, configurable: true },\n  \
                      { has(t: any, k: string | symbol): boolean { return !\"value get set\".includes(String(k)); } },\n\
                      );\n\
                      const o = new Proxy<Record<string, number>>({ a: 1 }, {\n  \
                      getOwnPropertyDescriptor(t: any, k: string | symbol): PropertyDescriptor | undefined { return d; },\n\
                      });\n\
                      const r = Reflect.getOwnPropertyDescriptor(o, \"a\");\n\
                      console.log(r?.value, r?.enumerable);\n";
    for (program, prints) in [(class, "true function\n"), (descriptor, "undefined true\n")] {
        let src = format!("{program}console.log(await new Response(\"read\").text());\n");
        std::fs::write(&file, &src).unwrap();
        let want = format!("{prints}read\n");
        let (out, said) = velt(&["run", "main.velt"], None);
        assert!(
            said.contains("std's unit loaded from disk"),
            "{src}\n{said}"
        );
        assert_eq!(out, want, "{src}");
        let (out, said) = velt(&["run", "main.velt"], Some("off"));
        assert!(!said.contains("loaded from disk"), "{src}\n{said}");
        assert_eq!(out, want, "{src}");
    }
}

/// `velt build` by units of `file`, whose types grow without end: how often it says so.
fn refused_as_endless(file: &Path) -> usize {
    let ran = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit", "vir"])
        .arg(file)
        .current_dir(root())
        .stdin(std::process::Stdio::null())
        .env("VELT_UNITS", "2")
        .env_remove("VELT_UNITS_DISK")
        .env("VELT_BUILD_CACHE", "off")
        .bounded("a type without end");
    let err = String::from_utf8_lossy(&ran.stderr);
    err.matches("refers to itself at a growing type argument")
        .count()
}

/// A type that grows without end is refused by units too before anything follows it: the walk for
/// the std code the program's build reaches did, until the memory was gone.
#[test]
fn a_type_without_end_is_refused_before_it_is_followed() {
    let golden = root().join("tests/golden/lang/errors/growing_union_or_class.velt");
    assert_eq!(refused_as_endless(&golden), 4);
    // Held as `any` by an object with a method that gives it, beside a `Proxy`.
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("main.velt");
    let src = "interface Either<X> { v: X; next: Either<X | { k: X }> | null; }\n\
               class Holds<X> { e: Either<X> | null = null; own(): Either<X> | null { return this.e; } }\n\
               const held: any = new Holds<string>();\n\
               const p = new Proxy({ a: 1 }, { get(t: any, k: any): any { return held; } });\n\
               console.log(Object.keys(held).length, p.a);\n";
    std::fs::write(&file, src).unwrap();
    assert_eq!(refused_as_endless(&file), 1);
}

/// Keys the program gives `Object.defineProperty` change what std's bodies that delete or write by
/// key throw (`velt_sema` `units::asked`), and its brands' keys what a spread leaves out.
#[test]
fn properties_the_program_defines_are_known_to_std() {
    run_by_units(&[
        "std/define_property_object_destructured",
        "std/define_property_brands",
        "lang/any_delete_defined_caller_catch",
        "lang/define_property_accessor_untyped_literal",
        "lang/define_property_any_cast_added",
        "lang/define_property_any_redefine",
        "lang/define_property_brand_union",
        "lang/define_property_record_read_only",
        "lang/module_augment_type_only",
        "lang/proxy_define_property_fixed",
    ]);
}

/// `o.hasOwnProperty(k)` of an `any` is answered by std's functions, which only lowering calls: the
/// walk for the code the program has of std's unit left them out, and a program with nothing else
/// that names them stopped ("calling 'hasOwnProperty' through `any` is not supported", #6581).
#[test]
fn an_any_answers_the_methods_of_object_prototype() {
    run_by_units(&["lang/any_object_proto_tag_written"]);
}
