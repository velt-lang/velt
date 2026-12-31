//! What an edit leaves of std without a use stays for the values that still call it, and the program goes on
//! (docs/internals/design/hot-reload.md, "Code nobody uses any more").

use super::*;

const RESTARTED: &str = "velt dev: restarted (";

/// Values made by `make`'s body are held, and shown again and again.
fn program(body: &str) -> String {
    format!(
        "const held: any[] = [];
const errors: Error[] = [];
function own(): string {{ return \"own\"; }}
const kept = own;
function less(a: number, b: number): number {{ return a - b; }}
const order = less;
function make(step: number): string {{
  const out: string[] = [];
  {body}
  return out.join(\"+\");
}}
function shown(): string {{
  return held.length + \" \" + errors.map((e) => e.message + [e, e].length).join(\"|\") + kept() + order(2, 1);
}}
async function main() {{
  let last = \"\";
  while (true) {{
    const now = make(held.length) + \" \" + shown();
    if (now !== last) {{ last = now; console.log(now); }}
    await sleep(5);
  }}
}}
"
    )
}

/// Uses of std taken out and put back: swapped in, all of it, with what was made before still there.
#[test]
fn what_std_has_no_use_for_any_more_stays_for_old_values() {
    let dir = TestDir::new();
    let path = dir.path().join("main.velt");
    let uses = "if (errors.length == 0) { try { throw new RangeError(\"far\"); } catch (e) { errors.push(e as Error); } }
  const s = [2.5, 1]; s.sort(less); out.push(s.join(\"/\"));
  const m = new Map<number, boolean>([[1.5, true]]); out.push(String(m.size));";
    save(&path, program(uses));
    let env = [("VELT_DEBUG_ALLOC", "1")];
    let dev = Dev::start_with_env(dir.path(), &["-v"], &env);
    dev.wait_stdout(Mark::default(), "1/2.5+1 0 far2own1")
        .unwrap();
    let plain = |text: &str| format!("out.push(\"{text}\");");
    let (first, second) = (plain("first"), plain("second"));
    for (body, prints) in [
        (first.as_str(), "first 0 far2own1"),
        (uses, "1/2.5+1 0 far2own1"),
        (second.as_str(), "second 0 far2own1"),
        (uses, "1/2.5+1 0 far2own1"),
    ] {
        let mark = dev.mark();
        save(&path, program(body));
        (dev.wait_stdout(mark, prints)).unwrap_or_else(|e| panic!("{e}"));
        dev.wait_stderr(mark, "velt dev: hot-swapped")
            .unwrap_or_else(|e| panic!("{e}"));
        let said = dev.stderr_since(mark);
        for bad in [RESTARTED, "alloc:"] {
            assert!(!said.iter().any(|l| l.contains(bad)), "{prints}: {said:?}");
        }
    }
    let said = dev.stderr_since(Mark::default());
    assert!(
        said.iter().any(|l| l.contains("of earlier versions stay")),
        "{said:?}"
    );
}
