//! The order the bodies are checked in changes nothing the program sees (#7066): every golden, and
//! every program in `body_order/`, checked with its bodies from the first to the last and from the
//! last to the first (`VELT_CHECK_BODIES=reverse`), is accepted or refused both times, reports the
//! same (in whatever order), and is found to throw the same: each function, and each function type
//! and promise type written without errors (`VELT_THROWN_SETS`, velt_sema `throws::thrown_sets`).
//!
//! A check that keeps bodies, or checks some of them again, meets them in another order than one
//! that checks all of them. This says whether its answer may depend on that. The programs in
//! [`KNOWN`] do depend on it: each must differ as recorded, and leaves the list when it no longer
//! does.
//!
//! Long, a part of `eager_std_identity`, and sampled as `site_vars` is.

use super::{no_window, test_dir};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// What of a program differs, the first of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// It is accepted in one order only.
    Accepted,
    /// What it reports.
    Reports,
    /// What is found to be thrown.
    Thrown,
}

/// One golden in this many, in the sample: each is checked twice, which keeps the test within two
/// minutes.
const SAMPLE_ONE_IN: u64 = 40;

/// The programs whose check depends on the order (#7066).
const KNOWN: &[(&str, Kind)] = &[
    // A function type or promise written without errors holds more where what is stored into it was
    // checked before.
    (
        "golden/lang/promise_written_rejects_middleware.velt",
        Kind::Thrown,
    ),
    (
        "golden/lang/proxy_trap_error_generic_callbacks.velt",
        Kind::Thrown,
    ),
    ("golden/lang/return_held_promise.velt", Kind::Thrown),
    // The same for a closure's own set, which what it is passed to was to allow.
    ("golden/lang/rest_wrapper_cast.velt", Kind::Thrown),
    (
        "golden/std/promise_settled_before_awaited.velt",
        Kind::Thrown,
    ),
    ("golden/std/throws_fn_type_callbacks.velt", Kind::Thrown),
    // A closure or a type of one more or one fewer copy, with the same set.
    (
        "golden/lang/const_read_late_pairs_caught.velt",
        Kind::Thrown,
    ),
    ("golden/lang/generator_default_value.velt", Kind::Thrown),
    ("golden/std/performance_observer.velt", Kind::Thrown),
    // Refused in reverse: the narrowed field's copy has its type from a check of the function that
    // writes the field, which comes first then.
    ("golden/lang/narrow_member_copy_panics.velt", Kind::Accepted),
    // `W<null>` is thrown by no code: a first round stored it, before the result of `probe` was
    // known.
    ("body_order/stored_again.velt", Kind::Thrown),
    // The message names the first of several places, which is the order's.
    (
        "golden/lang/errors/fewer_param_hide_followed.velt",
        Kind::Reports,
    ),
    ("golden/lang/errors/new_copy_field.velt", Kind::Reports),
    (
        "golden/lang/errors/new_copy_field_nongeneric.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/iface_any_args_array_field_kept.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/errors/http_server/http_handler_store_converted_cond.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/errors/jsx_intrinsic_attributes_no_function.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/errors/jsx_intrinsic_attributes_types.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/errors/new_copy_field_closure.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/errors/new_copy_field_inherited.velt",
        Kind::Reports,
    ),
    ("golden/lang/errors/new_copy_field_new.velt", Kind::Reports),
    ("golden/lang/errors/new_copy_sub_ctor.velt", Kind::Reports),
    (
        "golden/lang/errors/object_twice_converted_write.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/errors/spread_field_lost_in.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/errors/throws_fn_type_limit.velt",
        Kind::Reports,
    ),
    // Two functions whose results need each other: the one checked first is named.
    (
        "golden/lang/errors/generator_inferred_result.velt",
        Kind::Reports,
    ),
    // One message is given twice in reverse.
    (
        "golden/lang/errors/fewer_param_hide_method_lock.velt",
        Kind::Reports,
    ),
    (
        "golden/lang/errors/bound_narrower_fields_write.velt",
        Kind::Reports,
    ),
];

/// What one check of a program says.
struct Said {
    accepted: bool,
    reports: String,
    thrown: String,
}

fn check(file: &Path, home: &Path, reverse: bool) -> Said {
    let sets = home.join("thrown");
    let _ = std::fs::remove_file(&sets);
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("check")
        .arg(file)
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_THROWN_SETS", &sets);
    match reverse {
        true => c.env("VELT_CHECK_BODIES", "reverse"),
        false => c.env_remove("VELT_CHECK_BODIES"),
    };
    let out = c.output().unwrap();
    // The lines sorted: which report comes first is the order's, and nothing depends on it.
    let text = |b: &[u8]| {
        let text = String::from_utf8_lossy(b).into_owned();
        let mut lines: Vec<&str> = text.lines().collect();
        lines.sort_unstable();
        lines.join("\n")
    };
    Said {
        accepted: out.status.success(),
        reports: text(&out.stdout) + "\n" + &text(&out.stderr),
        thrown: std::fs::read_to_string(&sets).unwrap_or_default(),
    }
}

/// How `file`'s two checks differ, with the first line that does; `accepted` counts those with
/// sets to compare.
fn differs(file: &Path, home: &Path, accepted: &AtomicUsize) -> Option<(Kind, String)> {
    std::fs::create_dir_all(home).unwrap();
    let (a, b) = (check(file, home, false), check(file, home, true));
    if a.accepted && !a.thrown.is_empty() {
        accepted.fetch_add(1, Ordering::Relaxed);
    }
    let line = |a: &str, b: &str| -> String {
        // Lines of one of them only: a set that differs is one line in each.
        let only = |x: &str, y: &str| {
            let has: std::collections::HashSet<&str> = y.lines().collect();
            (x.lines().find(|l| !has.contains(l)))
                .unwrap_or("(nothing)")
                .to_string()
        };
        format!("in order: {}\n  in reverse: {}", only(a, b), only(b, a))
    };
    if a.accepted != b.accepted {
        return Some((Kind::Accepted, line(&a.reports, &b.reports)));
    }
    if a.reports != b.reports {
        return Some((Kind::Reports, line(&a.reports, &b.reports)));
    }
    (a.thrown != b.thrown).then(|| (Kind::Thrown, line(&a.thrown, &b.thrown)))
}

/// The `.velt` files under `dir` that are programs.
fn programs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            programs(&p, out);
        } else if name.ends_with(".velt") && !name.starts_with('_') && name != "package.velt" {
            out.push(p);
        }
    }
}

#[test]
#[ignore = "checks the sample of the goldens twice: `cargo xtask check` runs it with the identity above"]
fn programs_are_the_same_with_their_bodies_checked_in_reverse() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let root = tests.join("../../../tests");
    let (mut files, mut own) = (vec![], vec![]);
    programs(&root.join("golden"), &mut files);
    programs(&tests.join("body_order"), &mut own);
    let name_of = |p: &Path| -> String {
        let name = (p.strip_prefix(&root)).or_else(|_| p.strip_prefix(&tests));
        name.unwrap_or(p).to_string_lossy().replace('\\', "/")
    };
    assert!(files.len() > 1000, "{} goldens", files.len());
    // `VELT_BODY_ORDER=all`: every golden, more than an hour on four cores. Not with
    // `VELT_VIR_IDENTITY=all`, whose shards have no time left.
    let sample = !std::env::var("VELT_BODY_ORDER").is_ok_and(|v| v == "all");
    if sample {
        files.retain(|p| super::in_sample_of(&name_of(p), SAMPLE_ONE_IN));
    }
    // Those written for this test always.
    files.extend(own);
    let filter = std::env::var("VELT_GOLDEN").ok();
    if let Some(f) = &filter {
        files.retain(|p| name_of(p).contains(f.as_str()));
    }
    files.sort();
    let shards = super::keep_shard(&mut files);
    let (next, accepted) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let found = Mutex::new(vec![]);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let home = test_dir::TestDir::new();
    std::thread::scope(|s| {
        for w in 0..workers {
            let (next, accepted, found, files) = (&next, &accepted, &found, &files);
            let home = home.path().join(w.to_string());
            let name_of = &name_of;
            s.spawn(move || {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let name = name_of(file);
                    let known = KNOWN.iter().find(|(n, _)| *n == name).map(|(_, k)| *k);
                    let why = match (differs(file, &home, accepted), known) {
                        (Some((k, why)), None) => format!("{k:?}\n  {why}"),
                        (None, Some(_)) => {
                            "is the same in both orders now: remove it from `KNOWN`".into()
                        }
                        (Some((k, why)), Some(was)) if k != was => {
                            format!("differs otherwise than `KNOWN` says ({was:?}): {k:?}\n  {why}")
                        }
                        _ => continue,
                    };
                    found.lock().unwrap().push((name, why));
                }
            });
        }
    });
    // Two refusals alike count as a match: a broken setup must not pass that way.
    let accepted = accepted.into_inner();
    assert!(
        filter.is_some() || accepted > if sample { 100 } else { 1000 } / shards,
        "only {accepted} of {} programs accepted",
        files.len()
    );
    let mut found = found.into_inner().unwrap();
    found.sort();
    let listed: Vec<String> = (found.iter()).map(|(n, w)| format!("{n}\n  {w}")).collect();
    assert!(
        listed.is_empty(),
        "{} programs depend on the order of their bodies:\n{}",
        listed.len(),
        listed.join("\n")
    );
}
