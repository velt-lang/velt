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

#[test]
fn an_internal_error_names_the_function_and_line_it_was_at() {
    let dir = test_dir::TestDir::new();
    let std = std_copy::with_probe(dir.path(), "export const probe = 1;\n");
    rename(&std, "intPush", "integerPushed");
    let main = dir.path().join("main.velt");
    std::fs::write(&main, MAIN).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&main)
        .current_dir(dir.path())
        .env("VELT_STD", &std)
        .env("VELT_HOME", dir.path().join("home"))
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(101), "{stderr}");
    let (_, notes) = stderr
        .split_once("ICE: std hook")
        .expect("an internal error");
    let note = notes.lines().find(|l| l.contains("= note: while "));
    let note = note.unwrap_or_else(|| panic!("no note:\n{stderr}"));
    assert!(
        note.contains("while lowering `Counter.text`, at "),
        "{note}"
    );
    assert!(note.ends_with("main.velt:10:7"), "{note}");
}
