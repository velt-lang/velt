//! A program that collects cycles gives the collector its list of types and closures once, at the start. A save
//! that lowers a closure again makes another list, and is compared by its functions like any other
//! (velt_codegen_cl `dev/kept.rs`): `VELT_DEV_VERIFY=1` compares the whole programs beside it.

use super::*;

/// `ring` whose first closure gives `more` too. (One that captures something else is another closure.)
fn program(more: &str) -> String {
    format!(
        "class Node {{
  next: Node | null = null;
  on: (() => number) | null = null;
  constructor(public name: string) {{}}
}}
let made = 0;
function ring(n: number): number {{
  const a = new Node(\"a\");
  const b = new Node(\"b\");
  a.next = b;
  b.next = a;
  if (a.next === a) return -1;
  const one = n * 2;
  const two = n * 3;
  a.on = () => a.name.length + {more};
  b.on = () => (b.next?.name.length ?? 0) * 10 + one - two;
  return (a.on ?? (() => 0))() + (b.on ?? (() => 0))();
}}
async function main() {{
  while (true) {{
    for (let i = 0; i < 200; i++) {{ made += 1; ring(i); }}
    console.log(`${{ring(2)}} ${{made > 100}}`);
    await sleep(10);
  }}
}}
"
    )
}

#[test]
fn a_save_with_another_list_for_the_collector_swaps_by_its_functions() {
    let dir = TestDir::new();
    save(&dir.path().join("main.velt"), program("1"));
    // (The rings of before hold the closures of before: they are given time.)
    let env = [("VELT_DEV_VERIFY", "1"), ("VELT_DEV_OLD_CODE_MS", "600000")];
    let dev = Dev::start_with_env(dir.path(), &["-v", "--timings"], &env);
    dev.wait_stdout(dev.mark(), "10 true")
        .unwrap_or_else(|e| panic!("{e}"));
    // (Of the first the whole programs may be compared: what the others are compared by is made after a start,
    // when no save waits.)
    let edits = [
        ("n", "11 true"),
        ("one", "13 true"),
        ("two", "15 true"),
        ("one + two", "19 true"),
        ("n * 10", "29 true"),
    ];
    for (i, (more, line)) in edits.into_iter().enumerate() {
        let mark = dev.mark();
        save(&dir.path().join("main.velt"), program(more));
        dev.wait_stdout(mark, line)
            .unwrap_or_else(|e| panic!("{e}"));
        dev.wait_stderr(mark, "velt dev: hot-swapped")
            .unwrap_or_else(|e| panic!("{e}"));
        let said = dev.stderr_since(mark);
        assert!(!said.iter().any(|l| l.contains("ICE")), "{said:?}");
        let whole = said.iter().any(|l| l.contains("facts, whole"));
        assert!(i == 0 || !whole, "{more}: {said:?}");
    }
}
