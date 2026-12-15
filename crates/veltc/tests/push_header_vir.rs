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

/// The release VIR of `program`.
fn release_vir(program: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), program).unwrap();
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
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The lines that grow a buffer of bytes, of the program's own functions but `encoded`.
fn grows() -> Vec<String> {
    let vir = release_vir(PROGRAM);
    let own = ["velt_main(", "_V4main(", "_V5codes("];
    let ours = |f: &&str| {
        let head = f.lines().next().unwrap_or_default();
        own.iter().any(|o| head.contains(o))
    };
    (vir.split("\nfn#").filter(ours))
        .flat_map(|f| f.lines())
        .filter(|l| l.contains("realloc(") && l.contains(" 1_u64, "))
        .map(|l| l.trim().to_string())
        .collect()
}

#[test]
fn the_header_of_an_array_an_inlined_callee_returns_is_in_locals() {
    let lines = grows();
    assert!(!lines.is_empty(), "no push grows");
    assert!(lines.iter().all(|l| l.contains("realloc(_")), "{lines:#?}");
}

/// std's `shortPath` (the JSON reader's error paths) pushes into an array of its own in a loop:
/// the push's grown path names it again (`this = starts`), the only thing that kept it on the heap
/// (no copy of it joins another pointer). Its header is in locals: no array object is allocated.
#[test]
fn an_array_only_named_again_in_a_loop_is_in_locals() {
    let program = "function main() {
      const v = JSON.parseValue(`[{\"id\":1}]`);
      console.log(v.at(0)?.get(\"id\")?.asNumber() ?? 0);
    }";
    let vir = release_vir(program);
    let body = (vir.split("\nfn#"))
        .find(|f| f.lines().next().is_some_and(|h| h.contains("N9shortPath")))
        .unwrap_or_else(|| panic!("no shortPath in:\n{vir}"));
    assert!(body.contains("realloc("), "{body}");
    assert!(!body.contains("velt_heap_alloc(32_u64"), "{body}");
}
