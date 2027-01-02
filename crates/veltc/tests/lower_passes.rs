//! The counted-types fixpoint's passes (velt_vir `lower_program`): the passes until the counted
//! types stop growing only find them and leave out the versions of view loops, which are made
//! once the last pass is done (deferred_versions.rs), with no pass more. The VIR is the VIR of
//! lowering every pass whole (`VELT_LOWER_WHOLE`), and the view loops are versioned in the last
//! pass only. A pass that has met a type to count, so another follows, builds only the calls of a
//! body from there on.

mod no_window;
mod test_dir;

/// `velt build --emit vir` of `src` (as `main.velt`) with `env` set: the VIR and stderr.
fn lower(src: &str, env: &[(&str, &str)]) -> (String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    (String::from_utf8_lossy(&out.stdout).into_owned(), err)
}

/// Per pass of the profile: whether it was whole, and in how many functions it versioned view
/// loops.
fn passes(stderr: &str) -> Vec<(bool, usize)> {
    stderr
        .lines()
        .filter_map(|l| l.strip_prefix("velt-lower: pass "))
        .filter_map(|l| {
            let (_, rest) = l.split_once(' ')?;
            let whole = rest.starts_with("whole:");
            if !whole && !rest.starts_with("facts only:") {
                return None;
            }
            let n = rest
                .rsplit_once(" in ")?
                .1
                .split(' ')
                .next()?
                .parse()
                .ok()?;
            Some((whole, n))
        })
        .collect()
}

/// A view of an `any` (counted only after the first pass finds the conversion) and loops over
/// it and over a plain array, in a function and in `main`.
const VIEWS: &str = "
function sum(xs: number[]): number {
  let t = 0;
  for (let i = 0; i < xs.length; i++) {
    t += xs[i];
  }
  return t;
}

const raw: any = [1, 2, 3];
const v = raw as number[];
const plain: number[] = [4, 5, 6];
let n = 0;
for (const x of v) {
  n += x;
}
console.log(n, sum(v), sum(plain));
";

#[test]
fn view_loops_are_versioned_in_the_last_pass_only() {
    let (vir, err) = lower(VIEWS, &[("VELT_LOWER_PROFILE", "1")]);
    let ps = passes(&err);
    assert!(
        ps.len() >= 2,
        "expected passes that grow the counted types:\n{err}"
    );
    let (last, earlier) = ps.split_last().unwrap();
    assert!(
        !last.0 && last.1 > 0,
        "the last pass versions the loops:\n{err}"
    );
    for (whole, n) in earlier {
        assert!(!whole && *n == 0, "an earlier pass versioned loops:\n{err}");
    }
    let whole_env = [("VELT_LOWER_WHOLE", "1"), ("VELT_LOWER_PROFILE", "1")];
    let (all_whole, err_whole) = lower(VIEWS, &whole_env);
    let n_whole = passes(&err_whole).len();
    assert_eq!(ps.len(), n_whole, "a pass more:\n{err}\n{err_whole}");
    assert!(
        vir == all_whole,
        "the VIR differs from lowering every pass whole"
    );
}

#[test]
fn a_program_without_view_loops_is_lowered_as_before() {
    let src = "const xs: number[] = [1, 2];\nlet t = 0;\nfor (const x of xs) {\n  t += x;\n}\nconsole.log(t);\n";
    let (vir, err) = lower(src, &[("VELT_LOWER_PROFILE", "1")]);
    // No loop to version: the facts-only passes are the program, with no pass more.
    assert!(
        passes(&err).iter().all(|(whole, n)| !whole && *n == 0),
        "{err}"
    );
    let (all_whole, err_whole) = lower(
        src,
        &[("VELT_LOWER_WHOLE", "1"), ("VELT_LOWER_PROFILE", "1")],
    );
    assert_eq!(
        passes(&err).len(),
        passes(&err_whole).len(),
        "{err}\n{err_whole}"
    );
    assert!(
        vir == all_whole,
        "the VIR differs from lowering every pass whole"
    );
}

/// Per pass of the profile, how many functions it built as their calls alone.
fn calls_alone(stderr: &str) -> Vec<usize> {
    (stderr.lines())
        .filter_map(|l| l.strip_suffix(" functions built as their calls alone"))
        .filter_map(|l| l.rsplit_once(": ")?.1.parse().ok())
        .collect()
}

/// A class shared between tasks (counted only after the first pass finds the shares), `async`
/// functions holding values across a suspension, and a generator.
const TASKS: &str = r#"
class Log {
  lines: string[] = [];
  add(line: string): void {
    this.lines.push(line);
  }
}

async function step(log: Log, name: string, n: number): Promise<number> {
  const text = `${name}${n}`;
  await sleep(0);
  log.add(text);
  return n * 2;
}

function* count(to: number): Generator<number> {
  for (let i = 0; i < to; i++) {
    yield i;
  }
}

const log = new Log();
let sum = 0;
for (const n of count(3)) {
  const [a, b] = await Promise.all([step(log, "a", n), step(log, "b", n)]);
  sum += a + b;
}
console.log(sum, log.lines.length);
"#;

#[test]
fn a_pass_that_another_follows_builds_only_the_calls_of_bodies() {
    let (vir, err) = lower(TASKS, &[("VELT_LOWER_PROFILE", "1")]);
    let left = calls_alone(&err);
    assert!(
        left.len() >= 2,
        "expected passes that grow the counted types:\n{err}"
    );
    assert!(left[0] > 0, "the first pass built every body:\n{err}");
    assert_eq!(left.last(), Some(&0), "the program lacks bodies:\n{err}");
    let whole_env = [("VELT_LOWER_WHOLE", "1"), ("VELT_LOWER_PROFILE", "1")];
    let (all_whole, err_whole) = lower(TASKS, &whole_env);
    assert_eq!(calls_alone(&err_whole), vec![0; left.len()], "{err_whole}");
    assert!(
        vir == all_whole,
        "the VIR differs from lowering every pass whole"
    );
}

/// A class whose instance is shared, so the first pass is not the last, and `await`s nothing
/// observes: only `main` runs.
const AWAITS_ALONE: &str = "
class Log {
  lines: string[] = [];
}
async function add(log: Log, line: string): Promise<number> {
  await sleep(0);
  log.lines.push(line);
  return log.lines.length;
}
async function main() {
  const log = new Log();
  const same = log;
  await add(log, \"a\");
  console.log(await add(same, \"b\"), log.lines);
}
";

/// The call of a step an `await` takes (std/lang/hooks/sched.velt).
const STEP: &str = "schedAwaitTick";

/// The lines of a profile that say why a complete program was lowered again.
fn again(stderr: &str) -> Vec<&str> {
    (stderr.lines())
        .filter_map(|l| Some(l.split_once(" again: ")?.1))
        .collect()
}

/// That nothing observes the `await` steps is known after the first pass, so the second leaves
/// them out, with no pass of its own for it.
#[test]
fn await_steps_nothing_observes_take_no_pass_of_their_own() {
    let (vir, err) = lower(AWAITS_ALONE, &[("VELT_LOWER_PROFILE", "1")]);
    assert_eq!(again(&err), Vec::<&str>::new(), "{err}");
    assert_eq!(growth(&err).len(), 1, "{err}");
    assert_eq!(passes(&err).len(), 2, "{err}");
    let steps = |vir: &str| vir.contains(STEP);
    assert!(!steps(&vir), "the program takes steps");
    // A promise started and not awaited at once does observe them.
    let started = AWAITS_ALONE.replace(
        "await add(log, \"a\");",
        "const p = add(log, \"a\");\n  await p;",
    );
    let (vir, err) = lower(&started, &[("VELT_LOWER_PROFILE", "1")]);
    assert_eq!(passes(&err).len(), 2, "{err}");
    assert!(steps(&vir), "the program takes no steps");
}

/// A class whose `clone()` starts a promise, in an object handed to a task.
const STARTS_IN_CLONE: &str = "
async function one(): Promise<number> {
  return 1;
}
class K {
  n: number = 0;
  clone(): K {
    const k = new K();
    const started = one();
    return k;
  }
  [Symbol.dispose]() {}
}
class N {
  v: number = 1;
  k: K = new K();
}
async function look(n: N): Promise<number> {
  return n.v;
}
async function main() {
  const a = new N();
  const keep = a;
  console.log(await spawn(look(a)), keep.v);
}
";

/// A promise only a class's `clone()` starts, which is lowered once a pass has found that its
/// objects are copied: the steps left out until then are back in the program.
#[test]
fn a_promise_found_in_the_last_pass_brings_the_await_steps_back() {
    let (vir, err) = lower(STARTS_IN_CLONE, &[("VELT_LOWER_PROFILE", "1")]);
    assert_eq!(
        again(&err),
        ["something observes the await steps left out"],
        "{err}"
    );
    assert!(vir.contains(STEP), "the program takes no steps");
}

/// The first pass starts from the types of the program's record literals, so what std shares of a
/// shaped record is found with it and not a pass later.
#[test]
fn a_record_literal_takes_no_pass_more() {
    let (vir, err) = lower(RECORD_READ, &[("VELT_LOWER_PROFILE", "1")]);
    assert_eq!(growth(&err).len(), 1, "{err}");
    assert_eq!(passes(&err).len(), 2, "{err}");
    assert!(vir.contains(SHAPED), "the record has no shape");
}

/// `fetch` dials on the executor's reactor where std's pool of its streams is compiled, which code
/// lowered later says. An async function that asked too early is lowered again in the same pass, as
/// any other, so what it calls then is found with the rest.
#[test]
fn an_async_function_of_std_that_asks_too_early_takes_no_pass_more() {
    let (vir, err) = lower(FETCHES, &[("VELT_LOWER_PROFILE", "1")]);
    assert_eq!(growth(&err).len(), 1, "{err}");
    assert_eq!(passes(&err).len(), 2, "{err}");
    assert!(vir.contains("dialSocket"), "it dials without the reactor");
}

/// Fetches, with a class to count, which the first pass finds.
const FETCHES: &str = "
class Item {
  tags: string[] = [];
}
const items: Item[] = [new Item()];
const answer = await fetch(\"http://127.0.0.1:1/\");
console.log(items.length, await answer.text());
";

/// A record read by its key, which shares its `RecordShaped`.
const RECORD_READ: &str = "
const ages: Record<string, number> = { ada: 36, alan: 41 };
let k = \"ada\";
console.log(ages[k]);
";

/// Reads a key of a shaped record (std/lang/hooks/record_shaped.velt).
const SHAPED: &str = "recordShapedGet";

/// Reads a record without a shape, and has a function of its own with a literal.
const RECORD_FILLED: &str = "
function literal(): number {
  const r: Record<string, number> = { a: 1, b: 2 };
  return r[\"a\"] ?? 0;
}
const ages: Record<string, number> = {};
let k = \"ada\";
ages[k] = 36;
console.log(ages[k]);
";

/// A literal in a function nothing calls, as a package has many, doesn't make the program's
/// records of its type shaped ones, and costs no pass.
#[test]
fn a_record_literal_in_a_function_never_called_shapes_no_record() {
    let (vir, err) = lower(RECORD_FILLED, &[("VELT_LOWER_PROFILE", "1")]);
    assert_eq!(again(&err), Vec::<&str>::new(), "{err}");
    assert!(!vir.contains(SHAPED), "the record has a shape");
}

/// Nor does one in code that is called and never lowered, which the first pass took for one of
/// the program's: the pass is thrown away.
#[test]
fn a_record_literal_in_code_left_out_shapes_no_record() {
    let src = RECORD_FILLED.replace(
        "console.log(ages[k]);",
        "console.log(ages[k]);\nif (false) {\n  console.log(literal());\n}",
    );
    let (vir, err) = lower(&src, &[("VELT_LOWER_PROFILE", "1")]);
    assert_eq!(
        again(&err),
        ["a record type taken for a shaped one is none"],
        "{err}"
    );
    assert!(!vir.contains(SHAPED), "the record has a shape");
}

/// Shared classes, so the first pass is not the last, and a tuple parameter whose callee writes
/// the tuple: that the type is counted is known from the calls of functions already built.
const TUPLE_PARAM: &str = "
class D {
  n = 1;
}
class S {
  p: [number, number] = [1, 2];
  w(): void {
    this.p[0] += 10;
  }
}
function r(s: S, p: [number, number]): number {
  s.w();
  return p[0];
}
const d = new D();
const e = d;
e.n++;
const s = new S();
console.log(r(s, s.p), d.n);
";

#[test]
fn a_tuple_a_callee_writes_is_found_in_a_pass_that_another_follows() {
    let (vir, err) = lower(TUPLE_PARAM, &[("VELT_LOWER_PROFILE", "1")]);
    assert!(calls_alone(&err)[0] > 0, "the pass was whole:\n{err}");
    let whole_env = [("VELT_LOWER_WHOLE", "1"), ("VELT_LOWER_PROFILE", "1")];
    let (all_whole, err_whole) = lower(TUPLE_PARAM, &whole_env);
    assert_eq!(
        passes(&err).len(),
        passes(&err_whole).len(),
        "a pass more:\n{err}\n{err_whole}"
    );
    assert!(
        vir == all_whole,
        "the VIR differs from lowering every pass whole"
    );
}

/// The terms the copies' dataflow kept in the last pass (`VELT_LOWER_PROFILE`).
fn terms_kept(stderr: &str) -> usize {
    let last = stderr
        .lines()
        .rfind(|l| l.contains(" functions, ") && l.ends_with(" terms kept"))
        .unwrap_or_else(|| panic!("no pass line:\n{stderr}"));
    let (_, rest) = last.rsplit_once(", ").unwrap();
    rest.split(' ').next().unwrap().parse().unwrap()
}

/// A view loop whose body computes `n` temporaries none of its tests reads.
fn long_loop(n: usize) -> String {
    let body: String = (0..n)
        .map(|k| format!("    t += x * {} + i * {};\n", k + 2, k + 1))
        .collect();
    format!(
        "function sum(xs: number[]): number {{\n  let t = 0;\n  for (let i = 0; i < xs.length; i++) {{\n    const x = xs[i];\n{body}  }}\n  return t;\n}}\n\nconst raw: any = [1, 2, 3];\nconst v = raw as number[];\nconsole.log(sum(v), sum([4, 5]));\n"
    )
}

#[test]
fn a_copy_keeps_only_the_terms_its_tests_need() {
    let env = [("VELT_LOWER_PROFILE", "1")];
    let (_, small) = lower(&long_loop(10), &env);
    let (_, large) = lower(&long_loop(200), &env);
    let (s, l) = (terms_kept(&small), terms_kept(&large));
    assert!(s > 0, "no terms kept:\n{small}");
    // Twenty times the temporaries in the same blocks: the terms the tests need stay as many
    // (keeping every once-assigned local's term grows them by a third on this program, most of
    // whose terms are the prelude's).
    assert!(
        l <= s + s / 10,
        "terms grew {l} / {s} for 20× the temporaries"
    );
}

/// The process's peak memory in MB by the end of lowering (`VELT_LOWER_PROFILE`, on Linux).
#[cfg(target_os = "linux")]
fn peak_mb(stderr: &str) -> usize {
    let last = stderr
        .lines()
        .rfind(|l| l.starts_with("velt-lower: peak "))
        .unwrap_or_else(|| panic!("no peak line:\n{stderr}"));
    last.split(' ').nth(2).unwrap().parse().unwrap()
}

/// A view loop reading an element through a field (a test that stays in the copy, so that it
/// hands over to the original) with `n` branches of its own.
#[cfg(target_os = "linux")]
fn branching_loop(n: usize) -> String {
    let body: String = (0..n)
        .map(|k| format!("    if (t > {}) {{\n      t -= {};\n    }}\n", k + 2, k + 1))
        .collect();
    format!(
        "class Holder {{\n  xs: number[];\n  constructor(xs: number[]) {{\n    this.xs = xs;\n  }}\n}}\n\nfunction sum(o: Holder, n: number): number {{\n  let t = 0;\n  for (let i = 0; i < n; i++) {{\n    t += o.xs[i];\n{body}  }}\n  return t;\n}}\n\nconst raw: any = [1, 2, 3];\nconst v = raw as number[];\nconsole.log(sum(new Holder(v), 3), sum(new Holder([4, 5, 6]), 3));\n"
    )
}

/// Versioning a long loop costs blocks × locals bits, and it comes when the rest of the program
/// is in memory (deferred_versions.rs). With a hash set per block this program peaks 183 MB above
/// the short loop; with the bits, under 10 MB.
#[cfg(target_os = "linux")]
#[test]
fn versioning_a_long_loop_does_not_raise_the_peak() {
    let env = [("VELT_LOWER_PROFILE", "1")];
    let (_, small) = lower(&branching_loop(100), &env);
    let (_, large) = lower(&branching_loop(2000), &env);
    let (s, l) = (peak_mb(&small), peak_mb(&large));
    assert!(l <= s + 100, "peak {l} MB against {s} MB");
}

/// Views of several element types, whose array-view helpers are shared by shape in debug
/// builds (velt_vir `lower/shape/`): their bodies are lowered in every pass and their facts
/// replayed per dictionary, so the passes find the same counted types as without sharing, and
/// the program is the one lowering every pass whole gives.
const SHARED_VIEWS: &str = "
type A = { a: number; b: string };
type B = { c: string; d: number };
type U = string | number;
class P {
  n: number;
  constructor(n: number) {
    this.n = n;
  }
}
const ra: any = [{ a: 1, b: \"x\" }];
const rb: any = [{ c: \"y\", d: 2 }];
const ru: any = [\"u\", 3];
const rp: any = [new P(1)];
const va = ra as A[];
const vb = rb as B[];
const vu = ru as U[];
const vp = rp as P[];
va.push({ a: 2, b: \"z\" });
vu[0] = 4;
console.log(va.length, vb[0].d, vu[0], vp[0].n, ra.length);
";

/// The growth lines of a lowering profile (`velt-lower: pass N grew: …`).
fn growth(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .filter(|l| l.contains(" grew: "))
        .map(str::to_string)
        .collect()
}

#[test]
fn shared_instances_keep_the_fixpoint() {
    let profile = [("VELT_LOWER_PROFILE", "1")];
    let (vir, shared) = lower(SHARED_VIEWS, &profile);
    // Of the pass that is the program: each pass prints the line, with 0 if nothing was shared.
    let last = (shared.lines())
        .rfind(|l| l.ends_with(" per type"))
        .unwrap_or_else(|| panic!("no count of shared instances:\n{shared}"));
    let count = last.rsplit_once(": ").unwrap().1.split(' ').next().unwrap();
    assert_ne!(count, "0", "the helpers were not shared:\n{shared}");
    let (_, plain) = lower(
        SHARED_VIEWS,
        &[("VELT_LOWER_PROFILE", "1"), ("VELT_SHAPES", "off")],
    );
    assert_eq!(
        growth(&shared),
        growth(&plain),
        "counted types grew differently"
    );
    assert_eq!(
        passes(&shared).len(),
        passes(&plain).len(),
        "another number of passes"
    );
    let (whole, _) = lower(SHARED_VIEWS, &[("VELT_LOWER_WHOLE", "1")]);
    assert!(vir == whole, "VIR differs from lowering every pass whole");
}

/// Object types that each name the one before twice double their fields at every step, and the
/// zero a `null` of one leaves in its payload was written field by field (#5657): fourteen took
/// a build seconds, twenty never ended. It is one block now.
#[test]
fn a_null_of_nested_object_types_is_one_block() {
    let statements = |levels: usize| {
        let mut src = "type L0 = { a: string; b: number };\n".to_string();
        for i in 1..levels {
            src += &format!("type L{i} = {{ l: L{p}; r: L{p} }};\n", p = i - 1);
        }
        src += &format!(
            "function f(x: L{} | null): number {{\n  return x === null ? 1 : 0;\n}}\nconsole.log(f(null));\n",
            levels - 1
        );
        let (vir, _) = lower(&src, &[]);
        vir.lines().filter(|l| l.contains(" = ")).count()
    };
    let (few, many) = (statements(8), statements(18));
    assert!(many <= few + 100, "{few} for 8 levels, {many} for 18");
}

/// The same for types that are small as values, at a depth with a billion mentions: lowering's
/// walks over a type look at each part once.
#[test]
fn thirty_levels_of_function_and_map_types_are_built() {
    for body in ["(a: L#, b: L#) => L#", "Map<string, [L#, L#]>"] {
        let mut src = "type L0 = { v: number };\n".to_string();
        for i in 1..30 {
            let used = body.replace("L#", &format!("L{}", i - 1));
            src += &format!("type L{i} = {used};\n");
        }
        src += "function id<T>(x: T): T { return x; }
async function g(): Promise<L29 | null> { return null; }
const xs: L29[] = [];
let u: L29 | undefined;
console.log(xs.map((q) => id(q)).length, id(u) === undefined);
g().then((r) => console.log(r === null));
";
        lower(&src, &[]);
    }
}

/// A record literal in a program whose objects can form a cycle, so that the first pass doesn't
/// start from the literal's type.
const RECORD_IN_CYCLE: &str = "
class Item {
  next: Item | null = null;
  names: Record<string, number> = { a: 1, b: 2 };
}
const a = new Item();
const b = new Item();
a.next = b;
b.next = a;
let k = \"a\";
a.names[\"c\"] = 3;
console.log(a.next.names[k], Object.keys(a.names).join());
";

/// A write through a view found by a generic function's conversion, and functions held as `any`: these
/// may have properties then, whose getters are called.
const VIEW_IN_GENERIC: &str = "
interface Counter { n: number; label?: string; }
interface Holder { name: string; counter: Counter; }
function cast<T>(u: unknown): T { return u as T; }
const counter = { n: 1, label: \"c\" };
const init = { name: \"b\", counter };
const h = cast<Holder>(init);
h.counter.n = 2;
console.log(counter.n, JSON.stringify(h));
";

/// A function that asked too early whether something is used is lowered again in the same pass, so
/// what it shares then takes no pass more (late_answers.rs), and the program is the same.
#[test]
fn an_answer_that_turns_within_a_pass_takes_no_pass_more() {
    for (src, late, pass_by_pass) in [
        (RECORD_IN_CYCLE, 2, 3),
        (KEYS_OF_ANY, 2, 4),
        (KEPT_AS_ANY, 2, 3),
        (VIEW_OF_ANY, 3, 4),
    ] {
        let (vir, err) = lower(src, &[("VELT_LOWER_PROFILE", "1")]);
        assert_eq!(passes(&err).len(), late, "{src}\n{err}");
        let whole_env = [("VELT_LOWER_WHOLE", "1"), ("VELT_LOWER_PROFILE", "1")];
        let (whole, err) = lower(src, &whole_env);
        assert_eq!(passes(&err).len(), pass_by_pass, "{src}\n{err}");
        assert!(
            vir == whole,
            "VIR differs from lowering every pass whole: {src}"
        );
    }
}

/// The pass that learns that functions may have properties knows that a getter of one may be called.
/// (With the build cache the first program of its kind takes passes for std's own start.)
#[test]
fn the_getters_of_functions_properties_take_no_pass_of_their_own() {
    let env = [("VELT_LOWER_PROFILE", "1"), ("VELT_BUILD_CACHE", "off")];
    let (_, err) = lower(VIEW_IN_GENERIC, &env);
    assert_eq!(passes(&err).len(), 3, "{err}");
}

/// A loop over an `any` that holds a `Map` asks the map for its walk by a name that only std has.
/// The class of the walk is found in the pass that finds the loop.
const MAP_WALKED: &str = "
const m: any = new Map<string, number>([[\"a\", 1]]);
for (const e of m) {
  console.log(e[0]);
}
";

/// The same of a `Set`, whose walk is its iterator, and of a loop in an `async` function.
const ALL_WALKED: &str = "
class P { constructor(public n: number) {} }
const s = new Set<P>([new P(2)]);
const m = new Map<string, Set<P>>([[\"x\", s]]);
const held: any[] = [s, m, [1], \"ab\"];
for (const h of held) { for (const e of h) { console.log(typeof e); } }
async function f(x: any): Promise<number> { let n = 0; for (const e of x) { n++; await Promise.resolve(); } return n; }
console.log(await Promise.all(held.map((h) => f(h))));
";

#[test]
fn the_walks_of_maps_and_sets_held_as_any_take_no_pass_of_their_own() {
    for src in [MAP_WALKED, ALL_WALKED] {
        let (_, err) = lower(src, &[("VELT_LOWER_PROFILE", "1")]);
        assert_eq!(passes(&err).len(), 2, "{err}");
    }
}

/// A golden of `lang`, as [`lower`] takes it.
fn golden(name: &str) -> String {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden/lang/");
    std::fs::read_to_string(format!("{root}{name}.velt")).unwrap()
}

/// How many functions a pass that was kept lowered again (`Cx::kept_but_interior`).
fn kept(stderr: &str) -> Vec<usize> {
    (stderr.lines())
        .filter_map(|l| l.split_once(" kept: ")?.1.split(' ').next()?.parse().ok())
        .collect()
}

/// A pass that finds nothing but types borrowed inside counted objects is the program's, once the
/// functions that asked about them are lowered again: no pass more, and the same program.
#[test]
fn a_pass_that_only_learns_of_borrowed_types_is_kept() {
    let src = golden("rwlock_read_splice_copy");
    let (vir, err) = lower(&src, &[("VELT_LOWER_PROFILE", "1")]);
    assert_eq!((passes(&err).len(), kept(&err)), (3, vec![0]), "{err}");
    let whole_env = [("VELT_LOWER_WHOLE", "1"), ("VELT_LOWER_PROFILE", "1")];
    let (whole, err) = lower(&src, &whole_env);
    assert_eq!((passes(&err).len(), kept(&err)), (4, vec![]), "{err}");
    assert!(vir == whole, "VIR differs from lowering every pass whole");
}

const LEARNED_LATE: [&str; 4] = [
    "rwlock",
    "proxy_has",
    "widen_fresh_detached",
    "tuple_result_infer",
];

/// With `VELT_LOWER_LATE_INTERIOR` every pass learns these types itself, so the last one lowers all
/// that asked again: std's array methods, whose code asks whether two references may be to one
/// array, and the functions whose params are marked by it. The program is the same.
#[test]
fn functions_lowered_again_for_borrowed_types_are_those_of_another_pass() {
    for name in LEARNED_LATE {
        let src = golden(name);
        let (vir, _) = lower(&src, &[]);
        let env = [
            ("VELT_LOWER_LATE_INTERIOR", "1"),
            ("VELT_LOWER_PROFILE", "1"),
        ];
        let (late, err) = lower(&src, &env);
        assert!(
            kept(&err).last().is_some_and(|n| *n > 20),
            "{name}: no function lowered again\n{err}"
        );
        assert!(vir == late, "{name}: the VIR differs");
    }
}

/// Asks for the keys of `any` values: the `any` tables made before that is known lack the slot,
/// and all of std's code for it.
const KEYS_OF_ANY: &str = "
const row: any = [3, 1, 2];
const point: any = { x: 1, y: 2 };
for (const v of [row, point]) {
  console.log(Object.keys(v).length, Reflect.ownKeys(v).length);
}
";

/// An object converted to `any` before the program is known to compare such values.
const KEPT_AS_ANY: &str = "
interface Size { w: number; h: number; }
class Box { held: any; constructor(v: any) { this.held = v; } }
function main() {
  const s: Size = { w: 1, h: 2 };
  const b = new Box(s);
  const seen = new Set<any>();
  seen.add(b.held);
  console.log(seen.has(b.held), s.w);
}
";

/// An `any` cast to an interface type its object isn't declared to have: a view of it, whose
/// maker no code asks for while no type is known to hold a view.
const VIEW_OF_ANY: &str = "
interface Named { name: string; }
class Person { name = \"Ann\"; age = 3; }
function rename(n: Named): void { n.name = \"Bo\"; }
const p = new Person();
const held: any = p;
rename(held as Named);
console.log(p.name, p.age);
";

/// An error passing on into a union of more classes changes its tag, in as much code for forty
/// classes as for eight: member by member, a program whose functions throw many classes grew with
/// the square of their number.
#[test]
fn an_error_of_many_classes_passes_on_in_code_of_one_size() {
    let blocks = |classes: usize| {
        let mut src = "class Last extends Error {}\n".to_string();
        for i in 0..classes {
            src += &format!("class E{i} extends Error {{}}\n");
        }
        src += "function first(n: number): number {\n";
        for i in 0..classes {
            src += &format!("  if (n === {i}) {{\n    throw new E{i}(\"e\");\n  }}\n");
        }
        src += "  return n;
}
function passesOn(n: number): number {
  if (n < 0) {
    throw new Last(\"last\");
  }
  return first(n) + first(n + 1) + first(n + 2);
}
try {
  console.log(passesOn(process.argv.length));
} catch (e) {
  console.log(e.message);
}
";
        let (vir, _) = lower(&src, &[]);
        let body = (vir.split("\nfn#").skip(1))
            .find(|f| (f.lines().next()).is_some_and(|l| l.contains("8passesOn(")))
            .unwrap_or_else(|| panic!("no `passesOn` in\n{vir}"));
        body.matches("\n  bb").count()
    };
    let (few, many) = (blocks(8), blocks(40));
    assert!(few > 5, "{few} blocks");
    assert_eq!(few, many);
}
