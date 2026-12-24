//! A call of a function that isn't known (one out of an array) gets a text of a counted object
//! without a share, unless code such a call may run writes the field (loose.rs).

use super::{lower_src, user_fn};
use crate::vir::{Callee, Program, Terminator};

/// `emit` and `pass` hand the text of an event to a function out of an array. `rename`, which only
/// `main` calls, writes it; `CLOSURE` stands for what a function in the array does.
const SRC: &str = "type Event = { kind: string; n: i64 };\n\n\
    const seen: Event[] = [];\n\
    const all: ((s: string) => i64)[] = [(s) => {\n  CLOSURE\n  return s.length as i64;\n}];\n\n\
    function emit(e: Event): i64 {\n  const { kind } = e;\n  let n: i64 = 0;\n  \
    for (const f of all) n += f(kind);\n  return n;\n}\n\n\
    function pass(e: Event): i64 {\n  return all[0](e.kind);\n}\n\n\
    function rename(e: Event) {\n  e.kind = e.kind + \" again\";\n}\n\n\
    function main() {\n  const e: Event = { kind: String(12) + \" long enough for the heap\", n: 1 };\n  \
    seen.push(e);\n  console.log(emit(e), pass(e));\n  rename(e);\n  \
    console.log(emit(e), pass(seen[0]));\n}\n";

/// The texts `f` shares.
fn shares(p: &Program, f: &str) -> usize {
    let f = user_fn(p, f);
    let calls = f.blocks.iter().filter(|b| match &b.term {
        Terminator::Call {
            callee: Callee::Func(id),
            ..
        } => p.funcs[id.0 as usize].symbol.contains("strClone"),
        _ => false,
    });
    calls.count()
}

#[test]
fn a_text_nothing_in_the_call_can_write_is_lent() {
    let v = lower_src(&SRC.replace("CLOSURE", ""));
    for f in ["emit", "pass"] {
        assert_eq!(shares(&v, f), 0, "{f}:\n{v}");
    }
}

#[test]
fn a_text_the_function_may_write_is_shared() {
    for writes in ["rename(seen[0]);", "seen[0].kind = \"other\";"] {
        let v = lower_src(&SRC.replace("CLOSURE", writes));
        for f in ["emit", "pass"] {
            assert_eq!(shares(&v, f), 1, "{f}, {writes}:\n{v}");
        }
    }
}
