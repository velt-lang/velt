//! No list that a check keeps gets lost for a package in std's unit (#7066 part B). A field of the
//! checking context is saved with the unit, or left out for a reason that holds for std: the
//! caller sets it, one pass uses it up, only std's own passes read it (velt_sema
//! `units::codec::unit`). With a package's code in the unit that has to hold for what its code
//! notes too: once the unit's bodies are checked, each field left out that holds something it does
//! not hold for std alone is named here with why nothing of it is lost (`VELT_UNITS_LISTS`).
//! And a list it saves must still hold what the package noted once the passes over the unit are
//! done, which decide over the whole program and have only the unit there.

mod no_window;
mod test_dir;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The fields left out that a package's code fills, and why the program's check loses nothing.
const KNOWN: &[(&str, &str)] = &[
    (
        "added_keys",
        "a package with such a write is not taken (`units::fit`); the casts are for checking the body they are in",
    ),
    (
        "any_kept_fns",
        "for a warning where a call through `any` throws: a program or a package that makes an `any` of what throws is checked together (`units::fit`)",
    ),
    (
        "by_place",
        "of the body being checked: once it is, each of its lists goes into the one of the check, which is saved or named here (`Ctx::places_done`)",
    ),
    (
        "catch_spans",
        "read for the program's own `catch`es alone: one in a package's file is left out (`throws::any_missed`, `throws::proxy_fields`)",
    ),
    (
        "catches_as_written",
        "for the round again of a check with errors, which is whole-program (`units::at::check_again`)",
    ),
    (
        "checked",
        "the bodies checked: each is of its unit",
    ),
    (
        "closure_defs",
        "for checking a body of the same unit again",
    ),
    (
        "collected_defs",
        "how many definitions the collection of this check made",
    ),
    (
        "decorated_checked",
        "addresses of this process's syntax; the program's check starts after the unit's",
    ),
    (
        "entry",
        "the caller's",
    ),
    (
        "field_inference",
        "a package with such a field is not taken (`units::fit`)",
    ),
    (
        "fills_early",
        "whether a round has member slots: one that ends without them is checked without the packages in the unit (`units::fit`)",
    ),
    (
        "flat_bodies",
        "for checking a body of the same unit again",
    ),
    (
        "fn_hiding",
        "a package that hides a function's parameters is not taken (`fn_hiding::refuse_in_unit`)",
    ),
    (
        "for_fns",
        "for the round again of a check with errors, which is whole-program",
    ),
    (
        "for_reload",
        "of a check that keeps itself, which is not by units",
    ),
    (
        "global_props",
        "the caller's, found in the source",
    ),
    (
        "gpu",
        "a package with such functions is not taken (`units::fit`)",
    ),
    (
        "import_targets",
        "the caller's",
    ),
    (
        "in_keys",
        "the caller's, found in the source",
    ),
    (
        "key_bodies",
        "for checking a body of the same unit again",
    ),
    (
        "late_returns",
        "for checking a body of the same unit again",
    ),
    (
        "literal_hosts",
        "bodies to be checked before others: all of the unit are checked",
    ),
    (
        "literal_unions",
        "a package that makes a round assume some is not taken (`units::fit`)",
    ),
    (
        "loop_roots",
        "read by the ownership passes over the unit's own functions",
    ),
    (
        "made",
        "what each body of the unit made, for checking it again",
    ),
    (
        "modules",
        "the caller's",
    ),
    (
        "never_call_memo",
        "a memo by type",
    ),
    (
        "ns_private",
        "the caller's",
    ),
    (
        "number_joins",
        "for the round again of a check with errors, which is whole-program",
    ),
    (
        "open_unions",
        "aliases being declared",
    ),
    (
        "overridden",
        "read while the results of the unit's own methods are inferred; a program's subclass of a package's class is not taken",
    ),
    (
        "rec",
        "bodies being inferred",
    ),
    (
        "settled_errors",
        "for a check with errors, which is whole-program",
    ),
    (
        "stack_base",
        "this thread's",
    ),
    (
        "std_known",
        "the caller's",
    ),
    (
        "tag_tests",
        "for the round again of a check with errors, which is whole-program",
    ),
    (
        "this_free_closures",
        "read by the check of the constructor that made the closure",
    ),
    (
        "throw_checks",
        "checked in the unit; a package's site the program makes throw more is not taken (`Ctx::note_package_site`)",
    ),
    (
        "units_stage",
        "the caller's",
    ),
    (
        "views_early",
        "read for a program that constructs proxies, whose packages are checked with it (`units::fit`); a finer rule for proxies has to save what the packages' bodies asked",
    ),
];

/// The lists a unit saves that one of its passes uses up, with entries of a package among them, and
/// why the program's check loses nothing.
const TAKEN: &[(&str, &str)] = &[
    (
        "fn_sites.any_promises?",
        "whether a promise or a generator is made of an `any`: a package that does is not taken (`units::fit`)",
    ),
    (
        "fn_sites.takes_errors?",
        "whether a `catch` takes what a `Map`'s method bound as an `any` throws, asked in a program with proxies: its packages are checked with it (`units::fit`)",
    ),
    (
        "fn_sites.var_sets.assumed",
        "of what a package's error sets were when it was checked: a program that adds to one has its packages checked with it (`throws::package_vars`)",
    ),
    (
        "fn_sites.var_sets.exact",
        "as `fn_sites.var_sets.assumed`",
    ),
    (
        "iface_writes.copied_names",
        "found again for the program's interfaces too (`IfaceWrites::forget_names`)",
    ),
    (
        "unit_sums.declared_modes",
        "of the functions whose modes the inference changed, which are kept (`units::modes`)",
    ),
];

/// The one of [`KNOWN`] that is an address: never saved, each check takes it from its own stack
/// (`Ctx::over`). Whether it differs between two compilers is up to where the system puts the checking
/// thread's stack, and macOS puts one that large at the same place each time.
const ADDRESS: &str = "stack_base";

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// What a unit says of its lists (`VELT_UNITS_LISTS`).
#[derive(Clone)]
struct Lists {
    /// The fields it leaves out, with what each holds once its bodies are checked.
    left_out: BTreeMap<String, String>,
    /// The lists it saves with fewer entries than they had then, and how many fewer.
    taken: BTreeMap<String, usize>,
}

/// The lists of std's unit alone, or with the package at `lib` in it.
fn lists(dir: &Path, lib: &str, with: bool) -> Lists {
    let manifest = |rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
    };
    let name = Path::new(lib).file_name().unwrap().to_string_lossy();
    let lib = lib.replace('\\', "/");
    put(
        &dir.join("app/package.velt"),
        &manifest(&format!(
            "name: \"app\", dependencies: {{ \"{name}\": {{ path: \"{lib}\" }} }}"
        )),
    );
    put(
        &dir.join("app/main.velt"),
        &format!("import * as lib from \"{name}\";\nconsole.log(typeof lib);\n"),
    );
    let units = if with { "units-with" } else { "units-std" };
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.join("app"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_PACKAGES", if with { "all" } else { "0" })
        .env("VELT_UNITS_DISK", dir.join(units))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_UNITS_LISTS", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    let found: BTreeMap<String, String> = (said.lines())
        .filter_map(|l| l.strip_prefix("velt-units: list ")?.split_once(": "))
        .map(|(field, holds)| (field.to_string(), holds.to_string()))
        .collect();
    assert!(!found.is_empty(), "{name}: {said}");
    // Of the last unit made: std's alone, after one whose packages are refused.
    let mut taken = BTreeMap::new();
    for l in said.lines() {
        let Some(l) = l.strip_prefix("velt-units: ") else {
            continue;
        };
        if let Some((list, held)) = (l.strip_prefix("taken ")).and_then(|l| l.split_once(": ")) {
            let (has, had) = held.split_once(" of ").unwrap();
            let less = had.parse::<usize>().unwrap() - has.parse::<usize>().unwrap();
            if taken.contains_key(list) {
                taken.clear();
            }
            taken.insert(list.to_string(), less);
        }
    }
    Lists {
        left_out: found,
        taken,
    }
}

#[test]
fn what_a_package_s_code_notes_is_saved_or_known_not_to_matter() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/units_packages_programs");
    let tmp = test_dir::TestDir::new();
    let tmp = tmp.path();
    let mut libs: Vec<PathBuf> = vec![];
    for folder in std::fs::read_dir(&tests).unwrap() {
        let folder = folder.unwrap().path();
        let Ok(lib) = std::fs::read_to_string(folder.join("lib.velt")) else {
            continue;
        };
        let dir = tmp.join("libs").join(folder.file_name().unwrap());
        put(&dir.join("src/lib.velt"), &lib);
        // Its other file, as in units_packages.rs.
        let helper = "export function helper(n: number): number {\n  return n;\n}\n";
        put(&dir.join("src/helper.velt"), helper);
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        put(&dir.join("package.velt"), &format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\" }};\n"));
        libs.push(dir);
    }
    assert!(libs.len() >= 10, "{libs:?}");
    libs.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/http-server"));
    let mut fills: BTreeMap<String, String> = BTreeMap::new();
    let mut used_up: BTreeMap<String, String> = BTreeMap::new();
    let mut std_alone = None;
    for lib in libs {
        let lib = lib.canonicalize().unwrap();
        let lib = lib.to_string_lossy();
        let lib = lib.strip_prefix(r"\\?\").unwrap_or(&lib).to_string();
        let alone = std_alone.get_or_insert_with(|| lists(tmp, &lib, false));
        let with = lists(tmp, &lib, true);
        for (list, less) in &with.taken {
            if alone.taken.get(list).is_none_or(|l| less > l) {
                used_up
                    .entry(list.clone())
                    .or_insert(format!("{less} with {lib}"));
            }
        }
        for (field, holds) in with.left_out {
            if holds == "unknown" || alone.left_out.get(&field) != Some(&holds) {
                fills.entry(field).or_insert(format!("{holds} with {lib}"));
            }
        }
    }
    let named: Vec<&str> = KNOWN.iter().map(|k| k.0).collect();
    let unused: Vec<&&str> = (named.iter())
        .filter(|n| !fills.contains_key(**n) && **n != ADDRESS)
        .collect();
    assert!(
        unused.is_empty(),
        "named, but no package fills it: {unused:?}"
    );
    let lost: Vec<String> = (fills.iter())
        .filter(|(field, _)| !named.contains(&field.as_str()))
        .map(|(field, holds)| format!("{field}: {holds}"))
        .collect();
    assert!(
        lost.is_empty(),
        "a package's code fills what the unit doesn't save: save it (velt_sema units/codec/unit.rs), \
         or name it here with why the program's check loses nothing:\n{}",
        lost.join("\n")
    );
    let lost: Vec<String> = (used_up.iter())
        .filter(|(list, _)| !TAKEN.iter().any(|t| t.0 == list.as_str()))
        .map(|(list, less)| format!("{list}: {less}"))
        .collect();
    assert!(
        lost.is_empty(),
        "a pass over a unit uses up what a package's code noted: keep it for the program's check \
         (velt_sema `Ctx::keep_of_packages`), or name it here with why that loses nothing:\n{}",
        lost.join("\n")
    );
}
