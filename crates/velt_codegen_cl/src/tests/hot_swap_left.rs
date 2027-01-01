//! `DevSession::reload` (`dev/left.rs`) where a version hasn't what the one before it had, has it again, or has a
//! function that is called otherwise.

use super::hot_swap::{program, swapped, Edit, V1};
use super::jit::{call_capturing, stub_symbols};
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
