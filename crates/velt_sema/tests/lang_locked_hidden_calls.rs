//! What a `with` or `read` callback runs without naming it (ownership/locked/hidden.rs): the
//! `toString` or `toJSON` of a value std writes, and the members read through an `any`. A promise
//! one of them starts with the locked value, or the lock it takes again, is an error as where the
//! callback calls it itself.

mod common;

use common::programs::{err_src, ok_src};

const PROMISE: &str = "later(this).catch(() => {});";
const TIMER: &str = "setTimeout(() => { this.n++; }, 1);";
const RELOCK: &str = "m.with((w) => { w.it.n++; });";
const NOTHING: &str = "this.n += 0;";

/// A callback that does `run` with a value whose class has `member`, whose `BODY` is `body`.
fn program(member: &str, body: &str, run: &str, lock: (&str, &str)) -> String {
    let member = member.replace("BODY", body);
    let (class, method) = lock;
    format!(
        "async function later(o: Item): Promise<void> {{ await null; o.n++; }}
class Item {{ n = 1; {member} }}
class State {{ it = new Item(); w: {{ x: Item }} = {{ x: new Item() }}; }}
function helper(x: Item): string {{ return JSON.stringify(x); }}
function generic<T>(x: T): string {{ return JSON.stringify(x); }}
function joined<T>(x: T): string {{ return [x].join(); }}
const m = new {class}(new State());
let out: any = \"\";
m.{method}((v) => {{ out = {run}; }});
console.log(typeof out);
"
    )
}

const WITH: (&str, &str) = ("Mutex", "with");
const READ: (&str, &str) = ("RwLock", "read");
const JSON: &str = "toJSON(): string { BODY return 'j'; }";
const TEXT: &str = "toString(): string { BODY return 's'; }";
const GETTER: &str = "get g(): string { BODY return 'g'; }";
const METHOD: &str = "go(): string { BODY return 'm'; }";
const SETTER: &str = "set s(x: string) { BODY }";

/// The members with what runs each of them.
const RUNS: [(&str, &str); 14] = [
    (JSON, "JSON.stringify(v.it)"),
    (JSON, "JSON.stringify({ a: [v.it] })"),
    (JSON, "JSON.stringify(v)"),
    (JSON, "JSON.stringify(v.it as any)"),
    (JSON, "helper(v.it)"),
    (JSON, "generic(v.it)"),
    (TEXT, "[v.it].join()"),
    (TEXT, "[[v.it]].join()"),
    (TEXT, "`${[v.it]}`"),
    (TEXT, "joined(v.it)"),
    (TEXT, "String(v.it as any)"),
    (GETTER, "(v.it as any).g"),
    (METHOD, "(v.it as any).go()"),
    (SETTER, "((v.it as any).s = 'x')"),
];

#[test]
fn a_promise_a_conversion_starts_with_the_locked_value_is_an_error() {
    for (member, run) in RUNS {
        for body in [PROMISE, TIMER] {
            for lock in [WITH, READ] {
                if lock == READ && member == SETTER {
                    continue;
                }
                let e = err_src(&program(member, body, run, lock));
                assert!(
                    e.contains("starts a promise with the locked value"),
                    "{run}: {e}"
                );
            }
        }
    }
}

#[test]
fn the_lock_a_conversion_takes_again_is_an_error() {
    for (member, run) in RUNS {
        let e = err_src(&program(member, RELOCK, run, WITH));
        assert!(
            e.contains("may use module state: it uses `m`"),
            "{run}: {e}"
        );
    }
}

#[test]
fn a_conversion_that_starts_nothing_is_allowed() {
    for (member, run) in RUNS {
        ok_src(&program(member, NOTHING, run, WITH));
    }
    // Nor one that the callback doesn't run, or not on the locked value.
    for (member, run) in [
        (JSON, "v.it.n"),
        (TEXT, "JSON.stringify(v.it)"),
        (JSON, "String(v.it.n)"),
        (JSON, "[v.it.n].join()"),
        (GETTER, "JSON.stringify(v.it)"),
        (GETTER, "Object.entries(v.it).length"),
        (GETTER, "(v.it as any).n"),
        (JSON, "JSON.stringify(new Item())"),
        (JSON, "JSON.stringify(v.it.n)"),
    ] {
        ok_src(&program(member, PROMISE, run, WITH));
    }
}

/// A class that has such a method is somewhere in the program, but the callback's value holds none.
#[test]
fn a_method_of_a_class_the_value_does_not_hold_is_not_run() {
    ok_src(
        "class Item {
  n = 1;
  toJSON(): string { setTimeout(() => { this.n++; }, 1); return \"x\"; }
}
const m = new Mutex<{ o: { a: number }; data: any }>({ o: { a: 1 }, data: { b: 2 } });
function show<T>(x: T): string { return JSON.stringify(x); }
function main(): void {
  console.log(JSON.stringify(new Item()));
  console.log(m.with((v) => show(v.o)));
  console.log(m.with((v) => JSON.stringify(v.data)));
}
main();
",
    );
    ok_src(
        "interface Closing { close(): void; }
class Server implements Closing {
  n = 0;
  close(): void { setTimeout(() => { this.n++; }, 1); }
  get open(): Promise<number> { return later(this); }
}
async function later(s: Server): Promise<number> { await null; return s.n; }
const m = new Mutex<{ cfg: any; meta: any }>({ cfg: { close: () => 4 }, meta: JSON.parse(\"{}\") });
function main(): void {
  const s = new Server();
  s.close();
  const c: Closing = s;
  c.close();
  s.open.catch(() => 0);
  console.log(m.with((v) => v.cfg.close() as number));
  console.log(m.with((v) => v.meta.open === undefined));
}
main();
",
    );
}

/// But an `any` made of an interface value may hold it.
#[test]
fn a_method_of_an_interface_value_in_an_any_is_run() {
    let e = err_src(
        "interface Closing { close(): number; }
class Server implements Closing {
  n = 0;
  close(): number { setTimeout(() => { this.n++; }, 1); return 1; }
}
function made(): Closing { return new Server(); }
const m = new Mutex<{ cfg: any }>({ cfg: made() });
console.log(m.with((v) => v.cfg.close() as number));
",
    );
    assert!(e.contains("starts a promise with the locked value"), "{e}");
}

/// An `any` may hold one inside an object that the program makes an `any` of.
#[test]
fn a_method_of_an_object_inside_an_any_is_run() {
    for run in ["JSON.stringify(v.data)", "v.data.item.close()"] {
        let e = err_src(&format!(
            "class Item {{
  n = 1;
  toJSON(): string {{ setTimeout(() => {{ this.n++; }}, 1); return \"x\"; }}
  close(): string {{ setTimeout(() => {{ this.n++; }}, 1); return \"c\"; }}
}}
const m = new Mutex<{{ data: any }}>({{ data: {{ item: new Item() }} }});
console.log(m.with((v) => {run} as string));
"
        ));
        assert!(
            e.contains("starts a promise with the locked value"),
            "{run}: {e}"
        );
    }
}

/// A callback that does `run` with `x`, an `any` or `unknown` that a function `f` is given and that
/// holds an object of a class with `member`, whose `BODY` changes a module variable (#7588).
fn dynamic(member: &str, body: &str, ty: &str, run: &str) -> String {
    let member = member.replace("BODY", body);
    format!(
        "let calls = 0;
class Item {{ n = 1; {member} }}
const m = shared(new Mutex<{{ n: number }}>({{ n: 1 }}));
function f(x: {ty}, k: string): void {{ m.with((v) => {{ {run} }}); }}
const item: {ty} = {given};
f(item, \"g\");
console.log(typeof item);
",
        given = if ty.ends_with("[]") {
            "[new Item()]"
        } else {
            "new Item()"
        },
    )
}

const STATE: &str = "calls += 1;";
const NUMBER: &str = "valueOf(): number { BODY return 1; }";
const PRIMITIVE: &str = "[Symbol.toPrimitive](hint: string): number { BODY return 1; }";
const DISPOSE: &str = "[Symbol.dispose](): void { BODY }";
const INSPECT: &str = "[Symbol.for(\"nodejs.util.inspect.custom\")](): string { BODY return 'i'; }";

/// What runs a method of the object that `x` holds, by a name the callback doesn't say.
const UNSAID: [(&str, &str, &str); 18] = [
    (NUMBER, "any", "v.n += Number(x);"),
    (NUMBER, "any", "v.n = x + v.n;"),
    (NUMBER, "any", "if (x < v.n) v.n = 0;"),
    (NUMBER, "any", "if (x == v.n) v.n = 0;"),
    (NUMBER, "any", "v.n = -x;"),
    (PRIMITIVE, "any", "v.n += Number(x);"),
    (GETTER, "any", "console.log(x[k]);"),
    (
        GETTER,
        "any",
        "const o: any = { ...x }; console.log(typeof o);",
    ),
    (GETTER, "any", "v.n = JSON.stringify(x).length;"),
    (SETTER, "any", "x[k] = 'q';"),
    (JSON, "unknown", "v.n = JSON.stringify({ x }).length;"),
    (TEXT, "unknown", "v.n = `${x}`.length;"),
    (TEXT, "unknown[]", "v.n = x.map((y) => String(y)).length;"),
    (INSPECT, "unknown", "console.log(x);"),
    (INSPECT, "any", "console.log(x);"),
    (DISPOSE, "unknown[]", "x.length = 0;"),
    (DISPOSE, "any[]", "x.pop();"),
    (DISPOSE, "unknown[]", "x[0] = null;"),
];

#[test]
fn what_an_any_runs_without_being_asked_uses_no_module_state() {
    for (member, ty, run) in UNSAID {
        let e = err_src(&dynamic(member, STATE, ty, run));
        assert!(
            e.contains("may use module state: it uses `calls`"),
            "{ty}, {run}: {e}"
        );
        ok_src(&dynamic(member, "this.n += 0;", ty, run));
    }
}

/// The same with an object that got into the `any` in another way than a class's own conversion, or
/// that the callback has by another type: the type of `x`, what is declared, what `x` is given and
/// what the callback does. (A declared function reads `calls` too: a variable that only the script's
/// statements use would move into `main`, which takes no lock.)
const ELSEWHERE: [(&str, &str, &str, &str); 21] = [
    ("any", "class I { valueOf(): number { BODY return 1; } } function to<T>(x: T): any { return x; }", "to(new I())", "v.n = Number(x);"),
    ("any", "", "{ valueOf() { BODY return 1; } }", "v.n = Number(x);"),
    ("any", "", "{ valueOf: () => { BODY return 1; } }", "v.n = Number(x);"),
    ("any", "class I { valueOf = () => { BODY return 1; }; }", "new I()", "v.n = Number(x);"),
    ("any", "", "{ toJSON: () => { BODY return 1; } }", "v.n = JSON.stringify(x).length;"),
    ("any", "", "{ toString: () => { BODY return 's'; } }", "v.n = `${x}`.length;"),
    ("any", "class I { valueOf(): number { BODY return 1; } } class H { get it(): I { return new I(); } }", "new H()", "v.n = Number(x.it);"),
    ("any", "class I { valueOf(): number { BODY return 1; } } class H { mk(): I { return new I(); } }", "new H()", "v.n = Number(x.mk());"),
    ("any", "class I { valueOf(): number { BODY return 1; } } function mk(): I { return new I(); }", "mk", "v.n = Number(x());"),
    ("Has", "interface Has { n: number } class I { n = 1; toString(): string { BODY return 's'; } }", "(new I() as any)", "v.n = `${x}`.length;"),
    ("Has", "interface Has { n: number } class I { n = 1; toJSON(): string { BODY return 's'; } }", "(new I() as any)", "v.n = JSON.stringify(x).length;"),
    ("Has", "interface Has { n: number } class I { n = 1; [Symbol.for(\"nodejs.util.inspect.custom\")](): string { BODY return 'i'; } }", "(new I() as any)", "console.log(x);"),
    ("Error", "class I { [Symbol.for(\"nodejs.util.inspect.custom\")](): string { BODY return 'i'; } }", "new Error(\"e\", { cause: new I() })", "console.log(x);"),
    ("Error", "class I { [Symbol.for(\"nodejs.util.inspect.custom\")](): string { BODY return 'i'; } } class E extends Error {}", "new E(\"e\", { cause: new I() })", "console.error(\"failed:\", x);"),
    ("any", "", "() => { BODY }", "x();"),
    ("any", "", "{ go: () => { BODY } }", "x.go();"),
    ("Function", "", "() => { BODY }", "x();"),
    ("any", "class I { it = { valueOf: (): number => { BODY return 1; } }; }", "new I()", "v.n = Number(x.it);"),
    ("any[]", "class I { toString(): string { BODY return 's'; } }", "[new I()]", "v.n = x.join().length;"),
    ("any", "class I { get g(): number { BODY return 1; } }", "new I()", "v.n = Object.values(x).length;"),
    ("unknown", "class I { [Symbol.dispose](): void { BODY } }", "new I()", "const l: unknown[] = [x]; l.pop();"),
];

#[test]
fn what_an_any_holds_from_elsewhere_uses_no_module_state() {
    for (ty, declared, given, run) in ELSEWHERE {
        let program = |body: &str| {
            let (declared, given) = (declared.replace("BODY", body), given.replace("BODY", body));
            format!(
                "let calls = 0;
{declared}
const m = shared(new Mutex<{{ n: number }}>({{ n: 1 }}));
function f(x: {ty}): void {{ m.with((v) => {{ {run} }}); }}
f({given});
function seen(): number {{ return calls; }}
console.log(seen());
"
            )
        };
        let e = err_src(&program(STATE));
        assert!(
            e.contains("may use module state"),
            "{ty}, {given}, {run}: {e}"
        );
    }
}

/// An object literal's getter counts as a class's. In code without a dynamic value, or in a
/// callback that is given one's text, nothing does.
#[test]
fn only_code_with_a_dynamic_value_counts() {
    let program = |f: &str, given: &str| {
        format!(
            "let calls = 0;
class Item {{ n = 1; valueOf(): number {{ calls += 1; return 1; }} }}
const m = shared(new Mutex<{{ n: number }}>({{ n: 1 }}));
{f}
f({given});
console.log(new Item().valueOf(), calls);
"
        )
    };
    let listed = "function f(x: any): void { m.with((v) => { v.n = JSON.stringify(x).length; }); }";
    let e = err_src(&program(
        listed,
        "{ a: 1, get b(): number { calls += 1; return 2; } }",
    ));
    assert!(e.contains("may use module state"), "{e}");
    ok_src(&program(
        "function f(x: string): void { m.with((v) => { v.n = Number(x) + x.length; }); }",
        "\"1\"",
    ));
    ok_src(&program(
        "function f(x: any): void { const n = Number(x); m.with((v) => { v.n = n; }); }",
        "new Item()",
    ));
    ok_src(&program("function f(e: Error): void { m.with((v) => { console.log(e); v.n = e.message.length; }); }", "new Error(\"e\")"));
}

/// `{ ...e, phase: "end" }` of a typed object makes an object of its own, in a program with a `Proxy` or
/// a class seen as another object type too, where the spread first asks whether `e` is one: no type an
/// `any` is seen as. One the program does see an `any` as may be an object of any class.
#[test]
fn a_spread_of_a_typed_object_sees_no_any_as_its_type() {
    let of = |field: &str, given: &str, declared: &str, run: &str| {
        format!(
            "let calls = 0;
class Handle {{ [Symbol.dispose](): void {{ calls += 1; }} }}
type Event = {{ kind: \"text\"; text: string }} | {{ kind: \"point\"; phase: string; x: number{field} }};
class Waiting {{
  events: Event[] = [];
  put(e: Event): boolean {{
    if (e.kind === \"point\" && e.phase === \"end\") return false;
    this.events.push(e);
    return true;
  }}
}}
function last(e: Event): Event {{ return e.kind === \"point\" ? {{ ...e, phase: \"end\" }} : e; }}
{declared}
function main(): void {{
  const q = shared(new Mutex<Waiting>(new Waiting()));
  const e: Event = {{ kind: \"point\", phase: \"begin\", x: 1{given} }};
  console.log(q.with((s) => s.put(e)), last(e).kind, typeof new Handle());
  {run}
}}
"
        )
    };
    let program = |declared: &str, run: &str| of("", "", declared, run);
    let look = "type Seen = { n: number };
class Has { n = 1; m = 2; }
function look(x: any): number { return (x as Seen).n; }";
    for (declared, run) in [
        ("", ""),
        ("", "const p = new Proxy({ a: 1 }, {}); console.log(p.a);"),
        (look, "console.log(look(new Has()));"),
    ] {
        ok_src(&program(declared, run));
    }
    // The cast is written with the type, or gets it from its callers. What it gives may be of any class,
    // wherever it was made.
    let held = "class Held { kind = \"point\"; phase = \"begin\"; x = 1; k = new Handle(); }";
    let generic = "function read<T>(x: any): T { return x as T; }";
    let inside = "console.log(q.with((s) => s.put(read(new Held()))));";
    for (read, run) in [
        (
            "function read(x: any): Event { return x as Event; }",
            inside,
        ),
        (
            "function read(x: any): Event { return x as Event; }",
            "const h = read(new Held()); console.log(q.with((s) => s.put(h)));",
        ),
        (
            generic,
            "const h = read<Event>(new Held()); console.log(q.with((s) => s.put(h)));",
        ),
        (
            "function read<T>(x: any): T { return x as T; }
function relay<U>(x: any): U { return read<U>(x); }",
            "const h = relay<Event>(new Held()); console.log(q.with((s) => s.put(h)));",
        ),
        (
            "function read<T>(x: any): T | null { return x as T | null; }",
            "const h = read<Event>(new Held()); console.log(q.with((s) => s.put(h!)));",
        ),
        (
            "function read<T>(x: any): T[] { return x as T[]; }",
            "const h = read<Event>([new Held()]); console.log(q.with((s) => s.put(h[0])));",
        ),
        (
            "type Box = { e: Event };
function read(x: any): Box { return x as Box; }",
            "const h = read({ e: new Held() }).e; console.log(q.with((s) => s.put(h)));",
        ),
        (
            "function read(x: any): Event[] { return x as Event[]; }",
            "const h = read([new Held()]); console.log(q.with((s) => s.put(h[0])));",
        ),
        (
            "class Reader<T> { read(x: any): T { const f = (): T => x as T; return f(); } }",
            "const h = new Reader<Event>().read(new Held()); console.log(q.with((s) => s.put(h)));",
        ),
    ] {
        for proxy in ["", "const p = new Proxy({ a: 1 }, {}); console.log(p.a);"] {
            let e = err_src(&program(
                &format!("{read}\n{held}"),
                &format!("{run} {proxy}"),
            ));
            assert!(
                e.contains("may use module state: it uses `calls`"),
                "{read}, {run}: {e}"
            );
            // It says where: which cast, and of what.
            assert!(
                e.contains("an `any` is converted to `{ kind: \"point\";"),
                "{read}, {run}: {e}"
            );
        }
    }
    // The way out the error names.
    let made = "function read(x: any): Event { return { kind: \"point\", phase: x.phase as string, x: x.x as number }; }";
    ok_src(&program(
        &format!("{made}\n{held}"),
        "const h = read(new Held()); console.log(q.with((s) => s.put(h)));",
    ));
    // Called with other types only.
    let other = "type Range = { from: number };
function read<T>(x: any): T { return x as T; }";
    ok_src(&program(
        other,
        "console.log(read<Range>({ from: 1 }).from); const p = new Proxy({ a: 1 }, {}); console.log(p.a);",
    ));
    // What a field holds is the object it was.
    let proxy = "const p = new Proxy({ a: 1 }, {}); console.log(p.a);";
    for (field, given) in [
        ("; k: Handle", ", k: new Handle()"),
        ("; k: unknown", ", k: new Handle()"),
        ("; k: { of: Handle } | null", ", k: { of: new Handle() }"),
    ] {
        let e = err_src(&of(field, given, "", proxy));
        assert!(
            e.contains("may use module state: it uses `calls`"),
            "{field}: {e}"
        );
    }
}

/// The error names the first such conversion in the source, whichever function is checked first, and
/// none where the callback calls the method itself.
#[test]
fn the_error_names_the_first_conversion_in_the_source() {
    let program = |run: &str| {
        format!(
            "let calls = 0;
class Item {{ n = 1; toString(): string {{ calls += 1; return \"i\"; }} }}
type Seen = {{ n: number }};
function later<T>(x: any): T {{ return x as T; }}
function first(x: any): Seen {{ return x as Seen; }}
function second(x: any): Seen {{ return x as Seen; }}
function main(): void {{
  const m = shared(new Mutex<{{ n: number }}>({{ n: 1 }}));
  const item = new Item();
  const s = second(item);
  console.log(later<Seen>(item).n, first(item).n);
  m.with((v) => {{ {run} }});
}}
"
        )
    };
    let label = "an `any` is converted to `Seen` here";
    let e = err_src(&program("v.n = `${s}`.length;"));
    assert!(
        e.contains("may use module state: it uses `calls`") && e.contains(label),
        "{e}"
    );
    let at = |e: &str| {
        let line = e.lines().find(|l| l.contains(label)).unwrap_or_default();
        line.split(':').nth(1).map(str::to_string)
    };
    assert_eq!(at(&e).as_deref(), Some("4"), "{e}");
    let e = err_src(&program("v.n = item.toString().length + s.n;"));
    assert!(
        e.contains("may use module state: it uses `calls`") && !e.contains(label),
        "{e}"
    );
}
