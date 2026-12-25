//! Member assertions (`u as M`, `narrowing_casts.rs`) on a union value held by another member
//! whose value is an `M` too, though neither type converts to the other by itself: a tuple as a
//! wider read-only array or an `Iterable`, an object as a `Record` its fields fit, an
//! `Iterable<unknown>` that holds a `Map` as an `Iterable<[string, number]>`, and an
//! `Iterable<number>` that holds an array as a union with an array member (`Json`). TypeScript's
//! assertion converts nothing, and Node reads the one value (#5341, #4992).
//!
//! The value goes through `any`, which gives a view of the one array or object, never a copy of
//! it (velt_vir lower/array_view.rs, lower/record_view.rs), and tests at run time what the types
//! leave open: a value that is no `M` stops the program with a `TypeError`, as before. A member
//! whose values can't be an `M` has no such arm, so the program has no code for one.
//!
//! An instance of a class asserted to an object type of fields it has (`class Both { n = 4 }` as
//! `{ n: number }`) is a view only where the whole program allows one (`crate::view_refusal`),
//! and a copy elsewhere: the arm tests that it got the one object, and stops the program as
//! before where it did not. An object of another object type converts by itself, checked by
//! `crate::object_copies`.

use rustc_hash::FxHashMap;
use velt_common::Span;

use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, PatKind as P, TyId, TyKind, UseMode};

/// The pairs of types looked at, and whether a value of the first may be one of the second.
pub(super) type Seen = FxHashMap<(TyId, TyId), bool>;

/// How deep elements and properties are looked into (the types may be recursive).
const MAX_DEPTH: u32 = 6;

impl FnCx<'_, '_> {
    /// The arm of a member assertion (`u as target`) for member `m` (variant `i` of union `u`)
    /// whose values may fit `target` (module docs); `None` when none can.
    #[allow(clippy::too_many_arguments)] // the parts of the assertion, as `overlap_member_arm`
    pub(super) fn fitting_member_arm(
        &mut self,
        def: DefId,
        i: usize,
        m: TyId,
        u: TyId,
        target: TyId,
        consume: bool,
        span: Span,
        seen: &mut Seen,
    ) -> Option<hir::Arm> {
        if !self.may_fit(m, target, span, seen) {
            return None;
        }
        let mode = match (self.cx.is_copy(m), consume) {
            (true, _) => UseMode::Copy,
            (false, true) => UseMode::Move,
            (false, false) => UseMode::Borrow,
        };
        let b = self.new_local("<member>", m, false, span, LocalKind::Bind);
        let value = self.mk(H::Local(b, mode), m, span);
        let body = self.fitting_value(value, target, span)?;
        let bind = self.pat(P::Binding(b, mode), m, span);
        let kind = P::Variant {
            def,
            variant: i as u32,
            args: vec![bind],
        };
        Some(hir::Arm {
            pat: self.pat(kind, u, span),
            guard: None,
            body,
        })
    }

    /// Union value `h` as `to`, which has the members `want` of `h`'s: each of those converts,
    /// one of another member that fits `to` all the same is that value, and any other panics
    /// (`type assertion failed`, naming `shown`).
    pub(super) fn members_or_panic(
        &mut self,
        h: hir::Expr,
        to: TyId,
        want: &[TyId],
        shown: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let name = self.cx.display(shown);
        let msg = format!("TypeError: type assertion failed: the value is not of type `{name}`");
        let never = self.cx.ty.never;
        let others = self.members_or_self(to);
        let mut seen = Seen::default();
        self.map_members(h, to, &mut |s, value| match want.contains(&value.ty) {
            true => {
                let value = s.share_borrowed(value);
                s.try_coerce(value, to).ok()
            }
            false => {
                // `Iterable<number>` as `Json`, of an array.
                if others
                    .iter()
                    .any(|&w| s.may_fit(value.ty, w, span, &mut seen))
                {
                    if let Some(v) = s.fitting_value(value, to, span) {
                        return Some(v);
                    }
                }
                let m = s.str_lit(&msg, span);
                Some(s.intrinsic(Intrinsic::Panic, vec![m], never, span))
            }
        })
    }

    /// `value`, of a member type that may fit `target` ([`Self::may_fit`]), as `target`: the one
    /// value, tested at run time. `None`, with nothing reported, where there is no such
    /// conversion yet: the assertion stops the program there, as for a member that can't fit.
    pub(super) fn fitting_value(
        &mut self,
        value: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let errors = self.cx.diags.len();
        let v = self.converted_value(value, target, span);
        if self.cx.diags.len() > errors {
            self.cx.diags.truncate(errors);
            return None;
        }
        v
    }

    fn converted_value(&mut self, value: hir::Expr, target: TyId, span: Span) -> Option<hir::Expr> {
        if self.cx.is_object_type(target) {
            return self.instance_as_object(value, target, span);
        }
        let Some(elem) = self.cx.iterable_elem(target) else {
            if self.record_args(target).is_some() {
                self.cx.any_unknown_views |= self.record_of_dynamic(target);
            }
            return self.through_any(value, target).ok();
        };
        // An array or a tuple is an `Iterable` of its own element type only: as another, it is
        // a view of that element type.
        let view = self.cx.ty.readonly_array(elem);
        if self.is_list(value.ty) {
            let v = self.through_any(value, view).ok()?;
            return self.try_coerce(v, target).ok();
        }
        let (init, held, any) = self.boxed_value(value, span)?;
        let read = self.mk(H::Local(held, UseMode::Borrow), any, span);
        let bool_ = self.cx.ty.bool_;
        let cond = self.intrinsic(Intrinsic::AnyIsArray, vec![read], bool_, span);
        let list = self.mk(H::Local(held, UseMode::Move), any, span);
        let other = list.clone();
        let list = self.coerce_dynamic(list, view, true).ok()?;
        let then = self.try_coerce(list, target).ok()?;
        let els = self.coerce_dynamic(other, target, true).ok()?;
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        let picked = self.mk(kind, target, span);
        let block = super::accessor_rmw::block(vec![init], Some(picked), span);
        Some(self.mk(H::Block(block), target, span))
    }

    /// `const <held> = value as any`: the statement, the variable and its type.
    fn boxed_value(
        &mut self,
        value: hir::Expr,
        span: Span,
    ) -> Option<(hir::Stmt, hir::LocalId, TyId)> {
        let any = self.any_ty()?;
        let value = self.share_if_place(value);
        let boxed = self.try_coerce(value, any).ok()?;
        let held = self.new_local("<held>", any, false, span, LocalKind::Temp);
        let kind = hir::StmtKind::Let {
            local: held,
            init: Some(boxed),
        };
        Some((hir::Stmt { kind, span }, held, any))
    }

    /// `value`, held as a class or an interface, as the object type `target`: tested for each
    /// class that has `target`'s fields, and that instance as `target`; one of another class
    /// stops the program with the assertion's `TypeError`.
    fn instance_as_object(
        &mut self,
        value: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let m = value.ty;
        let fitting = self.fitting_classes(m, target);
        let mut out = self.not_a_member(target, span);
        for h in self.top_classes(fitting) {
            let (class, _) = self.cx.class_of(h)?;
            if h == m {
                return self.instance_view(value, target, span);
            }
            let mut test = value.clone();
            set_place_mode(&mut test, UseMode::Borrow);
            let cond = self.class_test(test, class, span)?;
            let held = self.share_if_place(value.clone());
            let held = self.mk(H::Downcast(Box::new(held)), h, span);
            let then = self.instance_view(held, target, span)?;
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(out),
            };
            out = self.mk(kind, target, span);
        }
        Some(out)
    }

    /// The instance `value` as the object type `target`: `{ const h = value as any; const o = h
    /// as target; h === o ? o : <the assertion's TypeError> }`, so that a copy is never taken for
    /// the object.
    fn instance_view(&mut self, value: hir::Expr, target: TyId, span: Span) -> Option<hir::Expr> {
        let (init, held, any) = self.boxed_value(value, span)?;
        let read = self.mk(H::Local(held, UseMode::Borrow), any, span);
        let read = self.share_if_place(read);
        let view = self.coerce_dynamic(read, target, true).ok()?;
        self.note_view_cast(&view);
        let seen = self.new_local("<seen>", target, false, span, LocalKind::Temp);
        let kind = hir::StmtKind::Let {
            local: seen,
            init: Some(view),
        };
        let lets = vec![init, hir::Stmt { kind, span }];
        let one = self.mk(H::Local(held, UseMode::Borrow), any, span);
        let other = self.mk(H::Local(seen, UseMode::Borrow), target, span);
        let other = self.share_if_place(other);
        let other = self.try_coerce(other, any).ok()?;
        let bool_ = self.cx.ty.bool_;
        let cond = self.intrinsic(Intrinsic::AnyStrictEq, vec![one, other], bool_, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(self.mk(H::Local(seen, UseMode::Move), target, span)),
            els: Box::new(self.not_a_member(target, span)),
        };
        let picked = self.mk(kind, target, span);
        let block = super::accessor_rmw::block(lets, Some(picked), span);
        Some(self.mk(H::Block(block), target, span))
    }

    /// May a value of the union member `m` be a `target` as it stands (module docs)? `seen`: one
    /// for all members of an assertion, whose types often lead to the same ones.
    pub(super) fn may_fit(&mut self, m: TyId, target: TyId, span: Span, seen: &mut Seen) -> bool {
        self.fits_at((m, target), span, seen, 0)
    }

    /// [`Self::may_fit`], `depth` types inside the ones asked about. Each pair is looked at once,
    /// however many properties lead to it; one met again inside itself is taken to fit.
    fn fits_at(&mut self, pair: (TyId, TyId), span: Span, seen: &mut Seen, depth: u32) -> bool {
        if let Some(&fits) = seen.get(&pair) {
            return fits;
        }
        seen.insert(pair, true);
        let fits = self.pair_fits(pair, span, seen, depth);
        seen.insert(pair, fits);
        fits
    }

    fn pair_fits(
        &mut self,
        (m, target): (TyId, TyId),
        span: Span,
        seen: &mut Seen,
        depth: u32,
    ) -> bool {
        let std = self.cx.scopes[self.module].is_std;
        let open = |s: &mut Self, t: TyId| {
            (std || s.cx.is_object_type(target)) && s.cx.has_type_params(t)
                || s.cx.ty.has_error(t)
                || s.cx.dynamic(t).is_some()
                || s.cx.holds_lock(t)
                || s.cx.ty.mentions_array_rest(t)
        };
        if m == target || open(self, m) || open(self, target) {
            return false;
        }
        if self.cx.is_object_type(target) {
            return !self.fitting_classes(m, target).is_empty();
        }
        // An interface value may be any type that implements the interface.
        if let TyKind::Dyn(iface, _) = *self.cx.ty.kind(m) {
            if let TyKind::Dyn(want, _) = *self.cx.ty.kind(target) {
                return iface == want && self.cx.iterable_elem(m).is_some();
            }
            let object = matches!(self.cx.ty.kind(target), TyKind::Array(_) | TyKind::Tuple(_))
                || self.cx.class_of(target).is_some();
            return object && self.cx.find_impl(target, iface).is_some();
        }
        if self.is_list(m) {
            let elem = match *self.cx.ty.kind(target) {
                TyKind::Array(e) => Some(e),
                TyKind::Dyn(..) => self.cx.iterable_elem(target),
                _ => None,
            };
            return elem.is_some_and(|e| self.elements_fit((m, e), span, seen, depth));
        }
        self.object_fits_record((m, target), span, seen, depth)
    }

    fn is_list(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Array(_) | TyKind::Tuple(_))
    }

    /// Is each element of the array or tuple type `m` comparable with `elem`?
    fn elements_fit(
        &mut self,
        (m, elem): (TyId, TyId),
        span: Span,
        seen: &mut Seen,
        depth: u32,
    ) -> bool {
        let xs = match self.cx.ty.kind(m) {
            TyKind::Tuple(xs) => xs.clone(),
            TyKind::Array(x) => vec![*x],
            _ => return false,
        };
        xs.into_iter()
            .all(|x| self.part_fits((x, elem), span, seen, depth))
    }

    /// Is `target` a record with `string` keys, and `m` an object or another record each of
    /// whose properties is comparable with the record's values?
    fn object_fits_record(
        &mut self,
        (m, target): (TyId, TyId),
        span: Span,
        seen: &mut Seen,
        depth: u32,
    ) -> bool {
        let Some((k, v)) = self.record_args(target) else {
            return false;
        };
        if k != self.cx.ty.str_ {
            return false;
        }
        let props: Vec<TyId> = match self.record_args(m) {
            Some((_, w)) => vec![w],
            None => match self.object_members(m) {
                Some(ms) if ms.iter().any(|m| m.1.is_some()) => {
                    ms.into_iter().filter_map(|m| m.1).collect()
                }
                _ => return false,
            },
        };
        if self.cx.dynamic(v).is_some() {
            return true;
        }
        (props.into_iter()).all(|p| {
            let p = self.cx.ty.core(p).unwrap_or(p);
            self.part_fits((p, v), span, seen, depth)
        })
    }

    /// Is an element or a property of type `x` comparable with `part`, or may it fit a member of
    /// it in turn (a tuple in an array seen as `Json`)?
    fn part_fits(
        &mut self,
        (x, part): (TyId, TyId),
        span: Span,
        seen: &mut Seen,
        depth: u32,
    ) -> bool {
        if x == part {
            return true;
        }
        // By their parts first: asking whether a wide object type converts takes far longer.
        let inside = depth < MAX_DEPTH
            && (self.members_or_self(part).into_iter())
                .any(|w| self.fits_at((x, w), span, seen, depth + 1));
        if inside {
            return true;
        }
        // A question only: neither a copy it would make nor an error it would report counts.
        let (mark, errors) = (self.cx.object_copies.mark(), self.cx.diags.len());
        let comparable = self.elems_comparable(x, part, span) && self.cx.diags.len() == errors;
        self.cx.object_copies.rollback(mark);
        self.cx.diags.truncate(errors);
        comparable
    }

    /// The classes a value held as the class or interface `m` may be of that have every field of
    /// the object type `target`, of the same type.
    fn fitting_classes(&mut self, m: TyId, target: TyId) -> Vec<TyId> {
        let Some(want) = self.object_members(target) else {
            return vec![];
        };
        if want.iter().all(|w| w.2) {
            return vec![];
        }
        let mut held = self.classes_held(m);
        held.retain(|&h| {
            let have = self.object_members(h).unwrap_or_default();
            want.iter().all(
                |(name, ty, optional)| match have.iter().find(|f| f.0 == *name) {
                    None => *optional,
                    Some((_, have, _)) => match (have, ty) {
                        (Some(x), Some(y)) => {
                            x == y || *optional && self.cx.ty.opt_payload(*y) == Some(*x)
                        }
                        _ => false,
                    },
                },
            )
        });
        held
    }
}
