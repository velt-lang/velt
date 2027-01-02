//! `velt dev`: a save that takes a `throw` out of a function, or puts one in, while the one that calls it may
//! throw by something else all the same. How the function gives its result is another then, and nobody else's
//! answer is: its code and its callers' must go by the same one.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::Dev;
use test_dir::TestDir;

/// Each result type: its name, what the function does before it returns, what it returns of `k`, and how `v` of
/// it is shown.
const RESULTS: [[&str; 4]; 8] = [
    ["number", "", "k + 1", "`${v}`"],
    [
        "number",
        "const r = k * 7; seen.push(r); let z = 0; for (const s of seen) z += s * 0;",
        "r + z",
        "`${v}`",
    ],
    ["string", "", "`s${k}`", "v"],
    ["boolean", "seen.push(k);", "seen.length > 0", "`${v}`"],
    ["i32", "seen.push(k);", "7", "`${v}`"],
    ["{ a: number }", "seen.push(k);", "{ a: k }", "`${v.a}`"],
    ["number[]", "", "[k, 5]", "v.join()"],
    [
        "string | null",
        "seen.push(k);",
        "k > 3 ? null : \"v\"",
        "`${v}`",
    ],
];

/// The ways to write the function, each called by a function of its own.
const FORMS: [&str; 6] = [
    "closure",
    "method",
    "getter",
    "async",
    "passed on",
    "generic",
];

/// The program for a result type, in which the function of the form `throws` throws.
fn program([ty, first, value, shown]: [&str; 4], throws: Option<usize>) -> String {
    let body = |form: usize| {
        let line = "if (k > 0) throw new Error(\"gone\"); ";
        let throw = if throws == Some(form) { line } else { "" };
        format!("{throw}{first} return {value};")
    };
    let [closure, method, getter, late, passed, generic] = [0, 1, 2, 3, 4, 5].map(body);
    format!(
        "const seen: number[] = [];
function boom(n: number): void {{ if (n > 3) throw new Error(\"boom\"); }}
function other(n: number): string {{ boom(n); return ` ${{n}}`; }}
function show(v: {ty}): string {{ return {shown}; }}
class Of {{
  constructor(public k: number) {{}}
  give(k: number): {ty} {{ {method} }}
  get own(): {ty} {{ const k = this.k; {getter} }}
}}
async function late(k: number): Promise<{ty}> {{ {late} }}
function pass(k: number, f: (k: number) => {ty}): {ty} {{ return f(k); }}
function made<T>(x: T, k: number): {ty} {{ const all: T[] = [x]; seen.push(all.length); {generic} }}
function byClosure(n: number): string {{ const near = (k: number): {ty} => {{ {closure} }}; return show(near(n)) + other(1); }}
function byMethod(n: number): string {{ return show(new Of(n).give(n)) + other(2); }}
function byGetter(n: number): string {{ return show(new Of(n).own) + other(3); }}
async function byAsync(n: number): Promise<string> {{ return show(await late(n)) + other(1); }}
function byPassed(n: number): string {{ return show(pass(n, (k) => {{ {passed} }})) + other(2); }}
function byGeneric(n: number): string {{ return show(made(\"x\", n)) + other(3); }}
function told(f: () => string): string {{ try {{ return f(); }} catch (e) {{ return (e as Error).message; }} }}
let last = \"\";
async function round(): Promise<void> {{
  const late = await byAsync(1).catch((e) => (e as Error).message);
  const all = [told(() => byClosure(1)), told(() => byMethod(1)), told(() => byGetter(1)), late, told(() => byPassed(1)), told(() => byGeneric(1))];
  const now = all.join(\" | \");
  if (now !== last) {{ last = now; console.log(now); }}
}}
setInterval(() => {{ void round(); }}, 10);
"
    )
}

/// For each result type, `throw` put into one form after the other and taken out again, in one program: the others
/// show what they showed.
#[test]
fn a_throw_put_in_and_taken_out_leaves_every_result_right() {
    let each = |result: [&str; 4]| {
        let dir = TestDir::new();
        let put = |text: &str| {
            std::fs::write(dir.path().join("t.tmp"), text).expect("written");
            std::fs::rename(dir.path().join("t.tmp"), dir.path().join("main.velt"))
                .expect("renamed");
        };
        let value = match result {
            [_, "", "k + 1", _] => "2",
            [_, _, "r + z", _] | [_, _, "7", _] => "7",
            ["string", ..] => "s1",
            ["boolean", ..] => "true",
            ["{ a: number }", ..] => "1",
            ["number[]", ..] => "1,5",
            _ => "v",
        };
        let shows = |throws: Option<usize>| -> String {
            let one = |form: usize| match throws == Some(form) {
                true => "gone".to_string(),
                false => format!("{value} {}", form % 3 + 1),
            };
            (0..FORMS.len()).map(one).collect::<Vec<_>>().join(" | ")
        };
        put(&program(result, None));
        let dev = Dev::start_with_env(dir.path(), &["-v"], &[]);
        (dev.wait_stdout(dev.mark(), &shows(None))).unwrap_or_else(|e| panic!("{result:?}: {e}"));
        for (form, name) in FORMS.iter().enumerate() {
            for throws in [Some(form), None] {
                let mark = dev.mark();
                put(&program(result, throws));
                (dev.wait_stdout(mark, &shows(throws)))
                    .unwrap_or_else(|e| panic!("{result:?}, {name}, {throws:?}: {e}"));
            }
        }
    };
    let (a, b) = RESULTS.split_at(4);
    std::thread::scope(|s| {
        s.spawn(|| a.iter().copied().for_each(each));
        b.iter().copied().for_each(each);
    });
}
