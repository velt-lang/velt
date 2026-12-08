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
        false => cmd.env_remove("VELT_UNITS"),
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
