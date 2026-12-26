//! What std's functions put in `shared(...)`, which a check by units asks of them.

use super::{any_holds_fn, shares};
use crate::hir::{Def, DefId, Program};
use crate::script_locals::sema_tests::programs;
use crate::units::codec::defs_tests::{check_by_units, inspect_once};
use crate::units::codec::hook::Hook;

/// A program that shares no function itself, with a closure that changes what it captured. By `tls`
/// its code reaches std's TLS, which shares the functions a stream's operations are.
fn program(tls: bool) -> String {
    let (import, uses) = match tls {
        true => (
            "import { connectTls } from \"velt/net\";\n",
            "  await connectTls(\"127.0.0.1:9\");\n",
        ),
        false => ("", ""),
    };
    format!(
        "{import}function counter(): () => number {{\n  let n = 0;\n  \
         return () => {{ n += 1; return n; }};\n}}\n\
         async function main() {{\n{uses}  console.log(counter()());\n}}\n"
    )
}

/// Is the closure of `counter` noted as one that changes what it holds?
fn noted(p: &Program) -> bool {
    let closure = p
        .defs
        .iter()
        .position(|d| matches!(d, Def::Fn(f) if f.name == "counter::{closure#0}"));
    p.changes_held
        .contains(&DefId(closure.expect("the closure") as u32))
}

/// A function std's code shares counts as one the program shares, where the program has that code: by
/// units as in a check of the whole program, which reads the bodies.
#[test]
fn a_function_std_shares_for_the_program_counts() {
    for tls in [true, false] {
        let src = program(tls);
        let (inspect, found) = inspect_once(|cx| {
            let mut cx = cx.clone();
            let mut named = (0..cx.info.len() as u32).map(DefId);
            let d = named.find(|&d| {
                cx.try_fn(d)
                    .is_some_and(|f| f.name.ends_with("fd_hook::setReactorOps"))
            })?;
            let tys = shares(&cx, d)?;
            Some(any_holds_fn(&mut cx, tys))
        });
        let hook = Hook {
            inspect: Some(inspect),
            program_facts: false,
        };
        let (by_units, diags) = check_by_units(&src, hook);
        let by_units = by_units.unwrap_or_else(|| panic!("{diags:?}"));
        if tls {
            let shared = found.lock().unwrap().take().unwrap();
            assert_eq!(shared, Some(true), "the operations of a stream");
        }
        let whole = programs::ok_src(&src);
        assert_eq!(noted(&whole), tls, "a check of the whole program");
        assert_eq!(noted(&by_units), tls, "by units");
    }
}
