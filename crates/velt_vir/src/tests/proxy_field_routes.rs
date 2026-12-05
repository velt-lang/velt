//! A typed proxy's field read routes its `get` trap's error only in a program where velt_sema
//! counted such a read (`Program::proxy_field_errors`, #4396): a program whose proxies all have
//! an empty handler reads through the glue, as before, even where a `catch` would take the
//! error of the `Proxy` method (here it throws `any`, the program converting a throwing accessor
//! to `any` through `Object.defineProperty`).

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
  try {
    console.log(c.value);
  } catch (e) {
    console.log(\"caught\");
  }
}
show();
console.log(p.n);
";

/// Does `name` call the `Proxy` class's `get` method directly (a routed read)?
fn calls_proxy_get(v: &vir::Program, name: &str) -> bool {
    user_fn(v, name).blocks.iter().any(|b| match &b.term {
        Terminator::Call {
            callee: Callee::Func(f),
            ..
        } => v.funcs[f.0 as usize].symbol.contains("proxyGet"),
        _ => false,
    })
}

#[test]
fn an_empty_handler_keeps_the_glue_and_a_trap_routes() {
    let v = lower_src(&SRC.replace("HANDLER", "{}"));
    assert!(!calls_proxy_get(&v, "show"), "`show` routes the read:\n{v}");
    let trap = "{ get(t: any, k: any, r: any): any { return Reflect.get(t, k, r); } }";
    let v = lower_src(&SRC.replace("HANDLER", trap));
    assert!(
        calls_proxy_get(&v, "show"),
        "`show` reads through the glue:\n{v}"
    );
}
