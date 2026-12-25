//! `t.next = t = new N()` keeps the old owner for the store and gives it back: no object of the
//! goldens `assign_owner_first` and `assign_owner_closure` is left. (Stored into the new object,
//! its own field would keep it alive for good.)

use std::path::Path;

mod no_window;
mod test_dir;

/// The blocks the program `file` in `dir` makes and frees.
fn blocks(dir: &Path, file: &str) -> (u64, u64) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", file])
        .current_dir(dir)
        .env("VELT_RC_STATS", "1")
        .output()
        .expect("run velt");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let blocks = (err.split_whitespace())
        .find_map(|w| w.strip_prefix("blocks="))
        .expect("the block counts");
    let (made, freed) = blocks.split_once('/').expect("made/freed");
    (made.parse().unwrap(), freed.parse().unwrap())
}

fn assert_all_freed(golden: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (made, freed) = blocks(&root, golden);
    assert!(made > 0);
    assert_eq!(made, freed);
}

/// `q` stays inline in its variable where the call on the right can't replace it: called through
/// a module's `const` arrow, itself or in an object literal, or std's `parseInt`, it costs no
/// block more than a `function` does.
#[test]
fn an_owner_the_call_leaves_alone_is_no_object_of_its_own() {
    let made = |callee: &str, call: &str| {
        let dir = test_dir::TestDir::new();
        let program = format!(
            "let q = {{ v: 1, w: 2 }};
{callee}
function run(): number {{
  let t = 0;
  for (let i = 0; i < 100; i++) {{
    q.v = {call};
    if (i % 5 === 0) q = {{ v: 0, w: 0 }};
    t += q.v;
  }}
  return t;
}}
if (run() === 0) throw new Error();
"
        );
        std::fs::write(dir.path().join("main.velt"), program).unwrap();
        blocks(dir.path(), "main.velt").0
    };
    let function = made("function g(i: number): number { return i % 11; }", "g(i)");
    let arrow = made("const g = (i: number): number => i % 11;", "g(i)");
    let std = made("", "parseInt(\"7\")");
    let object = made(
        "const g = (i: number): number => i % 11; const ops = { in: { g } };",
        "ops.in.g(i)",
    );
    assert!(
        arrow <= function + 1,
        "{arrow} blocks, {function} with a function"
    );
    assert!(
        object <= function + 2,
        "{object} blocks, {function} with a function"
    );
    assert!(
        std <= function + 1,
        "{std} blocks, {function} with a function"
    );
}

#[test]
fn no_object_of_a_chained_assignment_is_left() {
    assert_all_freed("tests/golden/lang/assign_owner_first.velt");
}

#[test]
fn no_object_of_an_owner_a_function_assigns_is_left() {
    assert_all_freed("tests/golden/lang/assign_owner_closure.velt");
}
