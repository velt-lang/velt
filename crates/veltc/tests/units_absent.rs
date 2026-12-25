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
        false => cmd.env_remove("VELT_UNITS"),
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
