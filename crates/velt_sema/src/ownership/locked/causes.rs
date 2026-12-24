//! An `Error`'s `cause` may hold a value of any type, so an error could hold a part of the value a
//! lock protects. In a program that never names a `cause`, no error has one: there an `Error`
//! holds its name, message and stack, nothing of a lock.

use velt_syntax::ast::{Expr, ExprKind as E, Lit, ObjectProp as P};
use velt_syntax::visit::{walk_module, Visit};

use crate::ctx::Ctx;
use crate::hir::DefId;

/// The class of what few errors have, their `cause` among it (std/prelude/errors.velt).
const EXTRAS: &str = "ErrorExtras";
const CAUSE: &str = "cause";

/// Is class `d` what holds an error's `cause`, in a program that gives none?
pub(super) fn holds_no_cause(cx: &Ctx, d: DefId) -> bool {
    let extras = cx.adt(d).is_some_and(|a| a.name == EXTRAS) && cx.declared_in_std(d);
    extras && !names_cause(cx)
}

/// Does code of the program name a `cause`: a property of an object or a value, or the text?
fn names_cause(cx: &Ctx) -> bool {
    struct Named(bool);
    impl<'a> Visit<'a> for Named {
        fn expr(&mut self, e: &'a Expr) {
            self.0 |= match &e.kind {
                E::Member { prop, .. } => prop.name == CAUSE,
                E::Lit(Lit::Str(s)) => s == CAUSE,
                E::Object(props) => props.iter().any(|p| match p {
                    P::KeyValue(k, _) | P::Shorthand(k) => k.name == CAUSE,
                    _ => false,
                }),
                _ => false,
            };
        }
    }
    let mut own = cx.modules.iter().filter(|m| !m.is_std);
    own.any(|m| {
        let mut v = Named(false);
        walk_module(&m.ast, &mut v);
        v.0
    })
}
