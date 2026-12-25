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
//! An arm makes the asserted type one whose values may be views, which its reads test for: it is
//! taken out again where the program never makes a value of its member (`crate::fits_made`).
//!
//! Left as they are, a `TypeError` where the value is held by the other member: an instance of a
//! class kept as an object type (its fields are read, `cast_member_held.rs`), and an array behind
//! an `Iterable` as an array type. Each would make a type of the whole program a view type, whose
//! every read pays for it, in programs that were right without.

use rustc_hash::FxHashMap;
use velt_common::Span;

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
        let list = matches!(self.cx.ty.kind(m), TyKind::Dyn(..)) && self.is_list(target);
        if list || !self.may_fit(m, target, span, seen) {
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
        // The name that tells the arm once the whole program is known (`crate::fits_made`).
        if let H::Local(b, _) = value.kind {
            self.f.locals[b.0 as usize].name = crate::fits_made::FITS.to_string();
        }
        let errors = self.cx.diags.len();
        let v = self.converted_value(value, target);
        if self.cx.diags.len() > errors {
            self.cx.diags.truncate(errors);
            return None;
        }
        v
    }

    fn converted_value(&mut self, value: hir::Expr, target: TyId) -> Option<hir::Expr> {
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
        // One that implements the asserted `Iterable` itself, an array of its elements included.
        self.through_any(value, target).ok()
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
            std && s.cx.has_type_params(t)
                || s.cx.ty.has_error(t)
                || s.cx.dynamic(t).is_some()
                || s.cx.holds_lock(t)
                || s.cx.ty.mentions_array_rest(t)
        };
        if m == target || open(self, m) || open(self, target) {
            return false;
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
}
