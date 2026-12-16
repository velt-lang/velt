//! A `shared<T>`'s reference count changes inline (glue/rc.rs, #2196): an atomic add, Relaxed,
//! whose old count past `isize::MAX` goes to the overflow panic; an atomic subtract, Release,
//! whose last reference alone runs the Acquire fence before the value drops and the box is freed.

use super::{lower_src, run_src};
use crate::vir::{self, Callee, Program, Terminator};

/// A shared array copied into a second owner, both printed, both dropped.
const SRC: &str = "function show(s: shared<string[]>) {\n  console.log(s);\n}\n\n\
                   function main() {\n  const a = shared([String(1) + \"x\"]);\n  \
                   const b = a;\n  show(b);\n  show(a);\n}\n";

/// The symbol of the callee of the call ending `b`, if it ends in a call.
fn callee(p: &Program, b: &vir::BasicBlock) -> Option<String> {
    let Terminator::Call { callee, .. } = &b.term else {
        return None;
    };
    Some(match callee {
        Callee::Extern(id) => p.externs[id.0 as usize].symbol.clone(),
        Callee::Func(id) => p.funcs[id.0 as usize].symbol.clone(),
        Callee::Ptr { .. } => return None,
    })
}

/// Is `f` one of the test program's own functions or glue (not the standard library's, whose
/// counters use the same atomic operations: `enterForeignCall` adds to one, Relaxed)?
fn programs_own(f: &vir::Function) -> bool {
    !f.symbol.starts_with("_V3std")
}

/// For every block of the program's own functions (`programs_own`) ending in a call of `sym`:
/// the blocks its result branches to, as `(then, else)`, through the block the call goes on to.
fn branches_after(p: &Program, sym: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for f in p.funcs.iter().filter(|f| programs_own(f)) {
        for b in &f.blocks {
            if callee(p, b).as_deref() != Some(sym) {
                continue;
            }
            let Terminator::Call { next, .. } = &b.term else {
                unreachable!()
            };
            let Terminator::Branch { then, els, .. } = &f.blocks[next.0 as usize].term else {
                panic!(
                    "`{sym}` in `{}` is not followed by a branch:\n{p}",
                    f.symbol
                );
            };
            let ends = |id: vir::BlockId| {
                callee(p, &f.blocks[id.0 as usize]).unwrap_or_else(|| "-".into())
            };
            out.push((ends(*then), ends(*els)));
        }
    }
    out
}

#[test]
fn shared_counts_change_inline_with_arc_orders() {
    let v = lower_src(SRC);
    let names: Vec<&str> = v.externs.iter().map(|e| e.symbol.as_str()).collect();
    assert!(
        !names.iter().any(|s| s.starts_with("velt_rt_rc_")),
        "a runtime count function is still called: {names:?}"
    );
    // A new owner: Relaxed add, then the overflow check (the panic on its true side).
    let inc = branches_after(&v, "velt_atomic_add_64_rlx");
    assert!(!inc.is_empty(), "no Relaxed add of a count:\n{v}");
    for (then, els) in &inc {
        assert_eq!(then, "_Grc_overflow", "the add's past-the-limit side:\n{v}");
        assert_ne!(els, "_Grc_overflow");
    }
    // A dropped owner: Release subtract; the last one alone fences (Acquire) before the drop.
    let dec = branches_after(&v, "velt_atomic_sub_64_rel");
    assert!(!dec.is_empty(), "no Release subtract of a count:\n{v}");
    for (then, els) in &dec {
        assert_eq!(
            then, "velt_atomic_fence_acq",
            "the last reference's side:\n{v}"
        );
        assert_ne!(els, "velt_atomic_fence_acq");
    }
    let out = run_src(SRC);
    assert_eq!(out.stdout, "[ '1x' ]\n[ '1x' ]\n");
}

/// The overflow panic says what Rust's `Arc` (and the Rust runtime before #2196) said, and its limit is
/// `isize::MAX`: the compare against the old count.
#[test]
fn a_count_past_isize_max_panics() {
    let v = lower_src(SRC);
    let text = v.to_string();
    assert!(
        text.contains(&i64::MAX.to_string()),
        "the add is compared with isize::MAX:\n{v}"
    );
    let f = v
        .funcs
        .iter()
        .find(|f| f.symbol == "_Grc_overflow")
        .expect("the overflow panic");
    assert_eq!(f.inline, vir::Inline::Never);
    assert!(text.contains("reference count overflow"));
}
