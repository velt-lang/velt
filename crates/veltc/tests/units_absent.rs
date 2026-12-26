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
    let src = "async function tick(): Promise<void> { await null; }\nawait tick();\n\
               function prototypeOf(v: unknown): unknown { return Object.getPrototypeOf(v); }\n\
               function madeBy(v: any): any { return v.constructor; }\n\
               console.log(prototypeOf({}) === Object.prototype, madeBy({}) === Object);\n";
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
    let no_more = unit[0] == whole[0] && unit[1] <= most(whole[1]) && unit[2] <= most(whole[2]);
    assert!(
        no_more,
        "functions, blocks, statements: {unit:?} from the unit, {whole:?} whole"
    );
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

/// Programs whose code has values of object types that std writes without a name. Such a type is of the
/// first of std's modules that writes it, which the program may not load, though another that it does
/// load writes it too: `removeSync`'s options are of one the program has none of.
const UNNAMED_TYPES: &[(&str, &str)] = &[
    (
        "import { removeSync } from \"velt/fs\";\n\
         try { removeSync(\"no-such-file\"); } catch (e) { console.log((e as Error).name); }\n",
        "Error\n",
    ),
    (
        "import { mkdirSync, existsSync, removeSync } from \"velt/fs\";\n\
         mkdirSync(\"made/in\", { recursive: true });\n\
         console.log(existsSync(\"made/in\"));\n\
         removeSync(\"made\", { recursive: true });\n\
         console.log(existsSync(\"made\"));\n",
        "true\nfalse\n",
    ),
    (
        "const r = new Response(\"a\", { status: 201, headers: { b: \"c\" } });\n\
         console.log(r.status, r.headers.get(\"b\"), await r.text());\n",
        "201 c a\n",
    ),
    (
        "const it = [1, 2][Symbol.iterator]();\n\
         const first: any = it.next();\n\
         console.log(first.value, structuredClone({ a: [new Date(0)] }).a[0].getTime());\n",
        "1 0\n",
    ),
];

/// None of them is refused by lowering, which would build it once more, whole, and say nothing of it to
/// the user but the time.
#[test]
fn a_type_that_live_code_names_is_there_whatever_its_module() {
    let dir = test_dir::TestDir::new();
    let run = |args: &[&str], units: &str| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(dir.path())
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_UNITS", units)
            .env("VELT_UNITS_DISK", dir.path().join("units"))
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_UNITS_SAY", "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {err}");
        (String::from_utf8_lossy(&out.stdout).into_owned(), err)
    };
    let write = |text: &str| std::fs::write(dir.path().join("main.velt"), text).unwrap();
    write("console.log(1);\n");
    run(&["check", "main.velt"], "2");
    for (src, prints) in UNNAMED_TYPES {
        write(src);
        let (out, err) = run(&["run", "main.velt"], "always");
        assert!(err.contains("std's unit loaded from disk"), "{src}\n{err}");
        assert!(!err.contains("built whole-program"), "{src}\n{err}");
        assert_eq!(&out, prints, "{src}");
    }
}
