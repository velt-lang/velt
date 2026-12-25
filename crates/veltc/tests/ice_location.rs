//! An internal compiler error says where in the program the compiler was: the function and its line
//! (velt_common `ice`, veltc `driver/pipeline.rs`). The error is made with a copy of std in which the
//! function that writes an integer into a text has another name than lowering knows it by.

use std::path::Path;

mod no_window;
mod std_copy;
mod test_dir;

const MAIN: &str = "\
function quiet(): string {
  return \"fine\";
}

class Counter {
  n: i64 = 0;
  text(step: i64): string {
    this.n += step;
    if (this.n > 1) {
      return `n = ${this.n}`;
    }
    return quiet();
  }
}

console.log(new Counter().text(2));
";

const ASYNC: &str = "\
async function load(i: i64): Promise<string> {
  await Promise.resolve();
  return `v${i}`;
}

console.log(await load(2));
";

const SECRET: &str = "\
type User = { name: string; id: i64; role: \"s3cret\" | \"b\" };
const u: User = { name: \"x\", id: 3, role: \"b\" };
console.log(u);
";

/// Gives `name` another one in every file under `dir`.
fn rename(dir: &Path, name: &str, to: &str) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rename(&path, name, to);
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            if text.contains(name) {
                std::fs::write(&path, text.replace(name, to)).unwrap();
            }
        }
    }
}

/// What `velt build` of `main` prints with the std `std`: an internal error, from its note on.
fn notes(dir: &Path, std: &Path, main: &str) -> String {
    let path = dir.join("main.velt");
    std::fs::write(&path, main).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&path)
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(101), "{stderr}");
    let (_, notes) = stderr
        .split_once("ICE: std hook")
        .expect("an internal error");
    let (_, note) = (notes.split_once("= note: while ")).expect("a note of the place");
    note.to_string()
}

#[test]
fn an_internal_error_names_the_function_and_line_it_was_at() {
    let dir = test_dir::TestDir::new();
    let std = std_copy::with_probe(dir.path(), "export const probe = 1;\n");
    rename(&std, "intPush", "integerPushed");
    let first = |main| {
        let notes = notes(dir.path(), &std, main);
        notes.lines().next().unwrap().to_string()
    };
    let note = first(MAIN);
    assert!(note.starts_with("lowering `Counter.text`, at "), "{note}");
    assert!(note.ends_with("main.velt:10:7"), "{note}");
    // The body of an async function is lowered as another kind of function.
    let note = first(ASYNC);
    assert!(note.starts_with("lowering `load`, at "), "{note}");
    assert!(note.ends_with("main.velt:3:3"), "{note}");
    // People paste the note into reports: a type is named only when it is declared, as the spelling of
    // another one has the program's string literals in it.
    let said = notes(dir.path(), &std, SECRET);
    assert!(!said.contains("s3cret"), "{said}");
    assert!(said.contains(" of a"), "{said}");
}
