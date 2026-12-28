//! The program a build by units hands lowering (`VELT_UNITS=2`, #2943 U5): std's unit holds
//! every std module, and the program built has only the std code the program reaches, as a
//! whole-program build with std loaded on demand has. Without that a build by units started the
//! executor in every program and built std's C exports of modules no program code loads.

mod no_window;
mod test_dir;

const HELLO: &str = "function main() {\n  console.log(\"Hello, units\");\n}\n";

/// The VIR functions of `velt build --emit vir` of `src`, by units when `units` is set.
fn vir_functions(src: &str, units: bool) -> Vec<String> {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--emit", "vir", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE");
    match units {
        true => cmd.env("VELT_UNITS", "2"),
        false => cmd.env("VELT_UNITS", "off"),
    };
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "units={units}:\n{said}");
    let vir = String::from_utf8_lossy(&out.stdout).into_owned();
    (vir.lines())
        .filter(|l| l.starts_with("fn#"))
        .filter_map(|l| l.split_whitespace().nth(2))
        .map(|name| name.split('(').next().unwrap_or(name).to_string())
        .collect()
}

/// Hello built by units lowers about what it lowers whole: no executor (`sched_*` hooks, which
/// lazy std leaves unchecked in a program that starts no task) and no std C export of a module it
/// doesn't load (`std_child_exited`, std/process/child), where it lowered over a thousand
/// functions before.
#[test]
fn a_build_by_units_lowers_only_the_std_code_the_program_reaches() {
    let whole = vir_functions(HELLO, false);
    let units = vir_functions(HELLO, true);
    let sched: Vec<&String> = units
        .iter()
        .filter(|f| f.contains("P5hooksP") && f.contains("sched__"))
        .collect();
    assert!(sched.is_empty(), "the executor was built: {sched:?}");
    assert!(
        !units.iter().any(|f| f == "std_child_exited"),
        "std's export of a module the program doesn't load was built"
    );
    assert!(
        units.len() <= whole.len() + whole.len() / 2,
        "{} functions by units, {} whole",
        units.len(),
        whole.len()
    );
}

/// The same program runs by units as it does whole.
#[test]
fn hello_runs_by_units() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), HELLO).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "Hello, units\n");
}

/// A package's C function with `Out<T>` parameters: `velt check` by units, one unit or std's
/// apart, checks it as a whole check does. The walk for the hooks a check by units demands runs
/// once the definitions are built, and the `{ value: T }` records it interned for the
/// parameters had no definition: the check panicked (#4699, examples/apps/todo-api through
/// `sqlite`; on Windows any program using `velt/fs`).
#[test]
fn a_check_by_units_defines_the_records_of_c_out_parameters() {
    let dir = test_dir::TestDir::new();
    let (pkg, app) = (dir.path().join("bind"), dir.path().join("app"));
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    let manifest = |fields: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ {fields} }};\n")
    };
    let native = "native: { c: { c: { unchecked: true } } }";
    let pkg_fields = format!("name: \"bind\", version: \"0.1.0\", {native}");
    std::fs::write(pkg.join("package.velt"), manifest(&pkg_fields)).unwrap();
    std::fs::write(
        pkg.join("src/lib.velt"),
        "import { Out, Ptr } from \"velt/ffi\";\n\nexport declare c type handle;\n\ndeclare c(\"c\") function bind_open(out: Out<Ptr<handle> | null>, count: Out<u32>): i32;\n\nexport function opened(): boolean {\n  const h = new Out<Ptr<handle> | null>(null);\n  const n = new Out<u32>(0);\n  // SAFETY: both are written before the call returns.\n  const rc = unsafe { bind_open(h, n) };\n  return rc == 0 && h.value !== null && n.value > 0;\n}\n",
    )
    .unwrap();
    let app_fields = "name: \"app\", version: \"0.1.0\", allowNative: [\"bind\"], dependencies: { bind: { path: \"../bind\" } }";
    std::fs::write(app.join("package.velt"), manifest(app_fields)).unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        "import { opened } from \"bind\";\n\nfunction main() {\n  console.log(opened());\n}\n",
    )
    .unwrap();
    for units in [None, Some("1"), Some("2")] {
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["check"])
            .current_dir(&app)
            .env("NO_COLOR", "1")
            .env("VELT_HOME", dir.path().join("home"))
            .env("VELT_BUILD_CACHE", "off")
            .env_remove("VELT_UNITS_DISK")
            .env_remove("VELT_UNITS_FREEZE");
        match units {
            Some(u) => cmd.env("VELT_UNITS", u),
            None => cmd.env("VELT_UNITS", "off"),
        };
        let out = cmd.output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "VELT_UNITS={units:?}:\n{said}");
    }
}

/// Every std hook is loaded in a build by units, the one that makes an array view among them, and
/// the glue of std code the program never calls converts an `any` to an array (`Response.json`'s
/// headers here). Sema demands no table of views, so no array type is a view type, as in a build
/// with std loaded on demand: lowering called the table's hooks (an internal error).
#[test]
fn a_conversion_in_std_s_glue_makes_no_view_type() {
    let src = "interface M { message: string; hits: number; }
               function main() {
  const m = { message: \"hi\", hits: 1 };
                 console.log(JSON.stringify(m));
                 const r = Response.json({ message: \"a\", hits: 2 });
                 console.log(r.status);
}
";
    assert!(!vir_functions(src, true).is_empty());
}

/// A string's methods called through an `any`: lowering calls std's functions for them by name
/// (std/lang/hooks/any_methods), in a module demanded for an `any` that the program doesn't name,
/// whose own calls by role reach the string modules. Those had no externs and constants in the
/// program built (an internal error).
#[test]
fn a_string_s_methods_through_any_are_built_by_units() {
    for call in ["split(\",\")", "replace(\"a\", \"b\")", "padStart(5)"] {
        let src = format!(
            "function f(x: any) {{
  return x.{call};
}}
             function main() {{
  console.log(f(\"a,b\"));
}}
"
        );
        assert!(!vir_functions(&src, true).is_empty(), "{call}");
    }
}

/// `Proxy` is in every program built by units, and a conversion to a record may make a view
/// with it. Sema demands no table of views for `JSON.parse` into one, so it makes none, as in
/// a build with std loaded on demand: lowering looked the object up in the table (an internal
/// error).
#[test]
fn a_parsed_record_makes_no_view() {
    let src = include_str!("../../../tests/golden/lang/json_parse_three_state_record.velt");
    assert!(!vir_functions(src, true).is_empty());
}

/// The table of functions' properties is checked in every build by units; a program that compares
/// functions and writes nothing through `any` has none to release at its end (an internal error).
#[test]
fn a_program_that_compares_functions_releases_no_properties() {
    let src = include_str!("../../../tests/golden/lang/module_const_identity.velt");
    assert!(!vir_functions(src, true).is_empty());
}

/// `velt build --emit vir` by units of `src` in `dir`, std's unit kept in `dir/units`. The build
/// makes std's unit when none on disk serves it (`VELT_UNITS_MAKE`): without it a cold build by
/// units is a whole-program build, and cold would equal warm only as whole-program does.
fn vir_by_units(dir: &std::path::Path, src: &str) -> String {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit", "vir", "main.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A build by units lowers the same program whether std's unit comes from disk (warm) or the
/// build made it (cold), and loads the std modules a load of the program alone has. The
/// program's load has `velt/ffi` (the heap hooks import it), whose re-exports nothing asks a
/// name of; std's unit on disk keeps every import of its source, and with those the modules the
/// program loads included `std/ffi`'s, so `Number(x)`'s text dispatch over classes listed
/// `CString`, `NativeCallback` and `Out` warm only (their names renumbered the statics). A cold
/// build loads all of std, whose load resolves the re-exports std's other modules ask names of:
/// a parsed value converted to `any` then had a larger text dispatch cold (`anyString`,
/// `anyPrimitive`) than warm and whole-program.
#[test]
fn a_build_by_units_lowers_the_same_program_warm_and_cold() {
    let number =
        "function f(x: any): number {\n  return Number(x);\n}\nconsole.log(f(1), f(\"2\"));\n";
    let parsed = "type T = { a: number[] };\nconst o = JSON.parse(\"{\\\"a\\\":[1,2]}\") as T;\nconst v: any = o;\nconsole.log(String(v.a));\n";
    for src in [number, parsed] {
        let dir = test_dir::TestDir::new();
        let cold = vir_by_units(dir.path(), src);
        let warm = vir_by_units(dir.path(), src);
        for class in ["CString", "NativeCallback", "Out"] {
            let named = format!("\"{class}\"");
            assert!(!cold.contains(&named), "cold names {class}:\n{src}");
            assert!(!warm.contains(&named), "warm names {class}:\n{src}");
        }
        let lines = |v: &str| v.lines().count();
        assert!(
            cold == warm,
            "the VIR differs warm and cold ({} and {} lines):\n{src}",
            lines(&cold),
            lines(&warm)
        );
    }
}
