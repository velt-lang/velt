//! An `Error` may hold a `cause` of type `unknown`, which may be any value of the program. In a
//! program that gives no error one, nothing pays for it: what may hold an error is dropped, cloned
//! and put behind a `shared<T>` as if errors had no such field (bench/abort_signal/live makes no
//! error at all, and ran 9% more instructions). One error with a cause, and all of it is needed.

mod no_window;
mod test_dir;

/// A value that may hold an error, dropped, cloned and handed to a task (without one, the program
/// has no map of copies).
const CLONED: &str = r#"
class Held {
  failed: Error | null = null;
  n: i32 = 1;
}

function copied(h: Held): Held {
  return h.clone();
}

async function sent(h: Held): Promise<i32> {
  return h.n;
}

async function main() {
  const h = new Held();
  h.failed = new Error("x"/* cause */);
  const c = copied(h);
  c.n = 2;
  console.log(h.n, c.n, h.failed.message, await spawn(sent(h)));
}
main();
"#;

/// Signals, whose reason is an error: each keeps it behind a `shared<T>`.
const SHARED: &str = r#"
function main() {
  const a = new AbortController();
  const any = AbortSignal.any([a.signal]);
  any.throwIfAborted();
  console.log(any.aborted, new Error("x"/* cause */).message);
}
main();
"#;

/// The debug VIR of `src`.
fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Whether a function of `vir` whose first line has `name` has a line with `what`.
fn has(vir: &str, name: &str, what: &str) -> bool {
    let body: Vec<&str> = (vir.lines())
        .skip_while(|l| !(l.starts_with("fn#") && l.contains(name)))
        .take_while(|l| *l != "}")
        .collect();
    assert!(!body.is_empty(), "no `{name}`");
    body.iter().any(|l| l.contains(what))
}

#[test]
fn a_program_without_a_cause_pays_nothing_for_it() {
    for (cause, pays) in [("", false), (", { cause: 1 }", true)] {
        let v = vir(&CLONED.replace("/* cause */", cause));
        // Drops: how deep they nest is counted only where they may.
        let error = "_Gobjdrop_33std_2fprelude_2ferrors_3a_3aError(";
        assert_eq!(has(&v, error, "velt_tls_get_"), pays, "drop{cause}");
        // `clone()`: a map of the objects copied, for a value that may hold itself.
        let map = "_V3stdP4langP5hooksP8transferN";
        assert_eq!(has(&v, "_V6copied(", map), pays, "clone{cause}");
        // `shared<T>`: its value is searched for closures only where it may hold one.
        let v = vir(&SHARED.replace("/* cause */", cause));
        let checked = (v.lines())
            .any(|l| l.starts_with("fn#") && l.contains("_Gmanycheck_") && l.contains("SignalObj"));
        assert_eq!(checked, pays, "shared{cause}");
    }
}
