//! A loop that never ends makes its generators anew each round, and each is of the version there is by then.

use super::*;

/// The loops: over a generator, over one that hands on another's values (`yield*`) for ever, and over an async one.
const LOOPS: [(&str, &str); 3] = [
    (
        "for of",
        "async function run() { while (true) { for (const s of part()) show(s); await sleep(5); } }",
    ),
    (
        "yield*",
        "function* whole(): Generator<string> { while (true) { yield* part(); } }
async function run() { for (const s of whole()) { show(s); await sleep(5); } }",
    ),
    (
        "for await",
        "async function* later(): AsyncGenerator<string> { while (true) { yield* part(); await sleep(5); } }
async function* once(): AsyncGenerator<string> { for (const s of part()) yield s; }
async function run() {
  while (true) { for await (const s of once()) show(s); for await (const s of later()) { show(s); break; } await sleep(5); }
}",
    ),
];

#[test]
fn a_loop_under_way_makes_generators_of_the_newest_version() {
    for (how, run) in LOOPS {
        let program = |by: usize| {
            // (Another state each time: one more variable is kept over a `yield`.)
            let kept: String = (0..by)
                .map(|i| format!("const k{i} = \"k\" + n; "))
                .collect();
            let uses: String = (0..by).map(|i| format!("n += k{i}.length; ")).collect();
            format!(
                "let last = \"\", ends = 0;
function show(s: string): void {{ if (s !== last) {{ last = s; console.log(s); }} }}
function* part(): Generator<string> {{
  let n = 0;
  {kept}
  try {{ yield \"p{by}\"; {uses} if (n < 0) yield \"never\"; }} finally {{ ends += 1; }}
}}
{run}
async function main() {{ await run(); }}
"
            )
        };
        let dir = TestDir::new();
        let path = dir.path().join("main.velt");
        save(&path, program(0));
        let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEBUG_ALLOC", "1")]);
        let ok = |r: Result<(), String>| r.unwrap_or_else(|e| panic!("{how}: {e}"));
        ok(dev.wait_stdout(Mark::default(), "p0"));
        for by in [1, 3, 2, 0] {
            let mark = dev.mark();
            save(&path, program(by));
            ok(dev.wait_stdout(mark, &format!("p{by}")));
            ok(dev.wait_stderr(mark, "velt dev: hot-swapped").map(drop));
        }
        let said = dev.stderr_since(Mark::default());
        let bad = ["velt dev: restarted (", "exited", "alloc:"];
        assert!(
            !said.iter().any(|l| bad.iter().any(|b| l.contains(b))),
            "{how}: {said:?}"
        );
    }
}
