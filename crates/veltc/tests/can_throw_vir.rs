//! With one error type every function type and every slot of an interface may throw by its type;
//! lowering finds which do (velt_vir `can_throw`). A step of an array's iterator has a plain result
//! unless a generator of the program throws: they share `Iterator`'s slot, and a `Result` in it cost
//! a loop over an `Iterable` nearly three times its instructions (#7066).

mod no_window;
mod test_dir;

fn release_vir(src: &str) -> String {
    vir(src, &["build", "--release", "main.velt", "--emit", "vir"])
}

fn vir(src: &str, args: &[&str]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The size of what `ArrayIterator<i64>`'s `next` gives, in a program that loops over an array as an
/// `Iterable` and over a generator with the body `steps`.
fn step_size(steps: &str) -> u32 {
    let vir = release_vir(&format!(
        "function sum(src: Iterable<i64>): i64 {{
  let n: i64 = 0;
  for (const x of src) {{ n += x; }}
  return n;
}}
function* steps(end: i64): Generator<i64> {{ {steps} }}
function main() {{
  const xs: i64[] = [1, 2, process.argv.length as i64];
  console.log(sum(xs));
  try {{ console.log(sum(steps(3))); }} catch (e) {{ console.log(\"caught\"); }}
}}
"
    ));
    let next = (vir.split("\nfn#").skip(1))
        .find(|f| (f.lines().next()).is_some_and(|l| l.contains("ArrayIteratorM4next")))
        .expect("the array's iterator is stepped through the interface");
    let out = (next.lines())
        .find(|l| l.contains("// ret.out"))
        .expect("its result goes to the caller's place");
    let size = out.split("dereferenceable(").nth(1).expect("a size");
    size[..size.find(')').expect("a number")].parse().unwrap()
}

#[test]
fn a_step_is_plain_unless_a_generator_throws() {
    let plain = step_size("for (let i: i64 = 0; i < end; i++) { yield i; }");
    let throwing = step_size("yield 1; if (end > 2) { throw new Error(\"no\"); } yield 2;");
    assert_eq!(plain, 16);
    assert!(throwing > plain, "{throwing}");
}

/// Has a `Promise<A>` a result slot for an error in the program with `more` beside an async function
/// that makes one and can't throw?
fn promise_may_reject(more: &str) -> bool {
    let vir = release_vir(&format!(
        "class A {{ constructor(public n: number) {{}} }}
async function plain(n: number): Promise<A> {{ await yieldNow(); return new A(n); }}
async function given(p: Promise<A>): Promise<number> {{ return (await p).n; }}
{more}
async function main() {{
  const all = await Promise.all([plain(1), plain(process.argv.length)]);
  console.log(all[0].n, await given(plain(2)));
  await more();
}}
"
    ));
    vir.contains("Result<A, std/prelude/errors::Error>")
}

/// A promise keeps a plain result where nothing in the program makes one of its value type reject:
/// a `Result` in each cost a join of a thousand a quarter more instructions (#7066).
#[test]
fn a_promise_has_a_slot_for_an_error_only_where_one_of_its_type_rejects() {
    let plain = [
        "async function more() {}",
        // One of another type rejects.
        "class B { b = 1; }
async function bad(n: number): Promise<B> { if (n > 1) { throw new Error(\"no\"); } return new B(); }
async function more() { try { await bad(2); } catch (e) { console.log(\"caught\"); } }",
        // Settled by hand, where nobody has a `reject` and the executor throws nothing.
        "async function more() { console.log((await new Promise<A>((ok) => ok(new A(4)))).n); }",
        "async function more() { console.log((await new Promise<A>((ok, no) => ok(new A(4)))).n); }",
        "async function more() {
  const r = Promise.withResolvers<A>();
  r.resolve(new A(4));
  console.log((await r.promise).n);
}",
    ];
    for more in plain {
        assert!(!promise_may_reject(more), "{more}");
    }
    let rejecting = [
        "async function bad(n: number): Promise<A> { if (n > 1) { throw new Error(\"no\"); } return new A(n); }
async function more() { try { await bad(2); } catch (e) { console.log(\"caught\"); } }",
        // Through the type argument of a call.
        "async function mapped<T, U>(p: Promise<T>, f: (t: T) => U): Promise<U> { return f(await p); }
async function more() {
  try { await mapped(plain(3), (a): A => { if (a.n > 2) { throw new Error(\"no\"); } return a; }); }
  catch (e) { console.log(\"caught\"); }
}",
        "async function more() {
  try { await new Promise<A>((_, reject) => reject(new Error(\"no\"))); }
  catch (e) { console.log(\"caught\"); }
}",
        "function low(n: number): number { if (n > 1) { throw new Error(\"no\"); } return n; }
async function more() {
  try { await new Promise<A>((ok) => ok(new A(low(2)))); } catch (e) { console.log(\"caught\"); }
}",
        "async function more() {
  try { await new Promise<A>((ok, no) => { setTimeout(() => no(new Error(\"no\")), 1); }); }
  catch (e) { console.log(\"caught\"); }
}",
        "async function more() {
  const { promise, reject } = Promise.withResolvers<A>();
  reject(new Error(\"no\"));
  try { await promise; } catch (e) { console.log(\"caught\"); }
}",
        // Taken out of an `any`, which may hold one of another type that rejects.
        "async function more() { const x: any = plain(3); console.log((await (x as Promise<A>)).n); }",
    ];
    for more in rejecting {
        assert!(promise_may_reject(more), "{more}");
    }
}

/// A program with a proxy whose trap throws. A field of a class or an object type no proxy stands
/// in for runs no trap, nor does one of the `this` a constructor makes: `ObjectPrototype`'s
/// constructor counted as throwing, and with it every arm of an `Object.getPrototypeOf` (#7066).
#[test]
fn a_field_throws_only_where_a_proxy_may_stand_in() {
    let dir = test_dir::TestDir::new();
    let src = "class Point {
  constructor(public x: number) { this.x = x + 1; this.x += 1; }
  twice(): number { return this.x * 2; }
}
class Plain { constructor(public x: number) {} }
function watched(p: Point): Point {
  return new Proxy(p, {
    get(t: any, k: string | symbol): any {
      if (k === \"x\" && t.x > 6) { throw new Error(\"no\"); }
      return Reflect.get(t, k);
    },
  }) as Point;
}
function isPlain(v: any): boolean { return Object.getPrototypeOf(v) === Object.prototype; }
function main() {
  try { console.log(watched(new Point(9)).twice()); } catch (e) { console.log(\"caught\"); }
  console.log(isPlain({ a: 1 }), isPlain(new Plain(1)));
}
";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let vir = String::from_utf8_lossy(&out.stdout);
    let throws = |name: &str| {
        let mut fns = vir.split("\nfn#").skip(1);
        let f = fns.find(|f| f.lines().next().is_some_and(|l| l.contains(name)));
        f.expect("the function is lowered").contains("// ret.out")
    };
    assert!(!throws("ObjectPrototypeM11constructor"), "no proxy is one");
    assert!(!throws("PointM11constructor"), "its `this` is new");
    assert!(throws("PointM5twice"), "its `this` may be a proxy");
}

/// A method of std's called through an `any` alone has no caller in any body: what it calls makes
/// promises that reject all the same (`Response.text` reads the body by an async function). Strict
/// lowering stops at an error it was told doesn't come.
#[test]
fn what_a_method_called_through_an_any_calls_may_reject() {
    let dir = test_dir::TestDir::new();
    let src = "const r: any = new Response(\"a\");
console.log(await r.text());
try { await r.text(); console.log(\"no\"); } catch (e) { console.log(\"caught\"); }
";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_CAN_THROW", "strict")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a\ncaught\n", "{err}");
}

/// Under WASI std's writer has the types of its `write` and `errno` in common with functions of the
/// program: that these throw says nothing of a string's buffer, whose hook ends the program with what
/// standard output holds where the string is too long.
#[test]
fn a_string_s_buffer_throws_nothing_under_wasi() {
    let dir = test_dir::TestDir::new();
    let src = "function drive(write: (fd: i32, p: usize, n: usize) => isize, last: () => i32): i32 {
  return write(1, 2, 3) > 0 ? last() : 0;
}
const n = process.argv.length as i32;
try {
  console.log(drive((fd, p, n) => { if (fd > 0) { throw new Error(\"write\"); } return 1; }, () => 1));
} catch (e) {
  console.log(`${e}`);
}
try {
  console.log(drive(() => 1, () => { if (n > 0) { throw new RangeError(\"last\"); } return 1; }));
} catch (e) {
  console.log(`${e}`);
}
";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--target", "wasm32-wasip1"])
        .args(["--emit", "vir"])
        .current_dir(dir.path())
        .env("VELT_CAN_THROW", "strict")
        .output()
        .unwrap();
    // Lowering stops at a builder made by a hook that may throw (`Call::emit_at`).
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    let vir = String::from_utf8_lossy(&out.stdout);
    assert!(vir.contains("strbufNew"), "std's hook isn't in the program");
}

/// How `fn_name` starts the promises it keeps in a program with `rest`: for each, whether it is watched
/// for a rejection nobody takes.
fn starts(fn_name: &str, rest: &str) -> Vec<bool> {
    // A debug build: a release build has none of them left as a function of its own.
    let src = format!(
        "let seen = 0;
async function calm(n: number): Promise<void> {{ await yieldNow(); seen += n; }}
async function loud(n: number): Promise<void> {{ await yieldNow(); if (n > 5) {{ throw new RangeError(\"no\"); }} seen += n; }}
{rest}
async function main() {{
  await Promise.all(keep(process.argv.length));
  await new Promise<void>((done) => setTimeout(done, 1));
  console.log(seen);
}}
"
    );
    let vir = vir(&src, &["build", "main.velt", "--emit", "vir"]);
    let body = (vir.split("\nfn#").skip(1))
        .find(|f| (f.lines().next()).is_some_and(|l| l.contains(fn_name)))
        .unwrap_or_else(|| panic!("no `{fn_name}`"));
    (body.lines())
        .filter(|l| l.contains("schedStart(") && l.contains("call"))
        .map(|l| l.contains(", true)"))
        .collect()
}

/// A promise started where it is made is watched only where its function may throw, whatever others of
/// its type do: each timer that had run was asked whether it had rejected (#7066).
#[test]
fn a_promise_is_watched_only_where_its_function_may_throw() {
    let keep = "function keep(n: number): Promise<void>[] { return [calm(n), loud(n)]; }";
    assert_eq!(starts("V4keep", keep), [false, true]);
    let timers = starts("timersN8schedule", keep);
    assert!(!timers.is_empty() && !timers.contains(&true), "{timers:?}");
}

/// How often `main` asks where a child's error was thrown, in a `Promise.all` of `children`.
fn error_exits(children: &str) -> usize {
    let vir = vir(
        &format!(
            "async function calm(n: number): Promise<number> {{ await yieldNow(); return n; }}
async function loud(n: number): Promise<number> {{ await yieldNow(); if (n > 5) {{ throw new RangeError(\"no\"); }} return n; }}
async function main() {{
  const n = process.argv.length;
  try {{
    console.log(await Promise.all([{children}]));
  }} catch (e) {{
    console.log(\"caught\");
  }}
}}
"
        ),
        &["build", "main.velt", "--emit", "vir"],
    );
    let body = (vir.split("\nfn#").skip(1))
        .find(|f| (f.lines().next()).is_some_and(|l| l.contains("V4main$poll")))
        .expect("the poll of `main`");
    (body.lines()).filter(|l| l.contains("8thrownAt(")).count()
}

/// A child of a `Promise.all` that throws nothing is asked for no error, also beside one that may: each
/// child had the way out of a rejection written out three times (#7066).
#[test]
fn only_the_children_that_may_throw_are_asked_for_an_error() {
    let one = error_exits("loud(n)");
    assert!(one > 0);
    assert_eq!(error_exits("loud(n), calm(1), calm(2), calm(3)"), one);
    assert_eq!(error_exits("calm(1), calm(2), loud(n), calm(3)"), one);
    assert!(error_exits("loud(n), calm(1), loud(2)") > one);
}

/// Strict lowering writes a tag that is neither a value's nor an error's before a call that may
/// throw, and stops the program that still has it after the call: a function that was called by
/// another form than it has. A build without it has none of that.
#[test]
fn strict_calls_look_for_a_result_nobody_wrote() {
    let dir = test_dir::TestDir::new();
    let src = "function limited(n: number): number { if (n > 5) { throw new RangeError(\"over\"); } return n; }
const fs: ((n: number) => number)[] = [limited];
try { for (const f of fs) { console.log(f(1)); } } catch (e) { console.log(String(e)); }
";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    for (how, looks) in [("strict", true), ("", false)] {
        let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "main.velt", "--emit", "vir"])
            .current_dir(dir.path())
            .env("VELT_CAN_THROW", how)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        let vir = String::from_utf8_lossy(&out.stdout);
        let has = vir.contains("gave neither a value nor an error");
        assert_eq!(has, looks, "VELT_CAN_THROW={how}");
    }
}

/// `VELT_CAN_THROW=why` names the types a function was asked about for: of one that several types
/// share (a read of a list seen through an `any`), one of them stands for them all.
#[test]
fn why_is_told_of_a_function_that_types_share() {
    let dir = test_dir::TestDir::new();
    let src = "class Spot { constructor(public x: number, public y: number) {} }
const saved = (): any => ({ near: [[1], [2]], spots: [new Spot(1, 2)] });
function load(from: any): number {
  const near = from.near as u32[][];
  const spots = from.spots as Spot[];
  return near[1]![0]! + spots[0]!.y;
}
console.log(load(saved()));
";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .env("VELT_CAN_THROW", "why")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("can_throw: load"), "{said}");
}

/// std's `vec3f` and `vec4f` tell their overloads apart with casts that never fail: neither may throw,
/// in a program whose getters may too, so that a vector comes back in a register. As ones that may,
/// they made functions of plain arithmetic run two thirds more instructions.
#[test]
fn a_vector_comes_back_in_a_register_where_getters_may_throw() {
    let src = "import { vec2f, vec3f, vec4f } from \"velt/gpu\";
class Odd { get value(): number { if (process.argv.length > 90) { throw new Error(\"no\"); } return 1; } }
function read(x: any): number { return x.value; }
function main() {
  const n = process.argv.length as f32;
  try { console.log(read(new Odd())); } catch (e) { console.log(\"caught\"); }
  console.log(vec3f(n, 1, 2), vec3f(vec2f(n, 1), 2), vec4f(n, 1, 2, 3), vec4f(vec3f(n, 1, 2), 3));
}
";
    let vir = vir(src, &["build", "main.velt", "--emit", "vir"]);
    for name in ["P5vec3fN5vec3f", "P5vec4fN5vec4f"] {
        let line = (vir.lines())
            .find(|l| l.starts_with("fn#") && l.contains(name))
            .unwrap_or_else(|| panic!("no function {name}"));
        assert!(line.contains("-> v128"), "{line}");
    }
}

/// A sort of elements that need a drop keeps the order they came in, for an error that ends it: only
/// where the comparator may throw one. A debug build has no code for it either.
#[test]
fn a_sort_that_can_t_throw_keeps_no_order_to_put_back() {
    let sorted = |throws: &str| {
        let src = format!(
            "function main() {{
  const xs = process.argv.map((x) => x + \"!\");
  xs.sort((a, b) => {{ {throws} return a.length - b.length; }});
  console.log(xs.length);
}}
"
        );
        vir(&src, &["build", "main.velt", "--emit", "vir"]).contains("putBack")
    };
    assert!(!sorted(""));
    assert!(sorted("if (a === \"\") { throw new Error(\"no\"); }"));
}
