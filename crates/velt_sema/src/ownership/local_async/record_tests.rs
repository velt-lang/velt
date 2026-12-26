//! What std's functions put in `shared(...)`, which a check by units asks of them.

use super::{any_holds_fn, shares};
use crate::hir::DefId;
use crate::units::codec::defs_tests::{check_by_units, inspect_once};
use crate::units::codec::hook::Hook;

const SRC: &str = r#"
import { setReactorOps } from "velt/net/tls/fd_hook";
import { ForeignLoop } from "velt/task";
console.log(typeof setReactorOps, typeof ForeignLoop.fd);
"#;

/// A function std shares for the program counts as one the program shares: the TLS reactor puts
/// its operations in `shared(...)`. What `ForeignLoop.run<T>` shares keeps the `T` behind an
/// address, so its type holds no function, as in a check of the whole program.
#[test]
fn a_function_std_shares_for_the_program_counts() {
    let (inspect, found) = inspect_once(|cx| {
        let mut cx = cx.clone();
        let mut holds = |name: &str| -> Option<bool> {
            let mut named = (0..cx.info.len() as u32).map(DefId);
            let d = named.find(|&d| cx.try_fn(d).is_some_and(|f| f.name.ends_with(name)))?;
            let tys = shares(&cx, d)?;
            Some(any_holds_fn(&mut cx, tys))
        };
        (holds("::setReactorOps"), holds("::ForeignLoop.run"))
    });
    let hook = Hook {
        inspect: Some(inspect),
    };
    let (program, diags) = check_by_units(SRC, hook);
    assert!(program.is_some(), "{diags:?}");
    let (reactor, loop_run) = found.lock().unwrap().take().unwrap();
    assert_eq!(reactor, Some(true), "the reactor's operations");
    assert_eq!(loop_run, Some(false), "a holder of the program's `T`");
}
