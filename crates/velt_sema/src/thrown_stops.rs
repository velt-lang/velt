//! `panic("TypeError: ...")` and `panic("RangeError: ...")`, of std and of the checks velt_sema
//! writes: the error Node throws there. With one error type for all it is thrown (velt_vir
//! lower/stops.rs), and a function with one is a function that throws.

use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, Lit, Program};

/// The code of std whose checks stay stops: hot loops call it, where a call that may throw costs a
/// test and a place for the result, and no program relies on the error (an index of a vector, the
/// bytes of a string, the growth of an array).
const STAY: &[&str] = &[
    velt_common::std_dir!(simd),
    velt_common::std_dir!(arch),
    velt_common::std_dir!(half),
    velt_common::std_dir!(gpu),
    velt_common::std_module!(lang_hooks_array),
    velt_common::std_module!(lang_array_range),
    velt_common::std_module!(encoding_string_bytes),
];

/// What Velt can't do yet is no error of the program's.
const NOT_YET: &str = "not supported yet";

/// Is `name` a function whose checks stay stops?
pub fn stays_stop(name: &str) -> bool {
    STAY.iter().any(|m| {
        let rest = name.strip_prefix(*m);
        rest.is_some_and(|r| m.ends_with('/') || r.starts_with("::"))
    })
}

/// The start of the text of the `Panic` with the message `msg`, where it is a JavaScript error's
/// (module docs): its class, `": "` and what of the message is known.
pub fn thrown_stop(msg: &Expr) -> Option<&str> {
    let text = known_start(msg)?;
    let error = text.starts_with("TypeError: ") || text.starts_with("RangeError: ");
    (error && !says(msg, NOT_YET)).then_some(text)
}

/// Does `f` have a check that throws, or a function it calls (std puts the check of an argument, and
/// the message of a cold one, in a function of its own)?
pub fn has_thrown_stop(p: &Program, f: &FnDef) -> bool {
    let mut called = vec![];
    let own = own_stop(f, &mut |d| called.push(d));
    own || called.iter().any(|d| match p.def(*d) {
        Def::Fn(g) => own_stop(g, &mut |_| {}),
        _ => false,
    })
}

fn own_stop(f: &FnDef, called: &mut dyn FnMut(DefId)) -> bool {
    let mut found = false;
    crate::visit_ref::exprs(&f.body.block, &mut |e| match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(I::Panic),
            args,
        } => found |= args.first().and_then(thrown_stop).is_some(),
        E::Call {
            callee: Callee::Def(d, _),
            ..
        } => called(*d),
        _ => {}
    });
    found && !stays_stop(&f.name)
}

/// The literal text `e` starts with.
fn known_start(e: &Expr) -> Option<&str> {
    match &e.kind {
        E::Lit(Lit::Str(s)) => Some(s),
        E::Call {
            callee: Callee::Intrinsic(I::StrConcat),
            args,
        } => known_start(args.first()?),
        _ => None,
    }
}

/// Is `part` in a literal of the text `e`?
fn says(e: &Expr, part: &str) -> bool {
    match &e.kind {
        E::Lit(Lit::Str(s)) => s.contains(part),
        E::Call {
            callee: Callee::Intrinsic(I::StrConcat),
            args,
        } => args.iter().any(|a| says(a, part)),
        _ => false,
    }
}
