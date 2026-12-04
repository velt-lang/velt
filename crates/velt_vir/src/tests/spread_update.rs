//! `p = { ...p, f: v }` lowered as the store of `p.f` (lower/spread_update.rs, #4337): no clone
//! of the other fields and no drop of the old struct, where `v` runs no code; as written
//! (the spread's clones) where it does.

use crate::vir::{self, Callee, Terminator};

fn lower(src: &str) -> vir::Program {
    let target = "x86_64-unknown-linux-gnu";
    let p = super::std_src::check_src_for(src, Some(target));
    let opts = crate::LowerOptions {
        target: Some(target),
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    v
}

/// The symbols `f` calls (functions and externs).
fn callees(v: &vir::Program, name: &str) -> Vec<String> {
    let f = (v.funcs.iter())
        .find(|f| f.symbol.ends_with(name))
        .unwrap_or_else(|| panic!("no function `{name}` in:\n{v}"));
    (f.blocks.iter())
        .filter_map(|b| match &b.term {
            Terminator::Call { callee, .. } => Some(match callee {
                Callee::Func(g) => v.funcs[g.0 as usize].symbol.clone(),
                Callee::Extern(e) => v.externs[e.0 as usize].symbol.clone(),
                _ => String::new(),
            }),
            _ => None,
        })
        .collect()
}

const TYPES: &str = "struct Entry {\n  key: string;\n  value: i64;\n}\n\
    struct Inner {\n  label: string;\n  n: i64;\n}\n\
    struct Outer {\n  name: string;\n  inner: Inner;\n}\n";

/// `body` (a function) and a `main` that runs `call` with an `es: Entry[]` and `os: Outer[]`.
fn program(body: &str, call: &str) -> String {
    format!(
        "{TYPES}function touch(es: Entry[]): i64 {{\n  es[0] = {{ key: \"x\", value: 1 }};\n  return 2;\n}}\n\
         {body}\nfunction main(): void {{\n  const es: Entry[] = [];\n  const os: Outer[] = [];\n  \
         {call}\n  console.log(es.length, os.length);\n}}\n"
    )
}

/// A string clone: the runtime's extern, or std's `strClone` hook when the hooks are compiled in.
fn is_str_clone(c: &str) -> bool {
    c.contains("str_clone") || c.contains("strClone")
}

fn clones_or_drops(calls: &[String]) -> bool {
    calls.iter().any(|c| is_str_clone(c) || c.contains("drop"))
}

#[test]
fn an_element_update_stores_the_field_alone() {
    let src = program(
        "function bump(es: Entry[], i: usize, v: i64): void {\n\
         \x20 es[i] = { ...es[i], value: v };\n}",
        "bump(es, 0, 1);",
    );
    let v = lower(&src);
    let calls = callees(&v, "4bump");
    assert!(!clones_or_drops(&calls), "{calls:?}\n{v}");
}

#[test]
fn a_nested_update_stores_the_inner_field_alone() {
    let src = program(
        "function bump(os: Outer[], i: usize, n: i64): void {\n\
         \x20 os[i] = { ...os[i], inner: { ...os[i].inner, n: n } };\n}",
        "bump(os, 0, 1);",
    );
    let v = lower(&src);
    let calls = callees(&v, "4bump");
    assert!(!clones_or_drops(&calls), "{calls:?}\n{v}");
}

#[test]
fn an_owned_field_replaced_drops_only_its_old_value() {
    let src = program(
        "function rename(es: Entry[], i: usize, k: string): void {\n\
         \x20 es[i] = { ...es[i], key: k };\n}",
        "rename(es, 0, \"k\");",
    );
    let v = lower(&src);
    let calls = callees(&v, "6rename");
    assert!(
        !calls.iter().any(|c| is_str_clone(c)),
        "{calls:?}\n{v}"
    );
    assert!(!calls.iter().any(|c| c.contains("Entry")), "{calls:?}\n{v}");
}

/// A value that runs code (a call that may write the element), a second replaced field, a
/// different element, a literal that reads no field of the target: as written.
#[test]
fn other_shapes_keep_the_spread() {
    for (name, body, call) in [
        (
            "4call",
            "function call(es: Entry[], i: usize): void {\n  es[i] = { ...es[i], value: touch(es) };\n}",
            "call(es, 0);",
        ),
        (
            "5other",
            "function other(es: Entry[], i: usize, j: usize, v: i64): void {\n  es[i] = { ...es[j], value: v };\n}",
            "other(es, 0, 0, 1);",
        ),
        (
            "5arith",
            "function arith(es: Entry[], i: usize, v: i64): void {\n  es[i] = { ...es[i], value: v + 1 };\n}",
            "arith(es, 0, 1);",
        ),
    ] {
        let v = lower(&program(body, call));
        let calls = callees(&v, name);
        assert!(calls.iter().any(|c| is_str_clone(c)), "{name}: {calls:?}\n{v}");
    }
}
