//! A typed proxy's field read routes its `get` trap's error only in a program where velt_sema
//! counted such a read (`Program::proxy_field_errors`, #4396): a program whose proxies all have
//! an empty handler reads through the glue, as before, even in a function whose error type
//! takes the error of the `Proxy` method (here both are `any`: the program converts a throwing
//! accessor to `any` through `Object.defineProperty`, and `show` reads a member of the proxy
//! through `any`, which throws what the `Proxy` method throws).

use super::*;
use crate::vir::{Callee, Terminator};

/// A view of a literal with a getter (sigx's `computed()`), a setter added by
/// `Object.defineProperty`, and a proxy made with handler `HANDLER`.
const SRC: &str = "interface Rw<T> { value: T; }
let stored = 1;
function make<T>(get: () => T, set?: (v: T) => void): Rw<T> {
  const obj = { get value(): T { return get(); } };
  if (set) {
    Object.defineProperty(obj, \"value\", {
      get(): T { return get(); },
      set(v: T) { set(v); },
    });
  }
  return obj as Rw<T>;
}
const c = make(() => stored * 2, (v) => { stored = v; });
const p = new Proxy({ n: 1 }, HANDLER);
function show(): void {
  console.log(p.n);
  console.log(c.value);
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
