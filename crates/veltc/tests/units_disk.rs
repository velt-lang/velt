//! Which programs std's unit on disk serves (`VELT_UNITS=2` with `VELT_UNITS_DISK`, velt_sema
//! `units::disk`, #2943): a program that leaves std's check as it is keeps std's unit from its
//! check and loads it in the next one, also when it writes keys directly (`o[k] = v`) or declares
//! a class named as one of std's.

mod no_window;
mod test_dir;

/// `velt check` of `src` by units with std's unit kept in `disk`: whether it passed, and its
/// stderr.
fn check_on_disk(disk: &std::path::Path, src: &str) -> (bool, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), said)
}

/// The units in `disk`.
fn units_in(disk: &std::path::Path) -> usize {
    (std::fs::read_dir(disk).into_iter().flatten().flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == "unit"))
        .count()
}

/// A program that writes an element by a variable index (a direct write of a key, which only
/// std's checks of `defineProperty` calls read, and std has none) and declares a class named as
/// std's regex `Parser` (a name std's overload rewrite never looks up) keeps std's unit, and the
/// next check loads it. Before, either refused the unit, so nearly every program checked std
/// again (todo-api through its packages' classes and index writes).
#[test]
fn a_program_with_index_writes_and_a_class_named_as_std_s_loads_std_s_unit() {
    let src = r#"
class Parser {
  n = 0;
  next(): number {
    this.n += 1;
    return this.n;
  }
}

function main() {
  const xs: number[] = [0, 0];
  const i = 1;
  xs[i] = new Parser().next();
  console.log(xs[1]);
}
"#;
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, src);
    assert!(ok, "{said}");
    assert!(!said.contains("not kept on disk"), "{said}");
    assert_eq!(units_in(&disk), 1, "{said}");
    let (ok, said) = check_on_disk(&disk, src);
    assert!(ok, "{said}");
    assert!(said.contains("std's unit loaded from disk"), "{said}");
}

/// A program that does change std's check still says why it neither loads nor keeps std's unit.
#[test]
fn a_program_that_shapes_std_says_why_it_keeps_no_unit() {
    let src = "function f(x: number): number;\nfunction f(x: number): number {\n  return x;\n}\n\
               function main() {\n  console.log(f(1));\n}\n";
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, src);
    assert!(ok, "{said}");
    assert!(
        said.contains("std's unit not kept on disk: the program has overloads"),
        "{said}"
    );
    assert_eq!(units_in(&disk), 0, "{said}");
}
