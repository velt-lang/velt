//! A typed proxy's field read routes its `get` trap's error only in a program where velt_sema
//! counted such a read (`Program::proxy_field_errors`, #4396), or where an accessor may throw: a
//! program whose proxies all have an empty handler reads through the glue, as before, even in a
//! function that throws the same error type for another reason (here a call through `any`).

use super::*;
use crate::vir::{Callee, Terminator};

/// A proxy made with handler `HANDLER`, read in a function that also calls what throws.
const SRC: &str = "const o: any = { f: (): number => { throw new RangeError(\"f\"); } };
interface P { n: number }
const p: P = new Proxy({ n: 1 }, HANDLER);
function show(): void {
  console.log(p.n);
  console.log(o.f());
}
show();
";

/// Does `name` read a typed proxy's field through the glue (`_Gproxyget_…`), which can return
/// no error? A routed read calls the `Proxy` class's `get` method instead.
fn calls_get_glue(v: &vir::Program, name: &str) -> bool {
    user_fn(v, name).blocks.iter().any(|b| match &b.term {
        Terminator::Call {
            callee: Callee::Func(f),
            ..
        } => v.funcs[f.0 as usize].symbol.starts_with("_Gproxyget_"),
        _ => false,
    })
}

#[test]
fn an_empty_handler_keeps_the_glue_and_a_trap_routes() {
    let v = lower_src(&SRC.replace("HANDLER", "{}"));
    assert!(calls_get_glue(&v, "show"), "`show` routes the read:\n{v}");
    let trap = "{ get(t: any, k: any, r: any): any { return Reflect.get(t, k, r); } }";
    let v = lower_src(&SRC.replace("HANDLER", trap));
    assert!(
        !calls_get_glue(&v, "show"),
        "`show` reads through the glue:\n{v}"
    );
}

/// A typed class read, in a program whose only throwing trap is `apply` (or `has`), and that
/// catches the trap's error through `any`.
const APPLY: &str = "class Item { name: string = \"i\"; }
const f = (a: number): number => a;
const traced: any = new Proxy(f, HANDLER);
function show(it: Item): string { return it.name; }
try { traced(1); } catch (e) { console.log(\"caught\", (e as Error).message); }
console.log(show(new Item()));
";

#[test]
fn a_handler_without_get_or_set_traps_keeps_field_reads_as_without_traps() {
    // q191: a program pays for typed field reads only when a `get` or `set` trap may throw.
    let show = |handler: &str| {
        let v = lower_src(&APPLY.replace("HANDLER", handler));
        without_ids(&format!("{:?}", user_fn(&v, "show")))
    };
    let plain = show("{}");
    for handler in [
        "{ apply(t: any, th: any, args: any[]): any { throw new Error(\"boom\"); } }",
        "{ has(t: any, k: any): boolean { throw new Error(\"boom\"); } }",
    ] {
        assert_eq!(show(handler), plain, "{handler}");
    }
    let get = "{ get(t: any, k: any, r: any): any { throw new Error(\"boom\"); } }";
    assert_ne!(show(get), plain, "a throwing `get` trap counts the read");
}

/// `s` with the numbers of the program-wide ids (`AggId(25)`, `FuncId(3)`) left out: the other
/// functions of each program number them differently.
fn without_ids(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_id = false;
    for c in s.chars() {
        if in_id && c.is_ascii_digit() {
            continue;
        }
        in_id = out.ends_with("Id(") && c.is_ascii_digit();
        if !in_id {
            out.push(c);
        }
    }
    out
}
