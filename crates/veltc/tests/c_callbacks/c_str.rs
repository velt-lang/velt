//! `CStr` parameters of callbacks (#2187 step 5): C's `const char *` reaches Velt as a `string`
//! copy, inline, on C's thread, through a `CFunction` and queued to the program.

use super::native::{check, helper_project, modes, run};
use super::*;

/// `CStr` parameters: C's `const char *` reaches the Velt function as a `string` copy, inline
/// on the calling thread, on C's thread (`thread: "any"`) and through a `CFunction`; each copy
/// is dropped after the call (every block given back).
#[test]
fn a_c_str_parameter_reaches_velt_as_a_string() {
    let main = r#"import { channel } from "velt/sync";
import { logLines, logOnCThread, namesLength } from "h";

function main() {
  const seen = channel<string>(8);
  const sender = seen;
  const total = logLines((level, text) => {
sender.trySend(`${level}:${text}`);
return text.length as i32;
  });
  const got: string[] = [];
  while (true) {
const v = seen.tryReceive();
if (v === null) {
  break;
}
got.push(v);
  }
  console.log(got.join(","), total);
  console.log(logOnCThread(), namesLength());
}
"#;
    for out in check(main, 0) {
        assert!(
            out.starts_with("1:hello,2:w\u{f6}rld, a line long enough for the heap 43\n315 9\n"),
            "{out}"
        );
    }
    rc_balanced(main);
}

/// A queued call's `CStr` is copied into its callback's ring on C's thread (C reuses its
/// buffer) and reaches the program as a `string`; rounds of calls wrap around the ring's
/// bytes, and calls whose strings don't fit in what is left are dropped and counted.
#[test]
fn a_queued_call_s_c_str_reaches_the_program_as_a_string() {
    let main = r#"import { channel } from "velt/sync";
import { teller, tellOnCThread } from "h";

async function main() {
  const seen = channel<string>(16);
  const sender = seen;
  const cb = teller((i, text) => {
sender.trySend(`${i}=${text.length}:${text.substring(0, 6)}`);
  }, 128);
  const got: string[] = [];
  for (let round = 0; round < 5; round++) {
tellOnCThread(cb, 2);
for (let k = 0; k < 2; k++) {
  got.push((await seen.receive()) ?? "none");
}
  }
  console.log(got.join(","), cb.dropped);
  cb[Symbol.dispose]();
  const few = channel<string>(16);
  const fewSender = few;
  const small = teller((i, text) => {
fewSender.trySend(`${i}:${text.substring(0, 6)}`);
  }, 64);
  tellOnCThread(small, 4);
  console.log((await few.receive()) ?? "none", small.dropped);
  small[Symbol.dispose]();
}
"#;
    let round = "0=48:line 0,1=48:line 1";
    let rounds = [round; 5].join(",");
    for out in check(main, 0) {
        assert!(
            out.starts_with(&format!("{rounds} 0\n0:line 0 3\n")),
            "{out}"
        );
    }
    rc_balanced(main);
}

/// A `CStr | null` reaches Velt as a `string | null`: `null` for NULL, inline, queued from C's
/// thread and through a `CFunction`; each copy is dropped after the call.
#[test]
fn a_c_str_or_null_parameter_reaches_velt_as_a_string_or_null() {
    let main = r#"import { channel } from "velt/sync";
import { maybeLengths, maybeName, maybeOnCThread } from "h";

async function main() {
  console.log(maybeLengths((text) => (text === null ? -1 : (text.length as i32))), maybeName());
  const seen = channel<string>(8);
  const sender = seen;
  const cb = maybeOnCThread((i, text, more) => {
    sender.trySend(`${i}:${text ?? "null"}/${more ?? "null"}`);
  });
  const got: string[] = [];
  for (let k = 0; k < 3; k++) {
    got.push((await seen.receive()) ?? "none");
  }
  cb[Symbol.dispose]();
  console.log(got.join(","));
}
"#;
    for out in check(main, 0) {
        assert!(
            out.starts_with("-957 -996\n0:null/beta,1:from C's thread, long enough for the heap/null,2:null/null\n"),
            "{out}"
        );
    }
    rc_balanced(main);
}

/// Runs `main` in each build with `VELT_RC_STATS=1`: every block given back, every heap string
/// freed (the `string` copies, counted apart from the blocks), and each retain released.
fn rc_balanced(main: &str) {
    if zig_env::zig("build C sources calling back into Velt").is_none() {
        return;
    }
    let dir = test_dir::TestDir::new();
    helper_project(dir.path(), main);
    for args in modes() {
        let o = run(dir.path(), args, &[("VELT_RC_STATS", "1")]);
        let all = text(&o);
        let report = all.lines().rfind(|l| l.starts_with("rc stats: "));
        let field =
            |n: &str| report.and_then(|r| r.split_whitespace().find_map(|w| w.strip_prefix(n)));
        let (a, f) = field("blocks=")
            .and_then(|b| b.split_once('/'))
            .expect(&all);
        assert_eq!(a, f, "velt {args:?}: blocks allocated/freed:\n{all}");
        assert!(field("alloc=").is_some(), "{all}");
        assert_eq!(
            field("alloc="),
            field("free="),
            "velt {args:?}: heap strings:\n{all}"
        );
        assert_eq!(
            field("retain="),
            field("release="),
            "velt {args:?}: retains:\n{all}"
        );
    }
}

/// A `CStr`'s heap `string` copy through a `CFunction` is dropped once: by the C function after
/// the call when the Velt function only reads it, by the Velt function when it takes it.
#[test]
fn a_c_function_s_c_str_copy_is_dropped_once() {
    let main = r#"import { longNames } from "h";

function main() {
  console.log(longNames());
}
"#;
    for out in check(main, 0) {
        assert!(out.starts_with("108 108\n"), "{out}");
    }
    rc_balanced(main);
}

#[test]
fn a_null_c_str_stops_the_program() {
    for (call, message) in [
        (
            "logNull()",
            "C passed NULL for a `CStr` parameter of a NativeCallback",
        ),
        (
            "logNullAnyThread()",
            "C passed NULL for a `CStr` parameter of a NativeCallback",
        ),
        ("nameNull()", "a `CStr`, through a C function pointer"),
    ] {
        let main = format!("import {{ logNull, logNullAnyThread, nameNull }} from \"h\";\n\nfunction main() {{\n  console.log({call});\n}}\n");
        for out in check(&main, 101) {
            assert!(out.contains(message), "{call}:\n{out}");
        }
    }
}
