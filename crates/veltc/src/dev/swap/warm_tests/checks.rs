//! The checks after the modes in a reload, asked again of what reaches an edit alone (velt_sema
//! `kept_checks.rs`). `Differential` compares each version with a cold build; a debug compiler, or one
//! with `VELT_RELOAD_CHECK`, compares each short way with the whole one.

use super::differential::{Differential, Reload};

/// Each of `steps`, one after another from the check of `src`, there and back.
fn series(src: &str, steps: &[(&str, &str)]) {
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    for (from, to) in steps {
        assert!(src.contains(from), "{from}");
        let edited = src.replacen(from, to, 1);
        for text in [&edited, &src.to_string()] {
            match d.reload(&[("main.velt", text)]) {
                Reload::Warm => {}
                // The next save is still compared with a cold build of its own.
                Reload::Refused(why) => {
                    let of_the_edit = ["the edit changes ", "the cold check: "];
                    assert!(
                        of_the_edit.iter().any(|r| why.starts_with(r)),
                        "{to}: {why}"
                    );
                }
            }
        }
    }
}

/// `main` lets `c` refer into `a` over the call: a share only where something below may replace `a.c`.
/// The edit is in what the call reaches in two steps.
#[test]
fn what_a_call_replaces_is_followed_however_far() {
    let src = "class C { n: number = 1; }
class A { c: C = new C(); }
function deep(a: A): void { console.log(a.c.n); }
function mid(a: A): void { deep(a); }
function top(a: A): void { mid(a); }
function main() { const a = new A(); const c = a.c; top(a); console.log(c.n, a.c.n); }
";
    series(
        src,
        &[
            ("console.log(a.c.n);", "a.c = new C(); a.c.n = 7;"),
            ("{ mid(a); }", "{ mid(a); a.c = new C(); }"),
            ("console.log(a.c.n);", "console.log(a.c.n + 1);"),
        ],
    );
}

/// Code that runs where nothing is called by name: a getter, a function a constant holds, a closure
/// known by its type, a dispose.
#[test]
fn what_runs_without_a_call_is_followed_too() {
    let of = |own: &str, call: &str| {
        format!(
            "// (A program that starts with a class and has a `using` builds each edit cold.)
class C {{ n: number = 1; }}
class A {{ c: C = new C(); {own} }}
const poke = (a: A): void => {{ console.log(a.c.n); }};
function let_go(a: A): void {{ console.log(a.c.n + 3); }}
function main() {{
  const a = new A();
  const f = (b: A): void => {{ console.log(b.c.n + 2); }};
  const c = a.c;
  {call}
  console.log(c.n, a.c.n);
}}
"
        )
    };
    let getter = of(
        "get first(): number { return this.c.n; }",
        "console.log(a.first);",
    );
    series(
        &getter,
        &[("{ return this.c.n; }", "{ this.c = new C(); return 3; }")],
    );
    series(
        &of("", "poke(a);"),
        &[("{ console.log(a.c.n); }", "{ a.c = new C(); }")],
    );
    series(
        &of("", "f(a);"),
        &[("{ console.log(b.c.n + 2); }", "{ b.c = new C(); }")],
    );
    series(
        &of("[Symbol.dispose](): void { let_go(this); }", "using u = a;"),
        &[("{ console.log(a.c.n + 3); }", "{ a.c = new C(); }")],
    );
}

/// A hook itself is edited: it replaces a part from now on, or puts one back. Three things ask `use`
/// again for that, each alone enough: a hook is among what the edit reaches, `use` looks at hooks it
/// doesn't name, and the places such code may write are others.
#[test]
fn an_edited_hook_is_asked_of_those_that_run_it() {
    let src = "class C { n: number = 1; }
class A { c: C = new C(); k: number = 0; toString(): string { this.k += 1; return \"A\"; } }
class R { a: A = new A(); }
function early<T>(q: T): void { console.log(`first ${q}`); }
function use(c: C, a: A): void { early(a); console.log(c.n, a.c.n); }
function main() {
  const r = new R();
  use(r.a.c, r.a);
}
";
    series(
        src,
        &[
            ("this.k += 1;", "this.c = new C();"),
            ("this.k += 1;", "this.k += 2;"),
        ],
    );
}

/// A call of a function value may run any of the program's: a function whose check asked about them all
/// is asked again when one of them is another, though it names none.
#[test]
fn a_function_value_nobody_names_is_asked_about() {
    let src = "class C { n: number = 1; }
class A { c: C = new C(); }
const all: ((a: A) => void)[] = [];
let kept: C | null = null;
function use(a: A, c: C): void { for (const f of all) f(a); console.log(c.n, a.c.n); }
function main() {
  all.push((a) => { console.log(a.c.n); });
  all.push((a) => { console.log(a.c.n + 1); });
  const a = new A();
  use(a, a.c);
  console.log(kept === null, a.c.n);
}
";
    series(
        src,
        &[
            ("console.log(a.c.n + 1);", "kept = a.c;"),
            ("console.log(a.c.n + 1);", "a.c.n = 5;"),
            ("console.log(a.c.n + 1);", "a.c = new C();"),
        ],
    );
}

/// What runs under a lock: two calls below its callback, through a parameter that takes the callback,
/// and a lock that comes and goes with the edit.
#[test]
fn what_runs_under_a_lock_is_followed() {
    let src = "class Item { tags: string[] = []; }
function deep(l: Item[]): void { l.push(new Item()); }
function mid(l: Item[]): void { deep(l); }
function locked(m: Mutex<Item[]>, f: (l: Item[]) => void): void { m.with(f); }
function apart(m: Mutex<Item[]>): number { return m.with((l) => l.length); }
function main() {
  const m = new Mutex<Item[]>([]);
  const it = new Item();
  m.with((l) => { mid(l); });
  locked(m, (l) => { mid(l); });
  console.log(apart(m), it.tags.length);
}
";
    series(
        src,
        &[
            (
                "l.push(new Item());",
                "l.push(new Item()); l.push(new Item());",
            ),
            (
                "return m.with((l) => l.length);",
                "return m.with((l) => l.length + 1);",
            ),
            ("return m.with((l) => l.length);", "return 2;"),
            (
                "locked(m, (l) => { mid(l); });",
                "locked(m, (l) => { mid(l); l.push(it); });",
            ),
            (
                "console.log(apart(m), it.tags.length);",
                "console.log(apart(m) + 1, it.tags.length);",
            ),
        ],
    );
}

/// What the edited function does with `q` stays "reads it": no caller is another by that. But it now
/// converts it to text, which runs a `toString` that replaces `a.c`, so `hold`, however far above,
/// must share `c` instead of referring into `a`.
#[test]
fn a_function_that_starts_to_run_a_hook_is_followed_to_those_that_hold_a_part() {
    let of = |own: &str, call: &str| {
        format!(
            "class C {{ n: number = 1; }}
class A {{ c: C = new C(); toString(): string {{ this.c = new C(); this.c.n = 5; return \"A\"; }} }}
function early<T>(q: T): void {{ console.log(`first ${{q}}`); }}
function deep(q: A): void {{ console.log(\"q\"); }}
{own}
function hold(a: A): void {{ const c = a.c; {call} console.log(c.n, a.c.n); }}
function main() {{ early(new A()); hold(new A()); }}
"
        )
    };
    let through = [
        // Two calls away.
        (
            "function mid(q: A): void { deep(q); }
function top(q: A): void { mid(q); }",
            "top(a);",
        ),
        // Constants that hold a function, one of them in an object, one read from another.
        ("const poke = (a: A): void => { deep(a); };", "poke(a);"),
        (
            "const o = { poke: (a: A): void => { deep(a); } };",
            "o.poke(a);",
        ),
        (
            "const poke = (a: A): void => { deep(a); };
const again = poke;",
            "again(a);",
        ),
        // A method others may stand for, and a closure another function makes.
        (
            "class X { go(q: A): void { deep(q); } }
class Y extends X { override go(q: A): void { console.log(\"y\"); } }
const xs: X[] = [new X(), new Y()];",
            "for (const x of xs) x.go(a);",
        ),
        (
            "function make() { return (x: A): void => { deep(x); }; }",
            "const f = make(); f(a);",
        ),
        (
            "const all: ((a: A) => void)[] = [];
function fill(): void { all.push((a) => { deep(a); }); }",
            "fill(); for (const f of all) f(a);",
        ),
    ];
    for (own, call) in through {
        series(&of(own, call), &[("console.log(\"q\");", "early(q);")]);
    }
}

/// What the check made of a function that no edit reaches is in the next version too.
#[test]
fn what_the_check_changed_elsewhere_stays() {
    let src = "class C { n: number = 1; }
class A { c: C = new C(); }
function change(a: A): void { a.c = new C(); }
function hold(a: A): void { const c = a.c; change(a); console.log(c.n, a.c.n); }
function apart(n: number): number { return n + 1; }
function main() { hold(new A()); console.log(apart(1)); }
";
    series(src, &[("n + 1", "n + 2 * n")]);
}

/// Code two calls below a lock's callback starts to use the module's state: refused, as in a cold build.
#[test]
fn state_used_under_a_lock_is_found_again() {
    let src = "let count = [0];
function deep(l: number[]): void { l.push(1); }
function mid(l: number[]): void { deep(l); }
function main() {
  const m = new Mutex<number[]>([]);
  m.with((l) => { mid(l); });
  count.push(1);
  console.log(m.with((l) => l.length), count.length);
}
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let edited = src.replace("l.push(1);", "l.push(1); count.push(2);");
    match d.reload(&[("main.velt", &edited)]) {
        Reload::Refused(why) => assert!(why.contains("may use module state"), "{why}"),
        Reload::Warm => panic!("accepted"),
    }
}

/// An edit in the callback of a lock, or in what tells which function that is, changes what is copied
/// across the lock: a program without module state, whose callbacks are given in every way
/// `ownership::check_locked` follows.
#[test]
fn a_callback_of_a_lock_is_found_however_it_is_given() {
    let of = |own: &str, body: &str| {
        format!(
            "class Inner {{ n: number = 0; }}
class State {{ a: Inner = new Inner(); b: Inner = new Inner(); }}
{own}
function main() {{
  const m = shared(new Mutex<State>(new State()));
  const out: Inner[] = [];
  {body}
  console.log(out[0].n, out.length);
}}
"
        )
    };
    let given = [
        ("", "m.with((s) => { out.push(s.a); });"),
        ("", "const f = (s: State) => { out.push(s.a); }; m.with(f);"),
        (
            "function make(out: Inner[]): (s: State) => void { return (s: State) => { out.push(s.a); }; }",
            "m.with(make(out));",
        ),
        (
            "function forward(m: shared<Mutex<State>>, f: (s: State) => void): void { m.with(f); }",
            "const f = (s: State) => { out.push(s.a); }; forward(m, f);",
        ),
        (
            "function pick(s: State, out: Inner[]): void { out.push(s.a); }",
            "const f = (s: State) => { pick(s, out); }; m.with(f);",
        ),
        (
            "function pick(s: State): Inner { return s.a; }",
            "m.with((s) => { out.push(pick(s)); });",
        ),
    ];
    for (own, body) in given {
        let src = of(own, body);
        series(
            &src,
            &[("s.a", "s.b"), ("out.push(", "out.push(new Inner(), ")],
        );
    }
    // Which of two it is.
    let src = of(
        "function make(out: Inner[]): (s: State) => void {
  const f = (s: State) => { out.push(s.a); };
  const g = (s: State) => { out.push(new Inner()); };
  console.log(typeof g);
  return f;
}",
        "m.with(make(out));",
    );
    series(&src, &[("return f;", "return g;")]);
    // Which of two parameters.
    let src = of(
        "function forward(m: shared<Mutex<State>>, f: (s: State) => void, g: (s: State) => void): void { m.with(f); g(new State()); f(new State()); }",
        "forward(m, (s) => { s.b.n += 1; }, (s) => { out.push(s.a); });",
    );
    series(&src, &[("m.with(f);", "m.with(g);")]);
    // What a function below it does with a part of the state, one and two calls down.
    let src = of(
        "function put(i: Inner, out: Inner[]): void { console.log(i.n); }
function pick(s: State, out: Inner[]): void { put(s.a, out); }",
        "const f = (s: State) => { pick(s, out); }; m.with(f); out.push(new Inner());",
    );
    series(
        &src,
        &[
            ("console.log(i.n);", "out.push(i);"),
            ("put(s.a, out);", "put(s.b, out);"),
            ("put(s.a, out);", "out.push(s.b); put(s.a, out);"),
        ],
    );
    // Another lock is taken below it.
    let src = "class State { a = 0; }
function deep(o: shared<Mutex<State>>): void { console.log(\"x\"); }
function also(o: shared<Mutex<State>>): void { o.with((s) => { s.a += 1; }); }
function main() {
  const m = shared(new Mutex<State>(new State()));
  const o = shared(new Mutex<State>(new State()));
  also(o);
  const f = (s: State) => { deep(o); s.a += 1; };
  m.with(f);
  console.log(m.with((s) => s.a), o.with((s) => s.a));
}
";
    series(src, &[("console.log(\"x\");", "also(o);")]);
}

/// A type an `any` is converted to counts under a lock as any class the program makes dynamic, for the whole
/// program: an edit far from the lock that converts one, or that calls a generic function doing it, makes the
/// callback one to refuse; one that calls it with another type doesn't, nor does any of them in a program
/// that makes no `Handle` dynamic.
#[test]
fn a_type_an_any_is_converted_to_is_asked_of_every_lock() {
    let src = "let calls = 0;
class Handle { [Symbol.dispose](): void { calls += 1; } }
type Point = { x: number; y: number };
type Range = { from: number };
class Waiting { all: Point[] = []; put(e: Point): number { this.all.push(e); return this.all.length; } }
function read<T>(x: any): T { return x as T; }
function relay<T>(x: any): T { return read<T>(x); }
function seen(x: any): number { return (x as Range).from; }
function far(x: any): void { console.log(typeof x); }
function main() {
  const q = shared(new Mutex<Waiting>(new Waiting()));
  far({ x: 1, y: 2, from: 3 });
  const held: any = new Handle();
  console.log(q.with((s) => s.put({ x: 1, y: 2 })), typeof held, calls);
  console.log(relay<Range>({ from: 1 }).from, seen({ from: 2 }));
}
";
    let edits = [
        (
            "if ((x as Point).x > 5) return; console.log(typeof x);",
            true,
        ),
        (
            "if (read<Point>(x).x > 5) return; console.log(typeof x);",
            true,
        ),
        (
            "if (relay<Point>(x).x > 5) return; console.log(typeof x);",
            true,
        ),
        (
            "if (relay<Range>(x).from > 5) return; console.log(typeof x);",
            false,
        ),
    ];
    let all_told = |src: &str| -> Vec<Reload> {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        let mut told = vec![];
        for (to, _) in edits {
            let edited = src.replacen("console.log(typeof x);", to, 1);
            told.push(d.reload(&[("main.velt", &edited)]));
            d.reload(&[("main.velt", src)]);
        }
        told
    };
    let by_the_lock =
        |r: &Reload| matches!(r, Reload::Refused(why) if why.contains("may use module state"));
    let free = src.replace(
        "const held: any = new Handle()",
        "const held = new Handle()",
    );
    let told = all_told(&free);
    assert!(!told.iter().any(by_the_lock), "{told:?}");
    let told = all_told(src);
    let as_expected = (told.iter().zip(edits)).all(|(r, (_, refused))| match refused {
        true => by_the_lock(r),
        false => matches!(r, Reload::Warm),
    });
    assert!(as_expected, "{told:?}");
}

/// And where no generic body is edited, but a call that reaches one through an interface, a base class, a
/// bound or a function value: with other type arguments, or as the first that reaches it. In a generic
/// function the same call stands for another conversion than in the next.
#[test]
fn a_generic_conversion_is_asked_about_however_it_is_reached() {
    let src = "let calls = 0;
class Handle { [Symbol.dispose](): void { calls += 1; } }
type Point = { x: number; y: number };
type Range = { from: number };
class Waiting { all: Point[] = []; put(e: Point): number { this.all.push(e); return this.all.length; } }
interface Reader { read<T>(x: any): void; }
class R implements Reader { read<T>(x: any): void { const y = x as T; console.log(typeof y); } }
class Base<T> { look(x: any): void { console.log(typeof x); } }
class Below<T> extends Base<T> { override look(x: any): void { console.log(typeof (x as T)); } }
function show<T>(x: any): T { return x as T; }
function bound<T extends Reader>(r: T, x: any): void { r.read<Range>(x); }
function relay<T>(r: Reader, x: any): void { r.read<T>(x); }
function still<T>(r: Reader, x: any): void { console.log(typeof x); }
function far(r: Reader, b: Base<Point>, x: any): void { r.read<Range>(x); const f: (x: any) => Range = show; console.log(typeof f(x)); }
function seen(x: any): number { return (x as Range).from; }
function main() {
  const q = shared(new Mutex<Waiting>(new Waiting()));
  far(new R(), new Below<Point>(), { x: 1, y: 2, from: 3 });
  bound(new R(), { from: 1 });
  relay<Range>(new R(), { from: 1 });
  still<Point>(new R(), { from: 1 });
  const held: any = new Handle();
  console.log(q.with((s) => s.put({ x: 1, y: 2 })), typeof held, calls);
  console.log(seen({ from: 2 }));
}
";
    let edits = [
        (
            "console.log(typeof x); }\nfunction far",
            "r.read<T>(x); }\nfunction far",
        ),
        ("{ r.read<Range>(x); const", "{ r.read<Point>(x); const"),
        ("=> Range = show", "=> Point = show"),
        (
            "console.log(typeof f(x));",
            "b.look(x); console.log(typeof f(x));",
        ),
        (
            "void { r.read<Range>(x); }\nfunction relay",
            "void { r.read<Point>(x); }\nfunction relay",
        ),
    ];
    let mut warm = vec![];
    for (from, to) in edits {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        assert!(src.contains(from), "{from}");
        let told = d.reload(&[("main.velt", &src.replacen(from, to, 1))]);
        if !matches!(&told, Reload::Refused(why) if why.contains("may use module state")) {
            warm.push((to, format!("{told:?}")));
        }
    }
    assert!(warm.is_empty(), "{warm:?}");
}

/// And by way of std's generic code, which calls a method of the program's with the types it is called with.
/// (The edit brings a definition too, for which the whole check is asked before the lock checks are.)
#[test]
fn a_generic_conversion_is_asked_about_by_way_of_std() {
    let src = "let calls = 0;
class Handle { [Symbol.dispose](): void { calls += 1; } }
type Point = { x: number; y: number };
type Range = { from: number };
class Waiting { all: Point[] = []; put(e: Point): number { this.all.push(e); return this.all.length; } }
class Like<T> implements ReadonlySetLike<T> {
  xs: T[] = [];
  get size(): usize { return this.xs.length as usize; }
  has(value: T): boolean { const x: any = value; return typeof (x as T) == \"object\"; }
  keys(): Iterator<T> { return this.xs[Symbol.iterator](); }
}
function far(a: Set<Range>, b: Set<Point>, c: ReadonlySetLike<Range>, d: ReadonlySetLike<Point>): void {
  console.log(a.intersection(c).size);
}
function main() {
  const q = shared(new Mutex<Waiting>(new Waiting()));
  const a = new Set<Range>();
  const b = new Set<Point>();
  far(a, b, new Like<Range>(), b);
  const held: any = new Handle();
  console.log(q.with((s) => s.put({ x: 1, y: 2 })), typeof held, calls);
}
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let from = "a.intersection(c).size";
    let edited = src.replacen(from, "a.intersection(c).size, b.intersection(d).size", 1);
    let told = d.reload(&[("main.velt", &edited)]);
    let by_the_lock = matches!(&told, Reload::Refused(why) if why.contains("may use module state"));
    assert!(by_the_lock, "{told:?}");
}

/// The functions C calls are asked about as a lock's callbacks are: an edit that lets it call one on any
/// thread asks the whole program, though the function is the same.
#[test]
fn a_function_an_edit_gives_to_c_is_asked_about() {
    let package = "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"calls\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } } };
";
    let src = "import { CallbackContext, NativeCallback } from \"velt/ffi\";
type Each = (i: i32, ctx: CallbackContext) => void;
let total = 0;
function make(): string {
  const each = new NativeCallback<Each>((i) => { total += i; }, { thread: \"auto\" });
  return typeof each;
}
function main() { console.log(make(), total); }
";
    let files = |src| [("main.velt", src), ("package.velt", package)];
    let mut d = Differential::start(&files(src)).expect("the program builds");
    let told = d.reload(&files(&src.replacen("\"auto\"", "\"any\"", 1)));
    let by_c = matches!(&told, Reload::Refused(why) if why.contains("may not use module state"));
    assert!(by_c, "{told:?}");
}

/// A page as an app writes it: a constant made of functions. A save in one of them is an edit of
/// these: neither the modes nor the checks go over the whole program for the constant around them.
const PAGE: &str = "class Signal { constructor(public value: number) {} }
type Setup = (ends: (() => void)[]) => () => string;
class Component { constructor(readonly setup: Setup) {} }
function component(setup: Setup): Component { return new Component(setup); }
const Page = component((ends) => {
  const presses = new Signal(0);
  const seen: number[] = [];
  const save = () => { presses.value += 1; };
  ends.push(() => { seen.push(presses.value); });
  save();
  return () => [1, 2].map((n) => `${n} ${presses.value}`).join() + seen.length;
});
const count = new Mutex<number>(0);
function bump(): void { count.with((n) => { n += 1; }); }
function main() {
  const ends: (() => void)[] = [];
  const show = Page.setup(ends);
  bump();
  for (const end of ends) end();
  console.log(show());
}
";

#[test]
fn an_edit_in_a_constant_of_functions_asks_nobody_else() {
    let mut d = Differential::start(&[("main.velt", PAGE)]).expect("the program builds");
    let edits = [
        ("presses.value += 1;", "presses.value = presses.value + 2;"),
        (
            "presses.value += 1;",
            "presses.value -= 1; console.log(\"less\");",
        ),
        ("`${n} ${presses.value}`", "`${n} of ${presses.value * 2}`"),
    ];
    for (from, to) in edits {
        assert!(PAGE.contains(from), "{from}");
        let out = d.reload(&[("main.velt", &PAGE.replacen(from, to, 1))]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        let kept = d.kept.as_ref().expect("kept");
        assert_eq!(kept.over_the_whole_program(), None, "{to}");
        assert_eq!(kept.checks_over_the_whole_program(), None, "{to}");
    }
}

/// What the constant's value says beside its functions is of the whole program still: another call
/// around them, and what one of them gives a function that keeps it.
#[test]
fn the_value_around_the_functions_is_followed() {
    series(
        PAGE,
        &[
            ("component((ends) =>", "new Component((ends) =>"),
            ("save();", "ends.push(save);"),
            ("presses.value += 1;", "presses.value += 1; seen.push(4);"),
            ("save();", "count.with((n) => { n += presses.value; });"),
            ("save();", "count.with(() => { save(); });"),
        ],
    );
}

/// A function given for a handler of a wider type leaves a wrapper behind that no code holds
/// (`page::{closure#5}` here): it has the places the edit moved, and is nobody's reason to ask the
/// whole program.
#[test]
fn a_wrapper_nobody_holds_asks_nobody() {
    let src =
        "interface Props { onPress?: () => void | Promise<void>; onMore?: (n: number) => void }
class Node { constructor(readonly tag: string, readonly props: Props) {} }
function h(tag: string, props: Props): Node { return new Node(tag, props); }
let presses = 0;
function page(s: string): string {
  const save = () => { presses += 1; };
  save();
  const a = h(\"a\", { onPress: save });
  const b = h(\"b\", { onMore: save });
  a.props.onPress?.();
  b.props.onMore?.(1);
  return s + a.tag + b.tag;
}
function main() { console.log(page(\"p\"), presses); }
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    for to in ["presses = presses + 2;", "presses = 5 + presses;"] {
        let out = d.reload(&[("main.velt", &src.replacen("presses += 1;", to, 1))]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        let kept = d.kept.as_ref().expect("kept");
        assert_eq!(kept.over_the_whole_program(), None, "{to}");
    }
}

/// The kept check loaded a definition of std's on its way, for a use the edit takes out: the reload has
/// fewer, and none of the answers are asked about one it doesn't have (#8131).
#[test]
fn a_use_of_std_that_is_taken_out_leaves_fewer_definitions() {
    let state = "export interface Shape { area(): number }
export class Sq implements Shape { constructor(public side: number) {} area(): number { return this.side; } }
export class State { a: any = { n: 6, s: \"st\" }; i: Shape = new Sq(3); e: Error = new RangeError(\"far\"); }
";
    let uses = [
        "out.push(String(BigInt(n)));",
        "out.push(btoa(\"a\"));",
        "out.push(new URL(\"http://h/p?x=1\").searchParams.get(\"x\") ?? \"none\");",
    ];
    // Out, or another in its place, whose definitions get the same numbers.
    let edits = uses.iter().enumerate().flat_map(|(i, line)| {
        let next = uses[(i + 1) % uses.len()];
        [(*line, ""), (*line, next)]
    });
    for (line, now) in edits {
        let src = |line: &str| {
            format!(
                "import {{ State }} from \"./state\";
function use(n: number, z: State): string {{
  const out: string[] = [];
  {line}
  return out.join();
}}
async function main() {{ await sleep(1); console.log(\"v\", use(3, new State()), \".\"); }}
"
            )
        };
        let files = [("main.velt", &*src(line)), ("state.velt", state)];
        let mut d = Differential::start(&files).expect("the program builds");
        // Warm, or cold for what the edit changes: an internal error stops `reload`.
        if let Reload::Refused(why) = d.reload(&[("main.velt", &src(now))]) {
            assert!(!why.contains("ICE"), "{line}, now {now}: {why}");
        }
    }
}

/// Tables the mode inference never reads may be others after an edit: a debug compiler, which compares them
/// all, goes on (velt_sema `kept_rules::UNREAD`).
#[test]
fn tables_the_modes_do_not_read_are_let_be() {
    let src = "function seen(a: any): void { console.log(typeof a); }
function far(s: string): void { let n = s.length; const o = { ...{ n, s }, z: 1 }; n += o.z; console.log(n); }
function main() { far(\"b a\"); seen({ q: 1 }); }
";
    let copy = "const o = { ...{ n, s }, z: 1 }; n += o.z;";
    let edits = [
        // No copy that hides no key (`Ctx::whole`), and the program's first `catch`.
        (copy, "n += 1;"),
        (copy, "try { n += 1; } catch { n = 2; }"),
    ];
    series(src, &edits);
    let methods = "class Base { n = 1; go(): void { this.n += 1; } }
class Sub extends Base { override go(): void { super.go(); this.n *= 3; } }
function main() { const s: Base = new Sub(); s.go(); console.log(s.n); }
";
    series(methods, &[("super.go(); this.n *= 3;", "this.n *= 3;")]);
    series(
        methods,
        &[("this.n *= 3;", "this.n *= 3; super.go(); super.go();")],
    );
    // The first read, write and call of a member of an `any`: warm, or cold for what it needs of std.
    for to in [
        "const a: any = { q: n }; n += a.q as number;",
        "const a: any = { q: n }; a.q = 2; n += a.q as number;",
        "const a: any = { q: () => 1 }; n += a.q() as number;",
        "const a: any = n, b: any = s; n += a == b ? 1 : 2;",
    ] {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        if let Reload::Refused(why) = d.reload(&[("main.velt", &src.replacen(copy, to, 1))]) {
            assert!(!why.contains("ICE"), "{to}: {why}");
        }
    }
}

/// The body edited is a method. The closure whose captures change task is in its caller.
#[test]
fn the_first_push_into_a_sent_list_rechecks_the_caller() {
    let src = r#"import { channel } from "velt/sync";
type Work = () => Promise<void>;
class Parcel {
  jobs: Work[] = [];
  add(job: Work): void {}
}
async function main() {
  let n = 0;
  const job: Work = async () => { n++; };
  const local: Work[] = [job];
  const p = new Parcel();
  p.add(job);
  channel<Parcel>(1).trySend(p);
  await local[0]!();
  console.log(n);
}
"#;
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let edited = src.replace("void {}", "void { this.jobs.push(job); }");
    let told = d.reload(&[("main.velt", &edited)]);
    assert!(
        matches!(&told, Reload::Refused(why) if why.contains("modifies captured")),
        "{told:?}"
    );
}
