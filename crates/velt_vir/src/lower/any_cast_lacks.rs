//! A cast in generic code checked at run time (velt_sema `generic_dynamic.rs`
//! `generic_assertion`, #1304) whose value, at an instantiation, is of an object type that lacks
//! a member of the target: `main as TMain & TSub` with `TMain` a `Factory` and `TSub` a
//! `{ Item: Factory }` (#4947). The run-time check could only stop the program with a
//! `TypeError` that no `catch` sees, where TypeScript doesn't check the cast and Node goes on, so
//! it is an error where the cast is written instead:
//! - a required member the value's type lacks: the conversion fails on it;
//! - an optional one, of a function with properties, or in a program whose `any` tables have no
//!   member slots (it reads no member of an `any`, `Program::dyn_members`): the conversion
//!   can't build the target from the value's members (any_object_fill.rs; a function's own
//!   part doesn't convert there). For a plain object in a program with the slots it does, and
//!   the member is absent, as in Node.
//!
//! Only where the value's type is closed: a plain object type or a function with properties
//! (a class's object may be of a subclass, an interface's of any implementing type), in a
//! program without proxies (where a value may be a view of an object with more members). Every
//! other cast is checked at run time as before.

use velt_common::{Diagnostic, Span};
use velt_sema::hir::{self, TyId};

use super::FnLower;

impl FnLower<'_, '_> {
    /// `AnyTo(a)` to `ty` (written `written` in the function's own types): report the
    /// instantiation where `a` boxes a value of an object type lacking a member of `ty` the
    /// conversion can't do without (module docs). Nothing else.
    pub(super) fn note_cast_lacks(&mut self, a: &hir::Expr, written: TyId, ty: TyId, span: Span) {
        let hir::ExprKind::ToDyn { expr, .. } = &a.kind else {
            return;
        };
        if !(self.cx.mentions_params(written) || self.cx.mentions_params(expr.ty))
            || self.cx.boxing.proxies_anywhere
        {
            return;
        }
        let from = self.sub(expr.ty);
        let (Some((fd, _)), Some((td, _))) = (self.plain_adt(from), self.plain_adt(ty)) else {
            return;
        };
        if fd == td {
            return;
        }
        let (f, t) = (self.cx.adt_def(fd), self.cx.adt_def(td));
        let closed = |a: &hir::AdtDef| matches!(a.kind, hir::AdtKind::Anon | hir::AdtKind::Struct);
        if !closed(f) || !closed(t) {
            return;
        }
        // A member of the target (not one of the hidden `#call` / `#new` ones, which a
        // function's own conversion checks) that the value's type doesn't have: a required one,
        // or any one where the conversion can't fill the target (module docs).
        let fills = self.cx.hir.dyn_members.is_some() && !self.cx.is_function_object(from);
        let Some(missing) = (t.fields.iter())
            .filter(|m| !m.name.starts_with('#') && (!fills || !(m.optional || m.cell)))
            .find(|m| !f.fields.iter().any(|g| g.name == m.name))
            .map(|m| m.name.clone())
        else {
            return;
        };
        let fname = self.any_target_name(from);
        let d = Diagnostic::error(
            format!("cannot cast a value of type `{fname}` to a type with a member `{missing}`, which `{fname}` doesn't have"),
            span,
        )
        .with_note("in this generic function the cast is checked when the program runs; at this instantiation the value's type lacks the member, so the check could only fail (TypeScript doesn't check a cast, and leaves the member `undefined`)");
        let seen = (self.cx.instance_errors.iter()).any(|o| {
            o.message == d.message
                && o.labels.first().map(|l| l.span) == d.labels.first().map(|l| l.span)
        });
        if !seen {
            self.cx.instance_errors.push(d);
        }
    }
}
