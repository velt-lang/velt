//! By units std's unit holds every class of std, of which a program has a few: a match over every
//! class a dynamic value may be of (`Object.getPrototypeOf`, `.constructor`) is compiled for those
//! it has, as in a whole-program build (velt_vir `Cx::absent_class`).

mod no_window;
mod test_dir;

/// `velt <args>` in `dir`, by units (`units`) or whole: what it printed.
fn velt(dir: &std::path::Path, units: bool, args: &[&str]) -> String {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK");
    match units {
        true => cmd.env("VELT_UNITS", "2"),
        false => cmd.env("VELT_UNITS", "off"),
    };
    let out = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "by units {units}: {err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// How many lines the lowered code of function `name` has.
fn lines_of(vir: &str, name: &str) -> usize {
    let f = (vir.split("\nfn#")).find(|f| f.lines().next().is_some_and(|l| l.contains(name)));
    f.unwrap_or_else(|| panic!("no {name}")).lines().count()
}

/// Each such call had an arm for every class of std: a program with fifteen of them took ten times
/// the memory to build.
#[test]
fn a_match_over_the_classes_of_a_value_is_no_longer_by_units() {
    let dir = test_dir::TestDir::new();
    let src = "function prototypeOf(v: unknown): unknown { return Object.getPrototypeOf(v); }\n\
               function madeBy(v: any): any { return v.constructor; }\n\
               console.log(prototypeOf({}) === Object.prototype, madeBy(new Date(0)) === Date);\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let args = ["build", "main.velt", "--emit", "vir"];
    let (whole, units) = (
        velt(dir.path(), false, &args),
        velt(dir.path(), true, &args),
    );
    for name in ["prototypeOf", "madeBy"] {
        assert_eq!(lines_of(&units, name), lines_of(&whole, name), "{name}");
    }
}

/// The same in the debug build a user makes, from std's unit on disk (`VELT_UNITS=always`), of what it
/// lowers in its last pass: `--emit vir` alone could go another way than a build does.
#[test]
fn a_debug_build_from_the_unit_lowers_no_more_for_them() {
    let dir = test_dir::TestDir::new();
    // (It reads and writes the `cause` of an error, which every program from the unit that makes one can: a whole
    // build leaves that out where nothing does.)
    let src = "async function tick(): Promise<void> { await null; }\nawait tick();\n\
               function prototypeOf(v: unknown): unknown { return Object.getPrototypeOf(v); }\n\
               function madeBy(v: any): any { return v.constructor; }\n\
               console.log(prototypeOf({}) === Object.prototype, madeBy({}) === Object);\n\
               const e = new TypeError(\"x\");\ne.cause = 1;\nconsole.log(e.cause);\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let run = |args: &[&str], units: &str| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(dir.path())
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_UNITS", units)
            .env("VELT_UNITS_DISK", dir.path().join("units"))
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_UNITS_SAY", "1")
            .env("VELT_LOWER_PROFILE", "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "VELT_UNITS={units}: {err}");
        err
    };
    run(&["check", "main.velt"], "2");
    let lowered = |units: &str| {
        let err = run(&["build", "main.velt"], units);
        let from_disk = err.contains("std's unit loaded from disk");
        assert_eq!(from_disk, units == "always", "VELT_UNITS={units}: {err}");
        let last = (err.lines().rev())
            .find(|l| l.starts_with("velt-lower: pass ") && l.ends_with(" statements"))
            .unwrap_or_else(|| panic!("no pass in\n{err}"));
        // `pass 1: 74.3 ms, 1762 functions, 19907 blocks, 28080 statements`, without the time.
        let sizes = last.split_once(" ms, ").expect("the pass's size").1;
        let size: Vec<usize> = (sizes.split(", "))
            .filter_map(|n| n.split(' ').next()?.parse().ok())
            .collect();
        <[usize; 3]>::try_from(size).unwrap_or_else(|_| panic!("no three sizes in {last}"))
    };
    let (unit, whole) = (lowered("always"), lowered("off"));
    // The whole build also makes the class objects of `WeakMap`, `WeakSet` and `WeakRef`, which
    // the program doesn't have: the unit leaves them out, and may do so with others. It has an arm
    // for one class more, of a std module it counts as loaded (`sched_isolate`'s `Making`, 9 blocks):
    // hence one in 500.
    let most = |whole: usize| whole + whole / 500;
    let no_more = unit[0] <= whole[0] && unit[1] <= most(whole[1]) && unit[2] <= most(whole[2]);
    assert!(
        no_more,
        "functions, blocks, statements: {unit:?} from the unit, {whole:?} whole"
    );
}

/// What is thrown may be an error of any class, and std's unit knows them all: `JSON.stringify` has a
/// writer for each, which code of the program's names though it doesn't load the class's module. Such a
/// class is there with its fields (it was there by its name alone, and its objects had none).
#[test]
fn an_error_class_only_generated_code_names_has_its_fields() {
    let dir = test_dir::TestDir::new();
    let src = "function raise(v: any): void { throw v; }\n\
               try { raise({ code: 5 }); } catch (e) { console.log(JSON.stringify(e)); }\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let vir = velt(dir.path(), true, &["build", "main.velt", "--emit", "vir"]);
    let objects = |of: &str| -> Vec<&str> {
        (vir.lines().filter(|l| l.starts_with("agg#")))
            .filter(|l| l.contains(of) && l.contains("Error object size="))
            .collect()
    };
    assert!(
        !objects("TypeError").is_empty(),
        "no error class is laid out"
    );
    assert_eq!(objects(" size=1 "), Vec::<&str>::new());
}

/// A class of std's that no code of the program names is still told: one std gives an object of,
/// and one a package the program depends on makes.
#[test]
fn a_class_only_std_or_a_package_makes_objects_of_is_told() {
    let dir = test_dir::TestDir::new();
    let package = |name: &str, rest: &str| {
        format!(
            "import type {{ Package }} from \"velt/package\";\n\
             export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{rest} }};\n"
        )
    };
    std::fs::create_dir_all(dir.path().join("dep/src")).unwrap();
    let write = |file: &str, text: &str| std::fs::write(dir.path().join(file), text).unwrap();
    write(
        "package.velt",
        &package("app", ", dependencies: { dep: { path: \"./dep\" } }"),
    );
    write("dep/package.velt", &package("dep", ""));
    write(
        "dep/src/lib.velt",
        "export function query(): unknown { return new URL(\"http://a.b/?c=1\").searchParams; }\n",
    );
    write(
        "main.velt",
        "import { query } from \"dep\";\n\
         function madeBy(v: any): string { return v.constructor.name; }\n\
         const same = (a: unknown, b: unknown) => Object.getPrototypeOf(a) === Object.getPrototypeOf(b);\n\
         const bytes = new TextEncoder().encode(\"a\");\n\
         console.log(madeBy(query()), madeBy(bytes), same(query(), query()), same(query(), bytes));\n",
    );
    for units in [false, true] {
        let out = velt(dir.path(), units, &["run", "main.velt"]);
        assert_eq!(
            out, "URLSearchParams Uint8Array true false\n",
            "by units {units}"
        );
    }
}
