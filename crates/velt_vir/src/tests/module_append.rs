//! `+=` on a module-level string appends in place (`lower/append.rs`, #3947): the function's
//! appends call `velt_rt_str_append` on the slot instead of building a new string with
//! `velt_rt_str_concat`, which made a loop of appends quadratic. What the appends give is
//! tests/golden/lang/module_string_append.velt's (the interpreter has no module state).

use super::{lower_src, user_fn};
use crate::vir::{self, Callee, Terminator};

const SRC: &str = r#"
let s = "";

class State {
  text = "";
}
let state = new State();

function grow(): string {
  s += "<g>";
  return "!";
}

function appends(n: number): void {
  for (let i = 0; i < n; i++) {
    s += "ab";
    state.text += "cd";
  }
  s = s + "c";
}

function main(): void {
  appends(3);
  console.log(s);
  s += s;
  console.log(s);
  s = "x";
  s += grow();
  console.log(s);
}
"#;

/// The runtime string functions `f` calls.
fn calls<'a>(v: &'a vir::Program, f: &'a vir::Function) -> Vec<&'a str> {
    f.blocks
        .iter()
        .filter_map(|b| match &b.term {
            Terminator::Call {
                callee: Callee::Extern(e),
                ..
            } => Some(v.externs[e.0 as usize].symbol.as_str()),
            _ => None,
        })
        .filter(|s| s.starts_with("velt_rt_str_"))
        .collect()
}

#[test]
fn appends_to_a_module_string_are_in_place() {
    let v = lower_src(SRC);
    let called = calls(&v, user_fn(&v, "appends"));
    assert!(
        called.contains(&"velt_rt_str_append"),
        "no in-place append: {called:?}\n{v}"
    );
    assert!(
        !called.contains(&"velt_rt_str_concat"),
        "an append copies the string: {called:?}\n{v}"
    );
}
