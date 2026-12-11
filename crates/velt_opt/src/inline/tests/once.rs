//! The called-once rule reads the call counts at the round's start, so what a caller inlines does
//! not depend on which of the callee's callers the round visited first (#2943).

use super::*;

/// `mid` is called twice in `looping`'s loop and once in `plain`, outside any loop. `looping`
/// inlines both its calls (in a loop, up to `LOOP_COST`); `plain`'s call is too big for a call
/// outside a loop and keeps it, whether `looping` came first or not. With the count updated as
/// bodies were copied, `plain` visited after `looping` found `mid` called once and inlined it.
#[test]
fn a_callee_with_more_callers_stays_a_call_whichever_caller_comes_first() {
    for looping_first in [true, false] {
        let mut pb = ProgramBuilder::new();
        let mid = pb.add(adder("mid", 500, Linkage::Internal));
        let looping = looping_caller_named("looping", &[mid]);
        let plain = caller_named("plain", &[mid], 1, Linkage::Export);
        let (first, second) = match looping_first {
            true => (looping, plain),
            false => (plain, looping),
        };
        let first = pb.add(first);
        let second = pb.add(second);
        let mut p = pb.finish();
        inline(&mut p);
        let (looping, plain) = match looping_first {
            true => (first, second),
            false => (second, first),
        };
        let at = |f: FuncId| calls_to(&p.funcs[f.0 as usize], mid);
        assert_eq!(at(looping), 0, "in a loop (looping first: {looping_first})");
        assert_eq!(
            at(plain),
            1,
            "too big outside a loop (looping first: {looping_first})"
        );
    }
}
