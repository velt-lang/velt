//! A debug build takes the functions earlier builds compiled (`VELT_KEPT_FUNCTIONS=1`,
//! crates/veltc/src/driver/kept_fns.rs), and is the program a build without them makes.

use std::path::Path;

mod no_window;
mod test_dir;

/// Builds `src` as `dir`'s program: what the compiler said.
fn build(dir: &Path, src: &str) -> String {
    build_env(dir, src, &[])
}

/// [`build`] with the variables `env`.
fn build_env(dir: &Path, src: &str, env: &[(&str, &str)]) -> String {
    let (file, exe) = (dir.join("main.velt"), dir.join("program.exe"));
    std::fs::write(&file, src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_KEPT_FUNCTIONS", "1")
        .env("VELT_KEPT_FROM_FIRST", "1")
        .env("VELT_LOWER_PROFILE", "1")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    // Only a build with errors is made twice.
    assert!(!err.contains("looked for again"), "{err}");
    err
}

/// [`build`], and runs it: what it printed, how many functions were taken.
fn run(dir: &Path, src: &str) -> (String, usize) {
    let err = build(dir, src);
    let exe = dir.join("program.exe");
    let ran = no_window::command(&exe).output().unwrap();
    let said = String::from_utf8_lossy(&ran.stderr);
    // An error the program ends with is what it does; a signal is not.
    let ended = ran.status.code().is_some_and(|c| c < 100);
    assert!(ended, "{:?} {said}", ran.status);
    let printed = String::from_utf8_lossy(&ran.stdout).into_owned();
    (printed, taken_in(&err))
}

/// How many functions a build took, by what it `said`.
fn taken_in(said: &str) -> usize {
    let taken = said.lines().find_map(|l| {
        let (_, rest) = l.strip_prefix("velt: ")?.split_once(" functions: ")?;
        rest.split_once(" taken")?.0.parse().ok()
    });
    taken.expect("how many functions were taken")
}

/// Builds `first`, then `second` twice: what each printed. The last build finds nearly all of it.
fn kept(first: (&str, &str), second: (&str, &str)) {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    assert_eq!(run(dir, first.0), (first.1.into(), 0));
    let (printed, taken) = run(dir, second.0);
    assert_eq!(printed, second.1);
    assert!(taken > 100, "{taken} taken after the edit");
    let (printed, again) = run(dir, second.0);
    assert_eq!(printed, second.1);
    assert!(again >= taken, "{again} taken of the same program");
}

/// An allocation of a size known when the program runs calls a wrapper that has std's hook inline:
/// the hook is needed whole.
#[test]
fn the_allocators_hooks_are_not_taken() {
    const SRC: &str = "function fill(n: number): number[] {
  const out: number[] = [];
  for (let i = 0; i < n; i++) { out.push(i * 2); }
  return out.map((x) => x + 1);
}
function main() { console.log(fill(5), `${fill(300).length}`); }
";
    let printed = "[ 1, 3, 5, 7, 9 ] 300\n";
    kept((SRC, printed), (SRC, printed));
}

/// A caller passes a function that isn't edited another number, too large for 32 bits.
#[test]
fn a_function_is_right_for_another_constant() {
    const SRC: &str = "function twice(n: number): number { return n * 2 + 1; }
function main() { console.log(twice(3), Math.max(4, 5)); }
";
    let edited = SRC.replace("twice(3)", "twice(10000000000)");
    kept((SRC, "7 5\n"), (&edited, "20000000001 5\n"));
}

/// A loop to a parameter counts in an integer where every caller passes a constant (velt_opt
/// `Passed`): a kept function was compiled for what its callers passed then.
#[test]
fn a_kept_function_is_right_for_what_its_callers_pass() {
    const SRC: &str = "function sum(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { s += i % 7; }
  return s;
}
function twice(f: (n: number) => number, n: number): number { return f(n) * 2; }
function other(): number { return 1; }
function main() { console.log(sum(10), other(), twice((n) => n + 1, 1)); }
";
    let edit = |from: &str, to: &str| {
        assert!(SRC.contains(from));
        SRC.replace(from, to)
    };
    // The only caller's constant.
    let constant = edit("sum(10)", "sum(20.5)");
    // A second caller, which passes another.
    let second = edit("return 1;", "return sum(8);");
    let known = edit("return 1;", "return sum(3.5);");
    // One that is not known.
    let unknown = edit("sum(10), other()", "sum(10), sum(other() + 3)");
    // Its address.
    let address = edit("twice((n) => n + 1, 1)", "twice(sum, 10)");
    after_edits(
        (SRC, "24 1 4\n"),
        &[
            (&constant, "63 1 4\n"),
            (&second, "24 21 4\n"),
            (&known, "24 6 4\n"),
            (&unknown, "24 6 4\n"),
            (&address, "24 1 48\n"),
            (&SRC.to_string(), "24 1 4\n"),
            (&constant, "63 1 4\n"),
        ],
    );
}

/// A constant goes through two functions, and a second caller comes and goes: the last one is passed
/// a parameter of the other's, which nobody knows, until it is passed a constant too.
#[test]
fn a_constant_passed_on_through_a_function() {
    const SRC: &str = "function last(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { s += i % 7; }
  return s;
}
function middle(n: number): number { let s = 1; for (let i = 0; i < n; i++) { s += last(n); } return s; }
function first(): number { return middle(3); }
function main() { console.log(first()); }
";
    let both = SRC.replace("log(first())", "log(first(), middle(2.5))");
    let direct = SRC.replace("log(first())", "log(first(), last(20.5))");
    let known = SRC.replace("last(n)", "last(9)");
    after_edits(
        (SRC, "10\n"),
        &[
            (&both, "10 10\n"),
            (&SRC.to_string(), "10\n"),
            (&direct, "10 63\n"),
            (&known, "67\n"),
            (&both, "10 10\n"),
            (&SRC.to_string(), "10\n"),
        ],
    );
}

/// Were a function taken that is passed something else than its code was made for, the build starts
/// over without the store and says so.
#[test]
fn a_function_passed_something_else_is_not_let_through() {
    const SRC: &str = "function sum(n: number): number { let s = 0; for (let i = 0; i < n; i++) { s += i; } return s; }
function main() { console.log(sum(10)); }
";
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    assert_eq!(run(dir, SRC).0, "45\n");
    std::fs::write(dir.join("main.velt"), SRC.replace("sum(10)", "sum(3.5)")).unwrap();
    let said = build_with(dir, &[("VELT_KEPT_SPOIL", "passed")]);
    let why = "built without the functions kept from earlier builds: `_V3sum` is called with other constants";
    assert!(said.contains(why), "{said}");
    let ran = no_window::command(dir.join("checked.exe"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "6\n");
}

/// Builds `first`, then each of `then` from what the builds before it left: what each prints, and
/// that each function kept is what compiling it anew gives.
fn after_edits(first: (&str, &str), then: &[(&String, &str)]) {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    assert_eq!(run(dir, first.0).0, first.1);
    for (src, printed) in then {
        let (out, taken) = run(dir, src);
        assert_eq!(&out, printed, "{src}");
        assert!(taken > 100, "{taken} taken: {src}");
        // Compiled anew, each function is what is kept of it.
        let said = build_with(dir, &[("VELT_KEPT_CHECK", "1")]);
        let counts = said.lines().find(|l| l.contains("kept check: "));
        let counts = counts.unwrap_or_else(|| panic!("{said}"));
        assert!(counts.ends_with(" 0 differ"), "{said}");
        assert!(!counts.contains(" 0 compared"), "{said}");
    }
}

/// Builds `dir`'s program with `env`: what the build said.
fn build_with(dir: &Path, env: &[(&str, &str)]) -> String {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(dir.join("main.velt"))
        .arg("-o")
        .arg(dir.join("checked.exe"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_KEPT_FUNCTIONS", "1")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    said
}

/// Types, methods and subclasses change under functions that ask about them.
#[test]
fn an_edit_of_a_type_reaches_what_asked_about_it() {
    const SRC: &str = "class Shape {
  constructor(public w: number) {}
  area(): number { return this.w; }
}
function total(all: Shape[]): number { return all.reduce((s, x) => s + x.area(), 0); }
function main() { const s = new Shape(3); console.log(total([s, new Shape(4)]), s); }
";
    let field = SRC.replace("public w: number", "public w: number, public h: number = 2");
    kept(
        (SRC, "7 Shape { w: 3 }\n"),
        (&field, "7 Shape { w: 3, h: 2 }\n"),
    );
    let below = format!(
        "{}class Big extends Shape {{ override area(): number {{ return this.w * 10; }} }}\n",
        SRC.replace("new Shape(4)", "new Big(4)")
    );
    kept((SRC, "7 Shape { w: 3 }\n"), (&below, "43 Shape { w: 3 }\n"));
}

const ASYNC: &str = "class Job { constructor(public id: number) {} }
async function step(j: Job, by: number): Promise<number> {
  await sleep(1);
  return j.id * by;
}
async function run(all: Job[]): Promise<number> {
  let sum = 0;
  for (const j of all) { sum += await step(j, 2); }
  return sum;
}
async function main() { console.log(await run([new Job(1), new Job(2)])); }
";

/// The state of a kept `async` function is the one its poll function was compiled for.
#[test]
fn a_kept_async_function_has_its_state() {
    let src = ASYNC;
    kept((src, "6\n"), (src, "6\n"));
    // Its caller is another, it isn't.
    let caller = src.replace("sum += await", "sum += 1 + await");
    kept((src, "6\n"), (&caller, "8\n"));
    // What its state holds is laid out otherwise.
    let field = src.replace(
        "public id: number",
        "public name: string, public id: number",
    );
    let field = field.replace("new Job(", "new Job(\"job\", ");
    kept((src, "6\n"), (&field, "6\n"));
    // It awaits in a loop, with more to keep over it.
    let looped = src.replace(
        "  await sleep(1);\n",
        "  let n = 0;\n  for (const x of [1, 2, 3]) { await sleep(1); n += x; }\n  if (n !== 6) { return n; }\n",
    );
    kept((src, "6\n"), (&looped, "6\n"));
}

/// Two `async` functions that await each other: asking about one comes to the other and back.
#[test]
fn async_functions_that_await_each_other() {
    const SRC: &str = "async function even(n: number): Promise<boolean> {
  return n === 0 ? true : await odd(n - 1);
}
async function odd(n: number): Promise<boolean> {
  return n === 0 ? false : await even(n - 1);
}
async function main() { console.log(await even(10), await odd(4)); }
";
    kept((SRC, "true false\n"), (SRC, "true false\n"));
    let edited = SRC.replace("await odd(4)", "await odd(5), await even(3)");
    kept((SRC, "true false\n"), (&edited, "true true false\n"));
}

/// A pass that meets a type to count while it works an answer out records nothing from there on.
#[test]
fn recording_ends_inside_an_answer() {
    const SRC: &str = include_str!("../../../tests/golden/lang/proxy_throws.velt");
    const PRINTED: &str = include_str!("../../../tests/golden/lang/proxy_throws.out");
    kept((SRC, PRINTED), (SRC, PRINTED));
}

/// A function that several types share asks about places a type stands in, which have no name:
/// it is lowered every time, and the build goes on.
#[test]
fn a_shared_body_is_not_kept() {
    const SRC: &str = include_str!("../../../tests/golden/lang/any_literal_shared.velt");
    const PRINTED: &str = include_str!("../../../tests/golden/lang/any_literal_shared.out");
    kept((SRC, PRINTED), (SRC, PRINTED));
}

/// A function calls a table of the program's functions, which is built last: it is made again for
/// the kept caller.
#[test]
fn a_table_built_last_is_there_for_a_kept_caller() {
    const SRC: &str =
        include_str!("../../../tests/golden/lang/never_object_spread_after_any_write.velt");
    const PRINTED: &str =
        include_str!("../../../tests/golden/lang/never_object_spread_after_any_write.out");
    kept((SRC, PRINTED), (SRC, PRINTED));
}

/// An edit gives a question of a kept function an answer that has no name: the function is lowered.
#[test]
fn an_answer_without_a_name_is_another_one() {
    const SRC: &str = include_str!("../../../tests/golden/lang/partial_interface_inherited.velt");
    const PRINTED: &str =
        include_str!("../../../tests/golden/lang/partial_interface_inherited.out");
    let edited = format!(
        "{SRC}
function turned(): number {{
  const seen: any = new Proxy({{ a: 1 }}, {{}});
  let n = 0;
  const add: any = (by: number) => {{ n += by; }};
  add(seen.a);
  return n;
}}
turned();
"
    );
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let lib = include_str!("../../../tests/golden/lang/_partial_interface_lib.velt");
    std::fs::write(dir.join("_partial_interface_lib.velt"), lib).unwrap();
    assert_eq!(run(dir, SRC).0, PRINTED);
    let (printed, taken) = run(dir, &edited);
    assert_eq!(printed, PRINTED);
    assert!(taken > 100, "{taken} taken after the edit");
}

/// Functions that call a body several types share can't be kept. A build that finds so leaves a
/// mark, and the next one doesn't record them again, but for those whose mark is passed over: their
/// reason may be gone.
#[test]
fn what_cant_be_kept_is_recorded_once() {
    const SRC: &str = r#"class P { constructor(public n: number) {} }
const ns: number[] = [1, 2];
const ps: P[] = [new P(1)];
const all: any = { ns, ps };
function grow(xs: any): number {
  xs.push(xs[0]);
  xs[1] = xs[0];
  xs.splice(0, 1);
  return xs.length;
}
for (const k of Object.keys(all)) { console.log(k, grow(all[k])); }
console.log(ns.length, ps[0].n);
"#;
    let refused = |said: &str| -> usize {
        let why = "\"it calls a body that several types share\": ";
        let n = said.split_once(why).map(|(_, rest)| rest);
        n.map_or(0, |n| n[..n.find([',', '}']).unwrap()].parse().unwrap())
    };
    let edited = SRC.replace("ns.length,", "ns.length + 1,");
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let first = refused(&build(dir, SRC));
    assert!(first > 20, "{first}");
    // (A few have a turn in each build.)
    let marked = refused(&build(dir, &edited));
    assert!(marked < first / 3, "{marked} of {first} recorded again");
    let tried = refused(&build_env(dir, &edited, &[("VELT_KEPT_RETRY", "1")]));
    assert!(tried >= first, "{tried} of {first} tried again");
    assert_eq!(run(dir, &edited).0, "ns 2\nps 1\n3 1\n");
}

/// The first timer brings more of std's C exports into the program: the executor's own, which kept
/// functions name, are others in the list of them.
#[test]
fn a_program_that_gets_more_c_exports_keeps_its_functions() {
    const SRC: &str = "async function f(n: number): Promise<number> { return n + 1; }
async function main() { console.log(await f(1)); }
";
    let last = "console.log(await f(1)); }";
    let edited = SRC.replace(
        last,
        "console.log(await f(1)); setTimeout(() => { console.log(\"later\"); }, 5); }",
    );
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    assert_eq!(run(dir, SRC).0, "2\n");
    let said = build_env(dir, &edited, &[("VELT_KEPT_STRICT", "1")]);
    assert!(taken_in(&said) > 100, "{said}");
    assert_eq!(run(dir, &edited).0, "2\nlater\n");
}

/// A cast of an `any` to an object with a promise gives every promise of its value type another
/// error type: what `async` functions kept without the cast throw is not right with it, nor the
/// other way around.
#[test]
fn a_cast_changes_what_promises_reject_with() {
    const SRC: &str = "async function slow(n: number): Promise<string> {
  if (n > 1) throw new TypeError(\"too big \" + n);
  return \"s\" + n;
}
async function twice(n: number): Promise<string> {
  try { return (await slow(n)) + \"!\"; } catch (e) { return (e as Error).message; }
}
async function calm(n: number): Promise<string> { return \"c\" + n; }
async function both(): Promise<void> {
  console.log((await Promise.all([calm(1), calm(2)])).join());
  const r = await Promise.allSettled([slow(1), slow(3)]);
  console.log(r.length, r[1].status);
}
async function main() {
  console.log(await twice(1), await twice(2));
  await both();
}
";
    let cast = "await both();
  const o: any = { p: slow(5) };
  const h = o as { p: Promise<string> };
  try { console.log(await h.p); } catch (e) { console.log((e as Error).message); }
}
";
    let with = SRC.replace("await both();\n}\n", cast);
    let printed = "s1! too big 2\nc1,c2\n2 rejected\n";
    let more = format!("{printed}too big 5\n");
    kept((SRC, printed), (&with, &more));
    kept((&with, &more), (SRC, printed));
}

/// A cast built by copy is an error in a program that writes to the value or compares it by
/// identity: also where a function kept from before the cast does.
#[test]
fn a_kept_function_writes_what_a_cast_copies() {
    const SRC: &str = "class C { n = 1; get tag(): string { return \"g\" + this.n; } }
function mark(c: C): number { c.n = 7; return c.n; }
function same(a: C, b: C): boolean { return a === b; }
function view<T extends object>(v: T): { n: number; tag?: string } { return v as { n: number; tag?: string }; }
const c = new C();
";
    let program = |rest: &str| format!("{SRC}{rest}\n");
    let cast = "const w = view(c); console.log(w.n, w.tag);";
    for (uses, printed, why) in [
        ("console.log(mark(c), c.n);", "7 7\n", "writes to objects"),
        ("console.log(same(c, c));", "true\n", "compares objects"),
    ] {
        let dir = test_dir::TestDir::new();
        let dir = dir.path();
        assert_eq!(run(dir, &program(uses)).0, printed);
        // The class is held as an `any` in the versions there are of the functions.
        assert_eq!(run(dir, &program(cast)).0, "1 g1\n");
        assert_eq!(run(dir, &program(uses)).0, printed);
        std::fs::write(dir.join("main.velt"), program(&format!("{uses} {cast}"))).unwrap();
        let of = |kept: &str, cache: &str| {
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .arg("build")
                .arg(dir.join("main.velt"))
                .arg("-o")
                .arg(dir.join("program.exe"))
                .env("VELT_BUILD_CACHE", dir.join(cache))
                .env("VELT_KEPT_FUNCTIONS", kept)
                .env("VELT_KEPT_FROM_FIRST", "1")
                .env("VELT_LOWER_PROFILE", "1")
                .output()
                .unwrap();
            assert!(!out.status.success());
            String::from_utf8_lossy(&out.stderr).into_owned()
        };
        let (said, plain) = (of("1", "cache"), of("0", "plain"));
        assert!(said.contains(why), "{said}");
        // The errors are a plain build's, looked for again with every function lowered.
        assert!(
            said.contains("errors looked for again without kept functions"),
            "{said}"
        );
        let errors = |said: &str| said[said.find("main.velt:").unwrap()..].to_string();
        assert_eq!(errors(&said), errors(&plain));
    }
}

/// A build a day later says which versions it took, once: a full store leaves out the others.
#[test]
fn a_build_notes_what_it_took() {
    const SRC: &str = "function main() { console.log([3, 1, 2].join()); }\n";
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    run(dir, SRC);
    let files = || {
        fn count(at: &Path) -> usize {
            let each = std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path());
            each.map(|p| if p.is_dir() { count(&p) } else { 1 }).sum()
        }
        count(&dir.join("cache"))
    };
    // What it makes in every build is left once more.
    build(dir, SRC);
    build(dir, SRC);
    let before = files();
    build(dir, SRC);
    assert_eq!(files(), before, "nothing to note yet");
    let later = [("VELT_KEPT_LATER", "3000")];
    build_env(dir, SRC, &later);
    assert_eq!(files(), before + 1);
    build_env(dir, SRC, &later);
    assert_eq!(files(), before + 1, "noted already");
}

/// Two functions of one symbol (a number that is the first parameter's default, and the second's), and who calls them, are
/// made in every build; the others are kept.
#[test]
fn functions_of_one_symbol_are_not_kept() {
    const SRC: &str = "const add: any = (x: number, y = 2) => x + y;
const late: any = (x = 3) => x;
function main() { console.log(add(1), late(), add(1, 5), late(4)); }
";
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let printed = "3 3 6 4\n";
    assert_eq!(run(dir, SRC).0, printed);
    for _ in 0..3 {
        let said = build_env(dir, SRC, &[("VELT_KEPT_STRICT", "1")]);
        assert!(taken_in(&said) > 100, "{said}");
    }
    assert_eq!(run(dir, SRC).0, printed);
}

/// A function whose types have a conditional one of its own type parameter is kept: also where the
/// program's aliases have other numbers, and not where the alias says something else.
#[test]
fn a_type_put_off_is_kept_by_its_name() {
    const SRC: &str = "type Asked<U> = U extends number | string ? undefined : null;
function isFlat<U>(): boolean { const flat: any = undefined as Asked<U>; return flat === undefined; }
function main() { console.log(isFlat<number>()); }
";
    let moved = SRC.replace(
        "type Asked<U>",
        "type Aa<T> = T extends string ? number : T; type Asked<U>",
    );
    let moved = moved.replace("console.log(", "const a: Aa<string> = 1; console.log(a, ");
    let other = SRC.replace("undefined : null", "null : undefined");
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let said = build(dir, SRC);
    assert!(
        !said.contains("\"a definition without a digest\""),
        "{said}"
    );
    after_edits(
        (SRC, "true\n"),
        &[(&moved, "1 true\n"), (&other, "false\n")],
    );
}

/// Whether a literal's method uses `this` decides how the literal is held where it becomes an
/// interface's value: kept functions are of the one way or the other, there and back.
#[test]
fn a_method_that_starts_to_use_this() {
    const SRC: &str = "interface Counter { n: number; label: string; next(): number }
function use(c: Counter): string { return c.label + c.next() + c.n; }
function make(k: number): Counter {
  return { n: k, label: \"c\" + k, next(): number { return 7; } };
}
function main() {
  const all: Counter[] = [];
  for (let i = 0; i < 3; i++) { all.push(make(i)); }
  const first = all[0];
  first.n = 5;
  console.log(all.map(use).join(), first === all[0]);
}
";
    let with = SRC.replace("{ return 7; }", "{ this.n += 1; return this.n; }");
    let (a, b) = ("c075,c171,c272 true\n", "c066,c122,c233 true\n");
    let source = SRC.to_string();
    after_edits((SRC, a), &[(&with, b), (&source, a), (&with, b)]);
}

/// The drop of an `async` function's state and the program's entry know a poll function from the
/// answer that gives them its state: what only that function reaches stays in the program (here
/// the transfer of the error it rejects with, an entry of the class's table).
#[test]
fn what_an_answer_gives_is_reached() {
    const SRC: &str =
        include_str!("../../../tests/golden/std/promise_in_state_report_order_two.velt");
    let printed = "throwing k0\nthrowing spawned\nthrowing spawned\n";
    kept((SRC, printed), (SRC, printed));
}

/// Where the program doesn't have what a kept function calls (here: its version says it calls
/// another function), the build starts over without the store, says so, and the next one keeps
/// functions again.
#[test]
fn a_store_that_does_not_fit_is_built_without() {
    const SRC: &str = "function helper(n: number): number { return n + 1; }
function outer(n: number): number { let s = 0; for (let i = 0; i < n; i++) { s += helper(i); } return s; }
function main() { console.log(outer(4)); }
";
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    assert_eq!(run(dir, SRC).0, "10\n");
    let build = |env: &[(&str, &str)]| {
        let exe = dir.join("program.exe");
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("build")
            .arg(dir.join("main.velt"))
            .arg("-o")
            .arg(&exe)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_KEPT_FUNCTIONS", "1")
            .envs(env.iter().copied())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        let ran = no_window::command(&exe).output().unwrap();
        (String::from_utf8_lossy(&ran.stdout).into_owned(), said)
    };
    let spoilt = [("VELT_KEPT_SPOIL", "helper")];
    let (printed, said) = build(&spoilt);
    assert_eq!(printed, "10\n", "{said}");
    assert!(said.contains("built without the functions kept"), "{said}");
    let strict = [("VELT_KEPT_SPOIL", "helper"), ("VELT_KEPT_STRICT", "1")];
    // Its versions are gone: nothing is taken that could be spoilt.
    let (printed, said) = build(&strict);
    assert_eq!(printed, "10\n");
    assert!(!said.contains("kept"), "{said}");
}

/// A function that moved in its file says where it is now, and a place of another file it has (a
/// default argument's) says where that is, also when only that file changed.
#[test]
fn a_function_that_moved_says_where_it_is() {
    const MAIN: &str = "import { half, late } from \"./lib\";
function pick(at: number): number {
  const all = [1, 2, 3];
  return all.at(at)! + 1;
}
function inner(n: number): number {
  const f = (k: number): number => pick(k) + n;
  return f(n);
}
function reach(): number { return late() + 1; }
function main() {
  console.log(inner(1), half(1));
  console.log(LAST);
}
";
    const LIB: &str = "export function half(n: number): number { return n / 2; }
export function late(by: number = [4, 5].at(9)!): number { return by; }
";
    let above = |src: &str| format!("// One line more.\n{src}");
    for (last, place) in [("inner(9)", "main.velt:4:"), ("reach()", "lib.velt:2:")] {
        let main = MAIN.replace("LAST", last);
        let dirs = [test_dir::TestDir::new(), test_dir::TestDir::new()];
        let build = |n: usize, main: &str, lib: &str, kept: &str| {
            let dir = dirs[n].path();
            std::fs::write(dir.join("main.velt"), main).unwrap();
            std::fs::write(dir.join("lib.velt"), lib).unwrap();
            let exe = dir.join("program.exe");
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .current_dir(dir)
                .args(["build", "main.velt", "-o"])
                .arg(&exe)
                .env("VELT_BUILD_CACHE", dir.join("cache"))
                .env("VELT_BUILD_STAMP", "off")
                .env("VELT_KEPT_FUNCTIONS", kept)
                .env("VELT_KEPT_FROM_FIRST", "1")
                .env("VELT_KEPT_STRICT", "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{said}");
            let ran = no_window::command(&exe).output().unwrap();
            [ran.stdout, ran.stderr].map(|t| String::from_utf8_lossy(&t).into_owned())
        };
        let first = build(0, &main, LIB, "1");
        assert!(first.concat().contains(place), "{first:?}");
        for (main, lib) in [
            (above(&main), LIB.to_string()),
            (main.clone(), above(LIB)),
            (
                main.replace("function main()", "// Another.\nfunction main()"),
                above(&above(LIB)),
            ),
            (above(&above(&main)), LIB.to_string()),
        ] {
            let kept = build(0, &main, &lib, "1");
            assert_eq!(kept, build(1, &main, &lib, "0"));
        }
    }
}

/// A kept function that isn't what compiling it anew gives stops a strict check, which names the
/// function and the first line that differs.
#[test]
fn a_kept_function_of_other_code_stops_the_check() {
    const SRC: &str = "function helper(n: number): number { let s = 0; for (let i = 0; i < n; i++) { s += i; } return s; }
function main() { console.log(helper(10)); }
";
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    assert_eq!(run(dir, SRC).0, "45\n");
    let strict = ("VELT_KEPT_STRICT", "1");
    let said = build_with(dir, &[("VELT_KEPT_CHECK", "1"), strict]);
    assert!(said.contains(" 0 differ"), "{said}");
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(dir.join("main.velt"))
        .arg("-o")
        .arg(dir.join("other.exe"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_KEPT_FUNCTIONS", "1")
        .env("VELT_KEPT_CHECK", "1")
        .env("VELT_KEPT_SPOIL", "code of helper")
        .envs([strict])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{said}");
    let why = "the kept version of `_V6helper` differs: bytes, line 1: then 0x0: ";
    assert!(said.contains(why), "{said}");
}

/// Programs built one after another with one store for std's functions: the second takes functions
/// the first left, prints what it does without, and each is what compiling it anew gives.
#[test]
fn a_program_takes_stds_functions_from_another_programs_build() {
    const FIRST: &str =
        "function main() { console.log([3, 1, 2].sort().map((n) => n * 2).join('-')); }\n";
    const SECOND: &str = "class Point { constructor(public x: number) {} }
function main() { console.log([5, 4].sort().join('+'), new Point(3), new Map([[1, 'a']])); }
";
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let shared = ("VELT_KEPT_SHARED", "1");
    build_env(dir, FIRST, &[shared]);
    // Another program: its entry has another path.
    let other = dir.join("other");
    std::fs::create_dir(&other).unwrap();
    let cache = dir.join("cache");
    let cache = ("VELT_BUILD_CACHE", cache.to_str().unwrap());
    let strict = ("VELT_KEPT_STRICT", "1");
    let leave = ("VELT_KEPT_CHECK", "leave");
    let said = build_env(&other, SECOND, &[shared, cache, strict, leave]);
    let compared = |said: &str| -> usize {
        let line = said.split("kept check: ").nth(1).unwrap_or_default();
        let n = line.split(' ').next().unwrap_or_default();
        n.parse().unwrap_or_else(|_| panic!("{said}"))
    };
    let first = compared(&said);
    assert!(first > 50, "{said}");
    // It left those that had no version: now all have one.
    let said = build_env(&other, SECOND, &[shared, cache, strict, leave]);
    assert!(compared(&said) > first, "{said}");
    let said = build_env(&other, SECOND, &[shared, cache, strict]);
    assert!(!said.contains(" 0 taken"), "{said}");
    let ran = no_window::command(other.join("program.exe"))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "4+5 Point { x: 3 } Map(1) { 1 => 'a' }\n"
    );
}

/// std's functions that the build cache has objects of are linked, not compiled, and an object holds
/// the bodies of the small functions its own calls: a build that takes kept functions links the
/// same ones and has the same functions as one that doesn't.
#[test]
fn a_kept_build_links_the_objects_a_plain_one_does() {
    const SRC: &str = "class Point { constructor(public x: number, public name: string) {} }
function main() {
  const all = [new Point(1.5, 'a'), new Point(2, 'b')];
  console.log(all, `${all[0].x / 3} ${all.length}`, new Error('no').message);
}
";
    let clang = no_window::command("clang").arg("--version").output();
    if !clang.is_ok_and(|c| c.status.success()) {
        eprintln!("no clang: std's functions are in no object");
        return;
    }
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let parts = |name: &str, env: &[(&str, &str)]| {
        let to = dir.join(name);
        let shown = [
            ("VELT_PROGRAM_PARTS", to.to_str().unwrap()),
            ("VELT_STD_OBJECT_STATS", "1"),
        ];
        let said = build_env(dir, SRC, &[env, &shown].concat());
        let text = std::fs::read_to_string(&to).unwrap();
        let mut functions: Vec<String> = (text.lines())
            .filter(|l| l.starts_with("fn "))
            .map(str::to_string)
            .collect();
        functions.sort_unstable();
        let mut linked: Vec<String> = (said.lines())
            .filter(|l| l.starts_with("velt: std cache: links "))
            .map(str::to_string)
            .collect();
        linked.sort_unstable();
        (linked, functions, said)
    };
    let off = ("VELT_KEPT_FUNCTIONS", "0");
    parts("filled", &[off, ("VELT_STD_OBJECT_FILL", "1")]);
    parts("first", &[]);
    let plain = parts("plain", &[off]);
    let kept = parts("kept", &[]);
    assert!(!plain.0.is_empty(), "{}", plain.2);
    assert!(!kept.2.contains(" 0 taken"), "{}", kept.2);
    assert_eq!(plain.0, kept.0);
    assert_eq!(plain.1, kept.1);
}
