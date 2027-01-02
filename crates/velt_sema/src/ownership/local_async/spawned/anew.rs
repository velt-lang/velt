//! Whether what a body changes by a name is only ever a new value of its own (`o = new C(); o.n++` of a
//! parameter `o`), for the question what a closure that goes to another task changes
//! (`super::super::record`): what the name was given before is as it was.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Expr, ExprKind as E, FnDef};

use super::flow::{place, Flow};
use super::{unshared, Whose};

/// The new values of body `f`: its graph is made once something is asked of it.
pub(in super::super) struct NewValues<'f> {
    f: &'f FnDef,
    flow: Option<Flow>,
}

impl<'f> NewValues<'f> {
    pub(in super::super) fn of(f: &'f FnDef) -> Self {
        NewValues { f, flow: None }
    }

    /// Is what the body changes at `span` by the name `e` starts with, `levels` steps in (`None`: not
    /// known how many), new on every way there?
    pub(in super::super) fn changed(
        &mut self,
        cx: &Ctx,
        (e, span): (&Expr, Span),
        levels: Option<usize>,
    ) -> bool {
        let Some((Whose::Local(l), _)) = place(cx, e) else {
            return false;
        };
        let f = self.f;
        let flow = (self.flow).get_or_insert_with(|| Flow::new(cx, &f.body.block));
        flow.changes_new(l, span, levels)
    }
}

/// How many fields and elements place `e` goes into from the name it starts with.
pub(in super::super) fn steps(e: &Expr) -> usize {
    match &unshared(e).kind {
        E::Field { base, .. } | E::Index { base, .. } => steps(base) + 1,
        E::UnwrapSome(x, _) | E::Downcast(x) => steps(x),
        _ => 0,
    }
}
