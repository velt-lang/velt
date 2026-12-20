//! A `NativeCallback`'s misuse stops the program, naming where the callback was made (#4633).

use super::native::{check, LIB};

/// `"lib.velt:<line>:<col>)"` of the `new NativeCallback` in the helper's function `name`
/// (`LIB`), which a stop of its misuse names (#4633), before the panic's own location.
fn made_in(name: &str) -> String {
    let lines: Vec<&str> = LIB.lines().collect();
    let start = (lines.iter())
        .position(|l| l.starts_with(&format!("export function {name}(")))
        .unwrap_or_else(|| panic!("no function {name} in LIB"));
    let (i, l) = (lines.iter().enumerate().skip(start))
        .find(|(_, l)| l.contains("new NativeCallback"))
        .unwrap_or_else(|| panic!("no NativeCallback in {name}"));
    let col = l.find("new NativeCallback").unwrap_or(0) + 1;
    format!("lib.velt:{}:{col})", i + 1)
}

#[test]
fn misuse_stops_the_program_with_a_message() {
    for (call, message, made) in [
        (
            "callAfterDispose()",
            "C called a NativeCallback after it was disposed: C must stop calling it first (the NativeCallback made at ",
            "callAfterDispose",
        ),
        (
            "reenter()",
            "was called again while it ran on the same thread (its closure called C, which called it): the second call would share the first one's captures (the NativeCallback made at ",
            "reenter",
        ),
        (
            "mapOnCThread(1, (x) => x)",
            "a C thread called a NativeCallback whose function returns a value: only a `void` one is queued to the program, and one made with `{ thread: \"any\" }` runs on C's thread (the NativeCallback made at ",
            "mapOnCThread",
        ),
    ] {
        let main = format!("import {{ callAfterDispose, mapOnCThread, reenter }} from \"h\";\n\nfunction main() {{\n  console.log({call});\n}}\n");
        let site = made_in(made);
        for out in check(&main, 101) {
            assert!(out.contains(message), "{call}:\n{out}");
            let line = out.lines().find(|l| l.contains(message)).unwrap_or("");
            assert!(line.contains(&site), "{call}: wants {site}:\n{out}");
        }
    }
}

/// A stale pair C calls after another callback took the disposed one's slot names no site,
/// never the new callback's (callback_sites.velt checks the slot's generation).
#[test]
fn a_stale_callback_s_stop_names_no_other_callback_s_site() {
    let main = "import { callAfterReuse } from \"h\";\n\nfunction main() {\n  console.log(callAfterReuse());\n}\n";
    for out in check(main, 101) {
        assert!(
            out.contains(
                "C called a NativeCallback after it was disposed: C must stop calling it first"
            ),
            "{out}"
        );
        assert!(!out.contains("made at"), "{out}");
    }
}
