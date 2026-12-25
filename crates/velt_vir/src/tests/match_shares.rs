//! A match on a field reached through a counted object holds a share of it while an arm runs:
//! another owner may replace the field, and the arm's bindings refer into the value. A match that
//! only tests the field (`n.next != null`) has read it before its arm runs, and takes none.

use super::{lower_src, run_src, user_fn};
use crate::vir::{BinOp, Callee, Program, Rvalue, Stmt, Terminator};

/// `Node` is counted (`a` and `b` both own it). `has` and `kind` only test a field, `cut`
/// replaces the field it tested, `label` binds its payload and replaces the field under it.
const SRC: &str = "class Node {\n  next: Node | null = null;\n  tag: string | null = null;\n}\n\n\
    function has(n: Node): bool {\n  return n.next != null;\n}\n\n\
    function kind(n: Node): i64 {\n  switch (n.tag) {\n    case \"a\": return 1;\n    \
    case null: return 2;\n    default: return 3;\n  }\n}\n\n\
    function cut(n: Node): bool {\n  if (n.next != null) {\n    n.next = null;\n    \
    return true;\n  }\n  return false;\n}\n\n\
    function main() {\n  const a = new Node();\n  const b = a;\n  a.next = new Node();\n  \
    a.tag = \"a\";\n  console.log(has(a), kind(a), cut(b), has(a), cut(a));\n  \
    b.tag = null;\n  console.log(kind(a), kind(b));\n  b.tag = String(12) + \" long enough for the heap\";\n  \
    console.log(kind(a), a === b);\n}\n";

/// The count changes and drop glue calls of `f`: a share adds to a count word.
fn count_work(p: &Program, f: &str) -> (usize, usize) {
    let f = user_fn(p, f);
    let mut drops = 0;
    let mut adds = 0;
    for b in &f.blocks {
        for s in &b.stmts {
            if let Stmt::Assign(_, Rvalue::Binary(BinOp::Add, ..)) = s {
                adds += 1;
            }
        }
        if let Terminator::Call {
            callee: Callee::Func(id),
            ..
        } = &b.term
        {
            drops += usize::from(p.funcs[id.0 as usize].symbol.starts_with("_Gdrop"));
        }
    }
    (adds, drops)
}

#[test]
fn a_match_that_only_tests_a_counted_objects_field_takes_no_share() {
    let v = lower_src(SRC);
    for f in ["has", "kind"] {
        assert_eq!(count_work(&v, f), (0, 0), "{f}: count changes, drops:\n{v}");
    }
}

#[test]
fn an_arm_may_replace_the_field_its_match_tested() {
    let out = run_src(SRC);
    assert_eq!(out.stdout, "true 1 true false false\n2 2\n3 true\n");
}
