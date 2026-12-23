//! Cleanup pads of values a pattern matched (lower/cleanup.rs, `DropEntry::Rest`): a pad is
//! cached by what it drops, and the rest of a value by its pattern. Two patterns, one made after
//! the other was dropped, are two pads, also where the second one is allocated at the address
//! the first one had: a pad of the first drops the parts the first leaves, and which pads were
//! shared depended on the allocator (VIR that changed from run to run with the threads of the
//! check).

use crate::vir;

/// A `switch` on a string field of a value narrowed from `unknown`, matched on a share (one case
/// is a variable, which binds the field to compare it) that each case drops, whose other cases
/// each match a literal (a pattern made for the case, and dropped after it). Each calls a
/// function that may panic, in a program that catches panics (so calls have pads).
const SRC: &str = "import { catchPanic } from \"velt/task\";\n\
    function boom(n: number): number {\n  const xs: number[] = [];\n  return xs[n];\n}\n\
    class Failure {\n  code: string;\n  constructor(code: string) {\n    this.code = code;\n  }\n}\n\
    function pick(e: unknown, other: string): number {\n\
    \x20 if (!(e instanceof Failure)) {\n    return 1;\n  }\n\
    \x20 switch (e.code) {\n\
    \x20   case \"EINVAL\":\n      return boom(4);\n\
    \x20   case \"ETIMEDOUT\":\n      return boom(6);\n\
    \x20   case \"ECONNRESET\":\n      return boom(8);\n\
    \x20   case \"EPIPE\":\n      return boom(10);\n\
    \x20   case other:\n      return boom(16);\n\
    \x20   default:\n      return 5;\n  }\n}\n\
    async function main() {\n\
    \x20 try {\n    await catchPanic(async () => pick(new Failure(`E${Math.random()}`), \"EBADF\"));\n\
    \x20 } catch (e) {\n    console.log(\"caught\");\n  }\n}\n";

#[test]
fn the_rests_of_the_patterns_of_a_switch_have_a_pad_each() {
    // A target whose calls get pads (Itanium unwinding; Windows x64 gives calls none).
    let target = "x86_64-unknown-linux-gnu";
    let p = super::std_src::check_src_for(SRC, Some(target));
    let opts = crate::LowerOptions {
        target: Some(target),
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    let boom = (v.funcs.iter())
        .position(|f| f.symbol == "_V4boom")
        .unwrap_or_else(|| panic!("no function `boom` in:\n{v}"));
    let pick = super::user_fn(&v, "pick");
    let pads: Vec<vir::BlockId> = (pick.blocks.iter())
        .filter_map(|b| match &b.term {
            vir::Terminator::Call {
                callee: vir::Callee::Func(id),
                unwind,
                ..
            } if id.0 as usize == boom => *unwind,
            _ => None,
        })
        .collect();
    assert_eq!(pads.len(), 5, "each call of `boom` has a pad:\n{v}");
    for (i, a) in pads.iter().enumerate() {
        for b in &pads[i + 1..] {
            assert_ne!(
                a, b,
                "a case's pad is not the one of another case's pattern:\n{v}"
            );
        }
    }
}
