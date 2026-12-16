//! Type assertions of a union place (`narrowing_casts.rs`) that give the member the union
//! holds, not a copy of it: TypeScript's assertion converts nothing, so `(p[0] as A).a = 8`,
//! `bump(p[0] as A)` and `return u as A | null` of a parameter reach the one object (#5039).
//! A union's members may overlap (a class and its base class or an interface it implements,
//! `string` and `"a"`): asserted as one member, a value held by another that is one of its
//! values (a subclass, an implementing class, a literal of it) converts, and one held by a base
//! class is tested for the subclass, as Node keeps the value (#5045).

use velt_common::Span;

use crate::body::places::{is_place, set_place_mode};
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, PatKind as P, TyId, TyKind, UseMode};

use super::downcast::Instance;

use super::union_coerce::outer_mode;

impl FnCx<'_, '_> {
    /// `h` read by `Borrow` when it is a place moved out of a variable that doesn't own its
    /// value (a parameter, `this`, a capture, a `for...of` element): the assertion's match
    /// then binds a share of the member, the one object JavaScript returns (`return u as A`
    /// of a parameter, #5039), not a copy of its fields.
    pub(super) fn borrow_unowned(&self, mut h: hir::Expr) -> hir::Expr {
        if !is_place(&h) || outer_mode(&h) != Some(UseMode::Move) {
            return h;
        }
        let H::Local(l, _) = crate::body::places::root_expr(&h).kind else {
            return h;
        };
        if matches!(
            self.local_kind(l),
            LocalKind::Param | LocalKind::This | LocalKind::Capture | LocalKind::Elem
        ) {
            set_place_mode(&mut h, UseMode::Borrow);
        }
        h
    }

    /// `v`, a member bound by `Borrow` out of a union place, shared when it is an object type
    /// or array: it is the one value the union holds (`bump(p[0] as A)` writes it, #5039), and
    /// a copy of its fields would be another.
    pub(super) fn share_borrowed(&mut self, v: hir::Expr) -> hir::Expr {
        let object = self.adt_of(v.ty).is_some() || self.cx.ty.array_elem(v.ty).is_some();
        if !object || !is_place(&v) || outer_mode(&v) != Some(UseMode::Borrow) {
            return v;
        }
        let (ty, span) = (v.ty, v.span);
        self.intrinsic(Intrinsic::Share, vec![v], ty, span)
    }

    /// The arm of a member assertion (`u as target`, `narrowing_casts.rs`) for member `m`
    /// (variant `i` of union `u`) that overlaps `target` (module docs): its value converted
    /// (`Z | B` as `Z` of a `B`, `"a" | string` as `string` of the `"a"`), or tested for
    /// `target` when `target` is a subclass of `m`, else `type assertion failed`. `None` when `m` doesn't overlap `target`.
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
        if !converts && !tested {
            return None;
        }
        let mode = match (self.cx.is_copy(m), consume) {
            (true, _) => UseMode::Copy,
            (false, true) => UseMode::Move,
            (false, false) => UseMode::Borrow,
        };
        let b = self.new_local("<member>", m, false, span, LocalKind::Bind);
        let value = self.mk(H::Local(b, mode), m, span);
        let value = match self.cx.class_of(m).is_some() || matches!(self.cx.ty.kind(m), TyKind::Dyn(..)) {
            true => self.share_if_place(value),
            false => self.share_borrowed(value),
        };
        let body = match (converts, class) {
            (false, Some(c)) => {
                let test = self.mk(H::Local(b, UseMode::Borrow), m, span);
                let cond = self.class_test(test, c, span)?;
                let then = self.mk(H::Downcast(Box::new(value)), target, span);
                let name = self.cx.display(target);
                let msg = format!("TypeError: type assertion failed: the value is not of type `{name}`");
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
}
