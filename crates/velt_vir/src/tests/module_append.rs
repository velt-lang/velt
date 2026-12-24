//! `+=` on a module-level string, and on a string element of an array, appends in place
//! (`lower/append.rs`, #3947): the function's appends call std's `strAppend` instead of building
//! a new string with `strConcat` (std/lang/hooks/str_core.velt), which made a loop of appends quadratic. What
//! the appends give is tests/golden/lang/module_string_append.velt's and
//! array_string_append.velt's (the interpreter has no module state).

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

function elements(xs: string[], n: number): void {
  for (let i = 0; i < n; i++) {
    xs[0] += "e";
    xs[i % 2] += "f";
  }
}

function main(): void {
  appends(3);
  elements(["", ""], 2);
  console.log(s);
  s += s;
  console.log(s);
  s = "x";
  s += grow();
  console.log(s);
}
"#;

/// std's string hooks `f` calls, as `"append"` (`strAppend`, or `strPushText`/`strPushByte` for a literal) or
/// `"concat"`: the prebuilt entry
/// (`velt_hook_str_append`) or std's function (`strAppend`, mangled).
fn calls<'a>(v: &'a vir::Program, f: &'a vir::Function) -> Vec<&'static str> {
    f.blocks
        .iter()
        .filter_map(|b| match &b.term {
            Terminator::Call {
                callee: Callee::Extern(e),
                ..
            } => Some(v.externs[e.0 as usize].symbol.as_str()),
            Terminator::Call {
                callee: Callee::Func(g),
                ..
            } => Some(v.funcs[g.0 as usize].symbol.as_str()),
            _ => None,
        })
        .filter_map(|s| match s {
            "velt_hook_str_append" => Some("append"),
            "velt_hook_str_concat" => Some("concat"),
            _ if s.contains("strAppend") => Some("append"),
            // A literal appended inline (#5378) calls `strPushText` when it can't be.
            _ if s.contains("strPushText") || s.contains("strPushByte") => Some("append"),
            _ if s.contains("strConcat") => Some("concat"),
            _ => None,
        })
        .collect()
}

/// `f` appends in place and copies no string.
#[track_caller]
fn appends_in_place(v: &vir::Program, f: &str) {
    let called = calls(v, user_fn(v, f));
    assert!(
        called.contains(&"append"),
        "{f}: no in-place append: {called:?}\n{v}"
    );
    assert!(
        !called.contains(&"concat"),
        "{f}: an append copies the string: {called:?}\n{v}"
    );
}

#[test]
fn appends_to_a_module_string_are_in_place() {
    appends_in_place(&lower_src(SRC), "appends");
}

#[test]
fn appends_to_an_array_element_are_in_place() {
    appends_in_place(&lower_src(SRC), "elements");
}
