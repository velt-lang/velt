//! Member assertions (`u as M`, `narrowing_casts.rs`) on a union whose members overlap: a class
//! and its base class or an interface it implements, `string` and `"a"`. Asserted as one
//! member, a value held by another member that is one of its values (a subclass, an implementing
//! class, a literal of it) converts, one held by a base class is tested for the subclass, and
//! an array whose elements may be the target's (`readonly (number | string)[]` as
//! `Iterable<number>`) is viewed as an array of them, as Node keeps the value (#5045).

use velt_common::Span;

use crate::body::{FnCx, LocalKind};
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, PatKind as P, TyId, TyKind, UseMode};

use super::downcast::Instance;

impl FnCx<'_, '_> {
    /// The arm of a member assertion (`u as target`, `narrowing_casts.rs`) for member `m`
    /// (variant `i` of union `u`) that overlaps `target` (module docs): its value converted
    /// (`Z | B` as `Z` of a `B`, `"a" | string` as `string` of the `"a"`), or tested for
    /// `target` when `target` is a subclass of `m`, else `type assertion failed`, or viewed as
    /// an array of `target`'s elements ([`array_overlap`](Self::array_overlap)). `None` when
    /// `m` doesn't overlap `target`.
    #[allow(clippy::too_many_arguments)] // the parts of the assertion, as `member_as_dynamic`
    pub(super) fn overlap_member_arm(
        &mut self,
        def: DefId,
        i: usize,
        m: TyId,
        u: TyId,
        target: TyId,
        consume: bool,
        span: Span,
    ) -> Option<hir::Arm> {
        let converts = {
            let mut probe = self.error_expr(span);
            probe.ty = m;
            self.try_coerce(probe, target).is_ok()
        };
        let class = self.cx.class_of(target).map(|c| c.0);
        let tested = !converts
            && class.is_some_and(|c| {
                let base = match self.cx.class_of(m) {
                    Some((f, _)) => f != c && self.cx.class_extends(c, f),
                    None => false,
                };
                base && self.instance_kind(m, c) == Ok(Instance::Maybe(target))
            });
        let view = match converts || tested {
            true => None,
            false => Some(self.array_overlap(m, target, span)?),
        };
        let mode = match (self.cx.is_copy(m), consume) {
            (true, _) => UseMode::Copy,
            (false, true) => UseMode::Move,
            (false, false) => UseMode::Borrow,
        };
        let b = self.new_local("<member>", m, false, span, LocalKind::Bind);
        let value = self.mk(H::Local(b, mode), m, span);
        // A class instance tested for a subclass: a share of it, which the downcast keeps.
        let value = match self.cx.class_of(m).is_some() {
            true => self.share_if_place(value),
            false => value,
        };
        let body = match (converts, class) {
            // A view checks each element as it is read, as `xs as number[]` does.
            _ if view.is_some() => {
                let arr = view.expect("ICE: array overlap without a view");
                let v = self.array_view_cast(value, arr, span).ok()?;
                self.coerce(v, target)
            }
            (false, Some(c)) => {
                let test = self.mk(H::Local(b, UseMode::Borrow), m, span);
                let cond = self.class_test(test, c, span)?;
                let then = self.mk(H::Downcast(Box::new(value)), target, span);
                let name = self.cx.display(target);
                let msg =
                    format!("TypeError: type assertion failed: the value is not of type `{name}`");
                let msg = self.str_lit(&msg, span);
                let never = self.cx.ty.never;
                let els = self.intrinsic(Intrinsic::Panic, vec![msg], never, span);
                let kind = H::If {
                    cond: Box::new(cond),
                    then: Box::new(then),
                    els: Box::new(els),
                };
                self.mk(kind, target, span)
            }
            _ => self.coerce(value, target),
        };
        let bind = hir::Pat {
            kind: P::Binding(b, mode),
            ty: m,
            span,
        };
        let pat = hir::Pat {
            kind: P::Variant {
                def,
                variant: i as u32,
                args: vec![bind],
            },
            ty: u,
            span,
        };
        Some(hir::Arm {
            pat,
            guard: None,
            body,
        })
    }

    /// The array type `m`, an array member, is viewed as when asserted as `target`: an array
    /// of `target`'s elements (`target` itself, or `T[]` of an `Iterable<T>`) whose element
    /// type is comparable with `m`'s.
    fn array_overlap(&mut self, m: TyId, target: TyId, span: Span) -> Option<TyId> {
        let TyKind::Array(se) = self.cx.ty.kind(m).clone() else {
            return None;
        };
        let arr = match matches!(self.cx.ty.kind(target), TyKind::Array(_)) {
            true => target,
            false => {
                let te = self.cx.iterable_elem(target)?;
                self.cx.ty.array(te)
            }
        };
        let TyKind::Array(te) = self.cx.ty.kind(arr).clone() else {
            return None;
        };
        (arr != m && self.elems_comparable(se, te, span)).then_some(arr)
    }
}
