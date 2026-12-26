//! What a body of std's unit takes for granted of the methods it calls (velt_sema
//! `ownership/by_program.rs`). By units std's bodies are checked before the program, whose classes
//! may override those methods, as its functions, listeners and conversions may do anything: a body
//! holds what they may replace, hands over closures they may keep, and concludes nothing from std's
//! own method. Each program below overrides what the std module beside it calls, in the ways that
//! module names; it prints what Node prints, and gives back all its memory.
//!
//! The std these run against is a copy with those modules, since std has few such calls today.

mod no_window;
mod std_copy;
mod test_dir;

use std::path::{Path, PathBuf};

/// A std module, the program that overrides its methods, and what Node prints.
macro_rules! set {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("units_overrides/", $name, ".std.velt")),
            include_str!(concat!("units_overrides/", $name, ".velt")),
            include_str!(concat!("units_overrides/", $name, ".out")),
        )
    };
}

const SETS: [(&str, &str, &str, &str); 7] = [
    // A value of a field held while the override replaces the field.
    set!("held"),
    // The same in the loops over a list and by index.
    set!("loops"),
    // A closure or an object given to an override that keeps it.
    set!("kept"),
    // An argument held by the caller of the function that calls the override.
    set!("lent"),
    // A field, a list and an object changed in place, and what an override gives.
    set!("changed"),
    // Which method runs, what it throws, and when what it promises is there.
    set!("concluded"),
    // The same under a lock.
    set!("locked"),
];

/// A copy of std with the modules `modules` (name, source), and a directory for std's unit.
fn std_with(dir: &Path, modules: &[(&str, &str)]) -> PathBuf {
    let copy = std_copy::with_probe(dir, "/** Nothing. */\nexport const NONE = 0;\n");
    for (name, source) in modules {
        std::fs::create_dir_all(copy.join(name)).unwrap();
        std::fs::write(copy.join(name).join("index.velt"), source).unwrap();
    }
    copy
}

/// `velt <args>` in `dir` by units, std being `std`: whether it went well, its output and errors.
fn velt(dir: &Path, std: &Path, args: &[&str]) -> (bool, String, String) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", dir.join("unit"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_DEBUG_ALLOC", "1")
        .env("VELT_RC_STATS", "1")
        .output()
        .unwrap();
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).replace("\r\n", "\n");
    (out.status.success(), text(out.stdout), text(out.stderr))
}

/// Runs every program, with `options`.
fn run_all(options: &[&str]) {
    let dir = test_dir::TestDir::new();
    let modules: Vec<(&str, &str)> = SETS.iter().map(|s| (s.0, s.1)).collect();
    let std = std_with(dir.path(), &modules);
    let mut wrong = vec![];
    for (name, _, program, node) in SETS {
        let file = format!("{name}.velt");
        std::fs::write(dir.path().join(&file), program).unwrap();
        let args: Vec<&str> = (["run"].iter().chain(options)).copied().collect();
        let (ok, printed, errors) = velt(dir.path(), &std, &[&args[..], &[&file]].concat());
        if !ok || printed != node {
            wrong.push(format!(
                "{name}: printed\n{printed}where Node prints\n{node}{errors}"
            ));
        }
        // `blocks=<freed>/<allocated>`. The closure of `reenter` holds itself, by units as in a whole build.
        let freed = (errors.lines())
            .filter_map(|l| l.split_once("blocks=")?.1.split_once('/'))
            .all(|(a, b)| a == b);
        if !freed && name != "lent" {
            wrong.push(format!("{name}: not all memory was given back: {errors}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn std_s_bodies_run_a_program_s_overrides_as_node_does() {
    run_all(&[]);
}

#[test]
fn std_s_bodies_run_a_program_s_overrides_as_node_does_in_a_release_build() {
    run_all(&["--release"]);
}

/// The errors of a check whose std has `body` in a class a program can extend.
fn errors_of_std(body: &str) -> String {
    let dir = test_dir::TestDir::new();
    let source = format!(
        "const TABLE: number[] = [1, 2, 3];\n/** A list. */\nexport class Base {{\n  \
         items: string[] = [];\n  fill(xs: number[]): void {{}}\n  {body}\n}}\n"
    );
    let std = std_with(dir.path(), &[("wrong", &source)]);
    std::fs::write(dir.path().join("main.velt"), "console.log(1);\n").unwrap();
    velt(dir.path(), &std, &["check", "main.velt"]).2
}

/// A table is read-only data, which an override given it could not change.
#[test]
fn std_gives_no_table_to_a_method_a_program_may_write() {
    let errors = errors_of_std("table(): void { this.fill(TABLE); }");
    assert!(
        errors.contains("cannot pass module constant `TABLE` to a method that a program may write"),
        "{errors}"
    );
    let errors = errors_of_std("table(): void { this.fill(TABLE.slice()); }");
    assert!(!errors.contains("error"), "{errors}");
}

/// What an override gives may be a value it keeps, so std converts none of them as a new one.
#[test]
fn std_takes_no_value_an_overridable_method_gives_for_a_new_one() {
    let body = "mine(): string[] { return [\"a\"]; }\n  \
                wide(): (string | number)[] { const w: (string | number)[] = this.mine(); return w; }";
    let errors = errors_of_std(body);
    assert!(errors.contains("error"), "{errors}");
    // Of a class's own private method it may.
    let errors = errors_of_std(&body.replace("mine", "#mine"));
    assert!(!errors.contains("error"), "{errors}");
}

/// A loop that std's own code gets wrong is refused when the unit is made.
#[test]
fn a_loop_whose_list_std_itself_replaces_is_refused_in_the_unit() {
    let body = "all(): void { for (const x of this.items) { this.items = [x]; } }";
    let errors = errors_of_std(body);
    assert!(
        errors.contains("while a `for...of` loop iterates over `this.items`"),
        "{errors}"
    );
}
