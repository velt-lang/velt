//! An array a function fills with `push` and returns, inlined into a function whose errors leave
//! through its result (#4172): its header is in locals, though the `Result` it was returned in
//! has one payload local for the array and the error, and the error's path stores that.
//!
//! The check: in the release VIR the grown path of `codes`' push takes the buffer from a local,
//! not from a header on the heap (`realloc((*p as array).0, …)`).

mod no_window;
mod test_dir;

const PROGRAM: &str = r#"import { args, readLineSync } from "velt/process";

function codes(): u8[] {
  const seq: u8[] = [];
  for (;;) {
    const line = readLineSync();
    if (line == null) {
      break;
    }
    for (let i: usize = 0; i < line.length; i++) {
      seq.push(((line.charCodeAt(i as i64) as u8) >> 1) & 3);
    }
  }
  return seq;
}

function encoded(): u8[] {
  const enc = new TextEncoder();
  const seq: u8[] = [];
  for (;;) {
    const line = readLineSync();
    if (line == null) {
      break;
    }
    const b = enc.encode(line);
    for (let i: usize = 0; i < b.length; i++) {
      seq.push(b[i] as u8);
    }
  }
  return seq;
}

function main() {
  if (args()[0] == "encode") {
    console.log(`${encoded().length}`);
    return;
  }
  console.log(`${codes().length}`);
}
"#;

/// The line of `velt_main` that grows a buffer of bytes.
fn grows() -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let vir = String::from_utf8_lossy(&out.stdout).into_owned();
    let main = (vir.split("\nfn#"))
        .find(|f| f.lines().next().unwrap_or_default().contains("velt_main("))
        .expect("the program has an entry");
    let grows: Vec<&str> = (main.lines())
        .filter(|l| l.contains("realloc(") && l.contains(" 1_u64, "))
        .collect();
    assert_eq!(grows.len(), 1, "{grows:#?}");
    grows[0].trim().to_string()
}

#[test]
fn the_header_of_an_array_an_inlined_callee_returns_is_in_locals() {
    let line = grows();
    assert!(line.contains("realloc(_"), "{line}");
}
