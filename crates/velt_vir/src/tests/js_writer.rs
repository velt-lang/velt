//! A JS host's writer can't panic (#2196 M3a): std/lang/hooks/exit_js.velt's `exitProcess`
//! flushes what stdout holds before the glue's `exit`, on every exit, as the C library's `exit`
//! runs the writer's flush on the other targets. A panic inside the writer's own code passes
//! `panicExit` `flush: false` (`lower/stdout.rs` `in_writer`), since the writer's state may be
//! half updated there; that exit would flush anyway. So no code the writer lowers to on a JS host
//! may have a panic site: every `panicExit` call of a program that uses each of the writer's
//! entries flushes.

use super::c_wasi::{check_for, lower_checked_for};
use crate::vir::{self, Callee, Const, Operand, Terminator};

/// Every entry of the writer: text, numbers, booleans, the bytes between `console.log`'s
/// arguments, stderr, a write without a newline, a line longer than the buffer, the exit.
const WRITES: &str = "function main() {\n  console.log(\"a\", 1.5, true, 7);\n  \
    process.stdout.write(\"no newline\");\n  console.error(\"e\", false);\n  \
    console.log(\"x\".repeat(100000));\n  process.exit(3);\n}\n";

/// The second argument of each call of `panicExit` in `v`, with the caller's symbol.
fn panic_flushes(v: &vir::Program) -> Vec<(&str, &Operand)> {
    let is_panic_exit = |c: &Callee| match c {
        Callee::Func(f) => v.funcs[f.0 as usize].symbol.ends_with("N9panicExit"),
        _ => false,
    };
    let mut calls = vec![];
    for f in &v.funcs {
        for b in &f.blocks {
            if let Terminator::Call { callee, args, .. } = &b.term {
                if is_panic_exit(callee) {
                    calls.push((f.symbol.as_str(), &args[1]));
                }
            }
        }
    }
    calls
}

#[test]
fn a_js_host_s_writer_has_no_panic_site() {
    let target = "wasm32-unknown-unknown";
    let (p, sm) = check_for(WRITES, target);
    let v = lower_checked_for(&p, &sm, target).unwrap_or_else(|e| panic!("{e}"));
    // The writer is there: its buffer's flush and the JS host's OS write.
    for writer in ["P19stdout__buffer__oneN5flush", "P7out__jsN7osWrite"] {
        assert!(
            v.funcs.iter().any(|f| f.symbol.contains(writer)),
            "no `{writer}` in:\n{v}"
        );
    }
    let calls = panic_flushes(&v);
    assert!(!calls.is_empty(), "no panic site at all:\n{v}");
    let unflushed: Vec<&str> = (calls.iter())
        .filter(|(_, flush)| !matches!(flush, Operand::Const(Const::Bool(true), _)))
        .map(|(caller, _)| *caller)
        .collect();
    assert!(
        unflushed.is_empty(),
        "panics inside the writer on a JS host: {unflushed:?}"
    );
}
