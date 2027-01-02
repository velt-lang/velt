//! `DevSession::reload` (`dev/left.rs`) where a version hasn't what the one before it had, has it again, or has a
//! function that is called otherwise.

use velt_vir::vir::Ty::*;

use super::hot_swap::{program, swapped, Edit, V1};
use super::jit::{call_capturing, stub_symbols};
use super::*;
use crate::{DevSession, Reload};

/// Something of std's that an edit leaves without a use is no reason to restart: its code stays for the values
/// that call it. It may come back as it was, and not otherwise, however many versions had it not.
#[test]
fn what_is_left_of_std_comes_back_as_it_was_or_restarts() {
    let mut session = DevSession::new(&stub_symbols());
    let version = |value: i64, std: Option<(usize, u32)>| program(&Edit { value, std, ..V1 });
    let loaded = session.load(&version(1, Some((1, 1)))).expect("load v1");
    for (value, std) in [
        (2, None),
        (3, None),
        (4, Some((1, 1))),
        (5, None),
        (6, None),
    ] {
        let out = session.reload(&version(value, std));
        assert!(
            matches!(out, Ok(Reload::Swapped { .. })),
            "{value}: {out:?}"
        );
        let printed = format!("{value}\n{value}\n7\n");
        assert_eq!(call_capturing(loaded.main()), (0, printed));
    }
    let restarts = |why: &str| Ok(Reload::Restart(why.into()));
    let out = session.reload(&version(7, Some((2, 1))));
    assert_eq!(out, restarts("the signature of std::text changed"));
    let out = session.reload(&version(7, Some((1, 2))));
    assert_eq!(out, restarts("Held gained a field"));
    assert_eq!(session.reload(&version(7, None)), Ok(swapped(1)));
}

/// A function that is called otherwise from a version on, and by name alone, gets an entry of its own: code that
/// still runs calls the old one, by the old entry. Not one a value may call.
#[test]
fn a_function_that_is_called_otherwise_has_an_entry_of_its_own() {
    let mut session = DevSession::new(&stub_symbols());
    let version = |value: i64, helper_takes: bool| Edit {
        value,
        helper: true,
        helper_takes,
        ..V1
    };
    let loaded = (session.load(&program(&version(1, false)))).expect("load v1");
    let entry = |s: &DevSession| s.entry("helper").expect("helper's entry");
    let old = entry(&session);
    let out = session.reload(&program(&version(1, true)));
    assert!(matches!(out, Ok(Reload::Swapped { .. })), "{out:?}");
    assert_eq!(call_capturing(loaded.main()), (0, "201\n201\n7\n".into()));
    assert_ne!(entry(&session), old);
    // SAFETY: the entry of the first version's `helper`, which takes nothing.
    let called = unsafe { std::mem::transmute::<usize, extern "C" fn() -> i64>(old)() };
    assert_eq!(called, 100);
    // Back again, and once more from a version that hasn't it.
    for (edit, prints) in [
        (version(2, false), "102\n102\n7\n"),
        (Edit { value: 3, ..V1 }, "3\n3\n7\n"),
        (version(4, true), "204\n204\n7\n"),
    ] {
        let out = session.reload(&program(&edit));
        assert!(matches!(out, Ok(Reload::Swapped { .. })), "{out:?}");
        assert_eq!(call_capturing(loaded.main()), (0, prints.into()));
    }
}

/// What the function `given` of a version is whose address `answer` takes.
#[derive(Clone, Copy, PartialEq)]
enum Given {
    Gone,
    Plain,
    /// It calls `answer` again and again.
    Loops,
    /// It has a step that goes on without a call of it, from where it waits.
    Waits,
    /// It has one that waits nowhere.
    Done,
}

/// A program that prints `value`, and has `given`.
fn giving(value: i64, given: Given) -> Program {
    let std = (given != Given::Gone).then_some((0, 1));
    let mut p = program(&Edit { value, std, ..V1 });
    let Some(f) = p.funcs.iter().position(|f| f.symbol == "_V3stdN4text") else {
        return p;
    };
    let mut fb = FuncBuilder::internal("given", &[], I64);
    let b = fb.block();
    match given {
        Given::Loops => {
            let answer = p.funcs.iter().position(|f| f.symbol == "answer");
            let answer = Callee::Func(FuncId(answer.expect("`answer`") as u32));
            let got = fb.local(I64);
            let next = fb.call(b, answer, vec![], Some(Place::local(got)));
            fb.term(next, Terminator::Goto(b));
        }
        _ => fb.term(b, Terminator::Return(int(5, I64))),
    }
    p.funcs[f] = fb.finish();
    if matches!(given, Given::Waits | Given::Done) {
        let mut fb = FuncBuilder::internal("given$poll", &[Ptr, Ptr], U32);
        let (b, goes_on) = (fb.block(), fb.block());
        let waits = (given == Given::Waits).then_some((1, goes_on));
        let given_up = (1 << 31, goes_on);
        fb.term(
            b,
            Terminator::Switch {
                value: int(0, U32),
                cases: [(0, goes_on), given_up].into_iter().chain(waits).collect(),
                default: goes_on,
            },
        );
        fb.term(goes_on, Terminator::Return(int(0, U32)));
        p.funcs.push(fb.finish());
    }
    p
}

/// A function of the program's own that is gone, whose address a value may have: known to be called once its calls
/// are noted. One that may run on without a call restarts at once, as each does where nobody restarts the
/// program later.
#[test]
fn a_function_that_is_gone_is_seen_when_it_is_called() {
    let removed = "given was removed, but live values may still call it";
    let start = |given, behind| {
        let mut session = DevSession::new(&stub_symbols());
        session.load(&giving(1, given)).expect("load v1");
        session.restarts_behind(behind);
        session
    };
    for (given, behind) in [
        (Given::Plain, false),
        (Given::Loops, true),
        (Given::Waits, true),
    ] {
        let out = start(given, behind).reload(&giving(2, Given::Gone));
        assert_eq!(out, Ok(Reload::Restart(removed.into())));
    }
    let out = start(Given::Done, true).reload(&giving(2, Given::Gone));
    assert!(matches!(out, Ok(Reload::Swapped { .. })), "{out:?}");
    let mut session = start(Given::Plain, true);
    let entry = session.entry("given").expect("its entry");
    // SAFETY: the entry of `given`, which takes nothing.
    let call = || unsafe { std::mem::transmute::<usize, extern "C" fn() -> i64>(entry)() };
    assert!(!session.has_gone());
    let out = session.reload(&giving(2, Given::Gone));
    assert!(matches!(out, Ok(Reload::Swapped { .. })), "{out:?}");
    assert!(session.has_gone());
    // A call before that is none.
    assert_eq!(call(), 5);
    session.watch_gone();
    assert_eq!(session.gone_that_runs(), None);
    assert_eq!(call(), 5);
    assert_eq!(session.gone_that_runs().as_deref(), Some("given"));
    // The next version has to see a call of its own.
    let out = session.reload(&giving(3, Given::Gone));
    assert!(matches!(out, Ok(Reload::Swapped { .. })), "{out:?}");
    assert_eq!(session.gone_that_runs(), None);
    session.watch_gone();
    assert_eq!(session.gone_that_runs(), None);
    assert_eq!(call(), 5);
    assert_eq!(session.gone_that_runs().as_deref(), Some("given"));
    // There again, it isn't gone.
    let out = session.reload(&giving(4, Given::Plain));
    assert!(matches!(out, Ok(Reload::Swapped { .. })), "{out:?}");
    assert!(!session.has_gone());
}
