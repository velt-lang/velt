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

/// `both` calls `first`, makes the file `go.waits`, waits for the file `go`, and then calls `second`, which is
/// `declared` and called by `call`. What it gives is said on stderr, which is written at once: a line on stdout
/// waits for the worker to go idle, and the next call waits without sleeping, so a worker that finds the timer of
/// `sleep(1)` due already never wrote it.
fn waits_between(go: &Path, declared: &str, call: &str) -> String {
    format!(
        "import {{ existsSync, unlinkSync, writeFileSync }} from \"velt/fs\";
const go = {go:?};
function first(): string {{
  if (go === \"\") throw new Error(\"no\");
  return \"first\";
}}
{declared}
function both(): string {{
  try {{
    const one = first();
    writeFileSync(go + \".waits\", \"\");
    while (!existsSync(go)) {{}}
    unlinkSync(go);
    return one + \" \" + {call};
  }} catch (e) {{
    return \"failed\";
  }}
}}
async function main() {{
  while (true) {{ console.error(both()); await sleep(1); }}
}}
"
    )
}

/// Waits until a call of `both` waits, and lets the next one say so again.
fn until_it_waits(dev: &Dev, go: &Path) {
    let waits = go.with_extension("waits");
    let end = Instant::now() + Duration::from_secs(60);
    while !waits.exists() {
        assert!(
            Instant::now() < end,
            "{:?}",
            dev.stderr_since(Mark::default())
        );
        std::thread::yield_now();
    }
    std::fs::remove_file(waits).unwrap();
}

const SWAPPED: &str = "velt dev: hot-swapped";
const OTHERWISE: &str = "velt dev: restarted (the signature of ";
const PLAIN: &str = "return \"plain\";";
const THROWS: &str = "if (go === \"\") throw new Error(\"no\"); return \"may throw\";";

/// A save that makes a function throw, or no longer, changes how its text comes back. A call that is under way when the
/// save comes goes on with the functions it began with: the one it calls next too.
#[test]
fn a_call_that_is_under_way_calls_the_functions_it_began_with() {
    let dir = TestDir::new();
    let (path, go) = (dir.path().join("main.velt"), dir.path().join("go"));
    let program = |body: &str| {
        let declared = format!("function second(): string {{ {body} }}");
        waits_between(&go, &declared, "second()")
    };
    let texts = [(PLAIN, "plain"), (THROWS, "may throw")];
    save(&path, program(PLAIN));
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEBUG_ALLOC", "1")]);
    let ok = |r: Result<(), String>| r.unwrap_or_else(|e| panic!("{e}"));
    until_it_waits(&dev, &go);
    for turn in 1..5 {
        let ((_, was), (text, is)) = (texts[(turn - 1) % 2], texts[turn % 2]);
        let mark = dev.mark();
        save(&path, program(text));
        ok(dev.wait_stderr(mark, SWAPPED).map(drop));
        for prints in [was, is] {
            std::fs::write(&go, "").unwrap();
            ok(dev.wait_stderr(mark, &format!("first {prints}")).map(drop));
            until_it_waits(&dev, &go);
        }
        let said = dev.stderr_since(mark);
        assert!(!said.iter().any(|l| l.contains(RESTARTED)), "{said:?}");
    }
}

/// Where a class's table or a function value leads to the function, or its result is another type of the same size, no
/// slot of its own helps: the program starts again.
#[test]
fn a_method_or_another_type_of_the_same_size_restarts() {
    let method = |body: &str| {
        format!(
            "class Base {{ second(): string {{ return \"base\"; }} }}
class Over extends Base {{ override second(): string {{ {body} }} }}
const all: Base[] = [new Base(), new Over()];"
        )
    };
    let value = |body: &str| {
        format!(
            "function made(): () => string {{ return () => {{ {body} }}; }}
const all = [made()];"
        )
    };
    let pair = |ty: &str, made: &str| format!("function second(): {ty} {{ return {made}; }}");
    let cases = [
        (
            method(PLAIN),
            method(THROWS),
            "all[all.length - 1].second()",
            "may throw",
        ),
        (value(PLAIN), value(THROWS), "all[0]()", "may throw"),
        // The fields changed round.
        (
            pair("{ x: number, y: string }", "{ x: 1, y: \"a\" }"),
            pair("{ y: string, x: number }", "{ y: \"b\", x: 2 }"),
            "`${second().x}${second().y}`",
            "2b",
        ),
        // A text that may be an error, and one that may be a number.
        (
            format!("function second(): string {{ {THROWS} }}"),
            pair("string | number", "go.length > 0 ? \"text\" : 5"),
            "String(second())",
            "text",
        ),
    ];
    for (before, after, call, prints) in cases {
        let dir = TestDir::new();
        let (path, go) = (dir.path().join("main.velt"), dir.path().join("go"));
        save(&path, waits_between(&go, &before, call));
        let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEBUG_ALLOC", "1")]);
        let ok = |r: Result<(), String>| r.unwrap_or_else(|e| panic!("{after}: {e}"));
        until_it_waits(&dev, &go);
        let mark = dev.mark();
        save(&path, waits_between(&go, &after, call));
        ok(dev.wait_stderr(mark, OTHERWISE).map(drop));
        let said = dev.stderr_since(mark);
        assert!(
            !said
                .iter()
                .any(|l| l.contains(OTHERWISE) && l.contains("_G")),
            "{said:?}"
        );
        until_it_waits(&dev, &go);
        std::fs::write(&go, "").unwrap();
        ok(dev.wait_stderr(mark, &format!("first {prints}")).map(drop));
    }
}

/// A loop that is under way when a save makes the function it calls throw, or no longer, shows every later version of
/// it: such a save restarts, as the loop would go on with the function as it was. The other saves are swapped in.
#[test]
fn a_loop_under_way_calls_the_function_as_it_is_now() {
    let show = "let last = \"\";
function show(s: string): void { if (s !== last) { last = s; console.log(s); } }";
    let round = "try { show(second()); } catch (e) { show(String(e)); }";
    let own =
        format!("{show}\nasync function main() {{ while (true) {{ {round} await sleep(5); }} }}");
    let called = format!(
        "{show}\nasync function run() {{ while (true) {{ {round} await sleep(5); }} }}
async function main() {{ await run(); }}"
    );
    let helper = called.replace("show(second())", "show(helper())").replace(
        "async function run",
        "function helper(): string { return second(); }\nasync function run",
    );
    let generator = format!(
        "{show}\nfunction* all(): Generator<string> {{ while (true) {{ yield second(); }} }}
async function main() {{ for (const s of all()) {{ show(s); await sleep(5); }} }}"
    );
    for (how, rest) in [
        ("main", own),
        ("async", called),
        ("generator", generator),
        ("helper", helper),
    ] {
        let program = |by: usize, throws: bool| {
            let line = if throws {
                "if (limit < 0) throw new Error(\"no\");"
            } else {
                ""
            };
            format!(
                "const limit = [1].length;
function other(): string {{ if (limit < 0) throw new Error(\"no\"); return \"\"; }}
function second(): string {{ {line} return \"r{by}\"; }}
{rest}"
            )
            .replace("show(second())", "show(second() + other())")
            .replace("yield second()", "yield second() + other()")
        };
        let dir = TestDir::new();
        let path = dir.path().join("main.velt");
        save(&path, program(0, false));
        let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEBUG_ALLOC", "1")]);
        let ok = |r: Result<(), String>| r.unwrap_or_else(|e| panic!("{how}: {e}"));
        ok(dev.wait_stdout(Mark::default(), "r0"));
        let saves = [(true, true), (true, false), (false, true), (false, false)];
        for (by, (throws, restarts)) in saves.into_iter().enumerate() {
            let mark = dev.mark();
            save(&path, program(by + 1, throws));
            ok(dev.wait_stdout(mark, &format!("r{}", by + 1)));
            let done = if restarts {
                RESTARTED
            } else {
                "velt dev: hot-swapped"
            };
            ok(dev.wait_stderr(mark, done).map(drop));
        }
    }
}

/// A promise outlives the call that made it, and who holds it reads its result as the function wrote it when that code
/// was compiled. A save after which the function may throw, or can no longer, restarts: also while a loop that awaits it,
/// a held promise or a `Promise.all` has not come to it yet.
#[test]
fn a_promise_is_read_as_it_was_made() {
    let waits = "while (!existsSync(go)) await sleep(1);";
    let awaited = format!(
        "async function both(): Promise<string> {{
  try {{ {waits} return await second(); }} catch (e) {{ return \"caught\"; }}
}}
async function run() {{ while (true) {{ console.log(await both()); await sleep(5); }} }}"
    );
    let held = format!(
        "const made: Promise<string>[] = [];
async function run() {{
  while (true) {{
    made.push(second());
    {waits}
    try {{ console.log(await made.pop()!); }} catch (e) {{ console.log(\"caught\"); }}
    await sleep(5);
  }}
}}"
    );
    let all = format!(
        "async function run() {{
  while (true) {{
    {waits}
    try {{ console.log((await Promise.all([second(), second()]))[1]); }} catch (e) {{ console.log(\"caught\"); }}
    await sleep(5);
  }}
}}"
    );
    let small = format!(
        "async function run() {{
  while (true) {{
    {waits}
    try {{ const s = await second(); console.log(`r${{s.b0}}` + (s.b14 > s.b13 ? \"x\" : \"\")); }}
    catch (e) {{ console.log(\"caught\"); }}
    await sleep(5);
  }}
}}"
    );
    for (how, rest) in [
        ("awaited", awaited),
        ("held", held),
        ("all", all),
        ("fifteen bytes", small),
    ] {
        let dir = TestDir::new();
        let (path, go) = (dir.path().join("main.velt"), dir.path().join("go"));
        let program = |by: usize| {
            let line = match by % 2 {
                1 => "if (limit < 0) throw new Error(\"no\");",
                _ => "",
            };
            // (A tag in front of a value of 15 bytes ends where padding does without it.)
            let bytes: Vec<String> = (0..15).map(|i| format!("b{i}: u8")).collect();
            let given: Vec<String> = (0..15).map(|i| format!("b{i}: {}", by + i)).collect();
            let second = match how {
                "fifteen bytes" => format!(
                    "struct Small {{ {} }}
async function second(): Promise<Small> {{ {line} return {{ {} }}; }}",
                    bytes.join("; "),
                    given.join(", "),
                ),
                _ => format!(
                    "async function second(): Promise<string> {{
  {line} const r = \"x\".repeat(limit);
  return \"r{by}\" + r;
}}"
                ),
            };
            format!(
                "import {{ existsSync }} from \"velt/fs\";
const go = {go:?}, limit = [1].length;
{second}
{rest}
async function main() {{ await run(); }}
"
            )
        };
        save(&path, program(0));
        let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEBUG_ALLOC", "1")]);
        let ok = |r: Result<(), String>| r.unwrap_or_else(|e| panic!("{how}: {e}"));
        ok(dev
            .wait_stderr(Mark::default(), "velt dev: started")
            .map(drop));
        for by in 1..4 {
            let mark = dev.mark();
            save(&path, program(by));
            ok(dev.wait_stderr(mark, RESTARTED).map(drop));
            std::fs::write(&go, "").unwrap();
            ok(dev.wait_stdout(mark, &format!("r{by}x")));
            std::fs::remove_file(&go).unwrap();
            let said = dev.stderr_since(mark);
            assert!(
                !said.iter().any(|l| l.contains("exited")),
                "{how}: {said:?}"
            );
        }
    }
}
