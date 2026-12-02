//! The methods a call through an interface, a virtual method or a type parameter's method may run
//! (`super::super::local_async::targets`), for the summaries and the promise checks of `with`
//! callbacks (#4363): such a call follows the summaries of the methods it may run, as a call by
//! name follows its callee's. When they are not known completely (an `any` converted to the
//! interface, an object literal storing another value), the call has no targets and stays what
//! an unknown callee is.

use rustc_hash::FxHashMap;

use velt_common::Span;

use super::super::local_async::targets::{targets_for, Literals, Target};
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, ExprKind as E, TyId};

/// The targets of each dispatched call of the program's bodies, by the call's span.
#[derive(Default)]
pub(super) struct Dispatch(FxHashMap<Span, Vec<Target>>);

impl Dispatch {
    /// The dispatched calls of every body (before any is taken out of `cx.defs`).
    pub(super) fn scan(cx: &Ctx) -> Dispatch {
        // The receiver's type is what the targets depend on.
        let mut calls: Vec<(Span, Callee, Option<TyId>)> = vec![];
        for d in cx.defs.iter().flatten() {
            let Def::Fn(f) = d else { continue };
            crate::visit_ref::exprs(&f.body.block, &mut |e| {
                if let E::Call { callee, args } = &e.kind {
                    if dispatched(callee) {
                        calls.push((e.span, callee.clone(), args.first().map(|a| a.ty)));
                    }
                }
            });
        }
        if calls.is_empty() {
            return Dispatch::default();
        }
        let lits = Literals::scan(cx);
        let mut out = FxHashMap::default();
        for (span, callee, recv) in calls {
            if let Some(t) = targets_for(cx, &lits, &callee, recv) {
                out.insert(span, t);
            }
        }
        Dispatch(out)
    }

    /// The methods the dispatched call at `span` may run, with how many of its arguments each
    /// does not take first; empty when they are not known.
    pub(super) fn targets(&self, span: Span) -> &[Target] {
        self.0.get(&span).map_or(&[], |t| t.as_slice())
    }
}

/// A call through an interface, a virtual method or a type parameter's method.
pub(super) fn dispatched(callee: &Callee) -> bool {
    matches!(
        callee,
        Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. }
    )
}
