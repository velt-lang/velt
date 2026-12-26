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
