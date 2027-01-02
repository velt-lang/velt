//! Implicit conversions into union types (hir_encodings.md "Union types"):
//! - a member value is wrapped in its variant (`ExprKind::Variant`); a subclass converts to a
//!   base-class member and a concrete value to an interface member like elsewhere;
//! - a union value converts to a union with at least its members by re-tagging
//!   (`match (x) { A(a) => Wider.A(a), ... }`); a local narrowed to some of its members only
//!   needs those (the other variants are unreachable).
//!
//! The converted value keeps the use mode of its expression, like `WrapSome`: a borrowed place
//! wrapped for a borrowed parameter is copied by lowering, a moved one is moved.

use velt_common::Span;

use crate::body::places::seen_place;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, PatKind as P, TyId, UseMode};

impl FnCx<'_, '_> {
    /// `h` converted into union type `exp` (`Err` gives it back).
    pub(super) fn coerce_to_union(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.cx.union_def(exp).is_none() {
            return Err(h);
        }
        let targets = self.cx.union_members(exp).unwrap_or_default();
        if self.cx.union_def(h.ty).is_some() {
            return self.retag(h, exp, &targets);
        }
        let mut h = match self.maybe_promise_to_union(h, exp, &targets) {
            Ok(c) => return Ok(c),
            Err(h) => h,
        };
        if let Some(v) = self
            .closest_member(h.ty, &targets)
            .or_else(|| self.promise_fn_member(h.ty, &targets))
        {
            match self.try_coerce_or_same(h, targets[v]) {
                Ok(c) => return Ok(self.member_variant(v, c, exp, &targets)),
                Err(back) => h = back,
            }
        }
        for v in self.order_tried(h.ty, &targets) {
            match self.try_coerce(h, targets[v]) {
                Ok(c) => return Ok(self.member_variant(v, c, exp, &targets)),
                Err(back) => h = back,
            }
        }
        Err(h)
    }

    /// The member of `targets` a value of type `ty` goes to before any other that would take it:
    /// `ty` itself, or a literal's base type (`"s"` into `T | Mod<T>` at `T = string` is the
    /// `string`). Members are in canonical order (`Ctx::canon_key`), not as written, so the first
    /// member a value converts to is no better a choice than another; the one the value is
    /// closest to is the same whatever the order.
    fn closest_member(&mut self, ty: TyId, targets: &[TyId]) -> Option<usize> {
        if let Some(v) = targets.iter().position(|t| *t == ty) {
            return Some(v);
        }
        let hir::TyKind::Literal(lit) = self.cx.ty.kind(ty).clone() else {
            return None;
        };
        let base = self.cx.lit_base(&lit);
        targets.iter().position(|t| *t == base)
    }

    /// The members of `targets` in the order a value of type `ty` tries them: as they are, but
    /// - for a promise beside an `unknown` first those that are promises. `R | Promise<R>` at `R =
    ///   unknown` has both: the `unknown` takes any value, and an `await` of the union awaits only
    ///   what the promise member holds (#5777);
    /// - for an object those with most of its fields first, and none that shares no field with it
    ///   (`shared_fields.rs`, #7635).
    fn order_tried(&self, ty: TyId, targets: &[TyId]) -> Vec<usize> {
        let promise = |t: TyId| self.cx.ty.promise_payload(t).is_some();
        let mut order: Vec<usize> = (0..targets.len()).collect();
        if promise(ty) && targets.iter().any(|&t| self.cx.dynamic(t).is_some()) {
            order.sort_by_key(|&v| !promise(targets[v]));
        } else if let Some(names) = self.names_converted(ty) {
            order.retain(|&v| !self.shares_no_field(&names, targets[v]));
            order.sort_by_cached_key(|&v| self.names_missing(&names, targets[v]));
        }
        order
    }

    /// For a function value whose result holds a promise (`Promise<void> | undefined`), the
    /// first member of `targets` that is a function returning one: a member returning `void`
    /// would drop the promise, as for an arrow (`first_fitting`, #3716).
    fn promise_fn_member(&self, ty: TyId, targets: &[TyId]) -> Option<usize> {
        let fn_ret = |t: TyId| match self.cx.ty.kind(t) {
            hir::TyKind::FnPtr { ret, .. } => Some(*ret),
            _ => None,
        };
        if !fn_ret(ty).is_some_and(|r| self.holds_promise(r)) {
            return None;
        }
        targets
            .iter()
            .position(|t| fn_ret(*t).is_some_and(|r| self.holds_promise(r)))
    }

    /// `h` as a `t`: itself when it is one, else converted (`try_coerce`).
    fn try_coerce_or_same(&mut self, h: hir::Expr, t: TyId) -> Result<hir::Expr, hir::Expr> {
        if h.ty == t {
            return Ok(h);
        }
        self.try_coerce(h, t)
    }

    pub(super) fn union_variant(
        &self,
        def: DefId,
        type_args: &[TyId],
        variant: u32,
        h: hir::Expr,
        ty: TyId,
    ) -> hir::Expr {
        let span = h.span;
        let kind = H::Variant {
            def,
            type_args: type_args.to_vec().into(),
            variant,
            args: vec![h],
        };
        self.mk(kind, ty, span)
    }

    /// Union value `h` → union `exp` (`targets`): every member `h` can hold is a member of
    /// `exp` or converts to one (a literal to its base, a subclass to its base class, ...).
    fn retag(&mut self, h: hir::Expr, exp: TyId, targets: &[TyId]) -> Result<hir::Expr, hir::Expr> {
        let live = self.typed_variants(&h);
        let h = match self.retag_in(h, exp, targets, live.clone()) {
            Ok(r) => return Ok(r),
            Err(h) => h,
        };
        match self.without_valueless(h.ty, live) {
            Some(rest) => self.retag_in(h, exp, targets, Some(rest)),
            None => Err(h),
        }
    }

    /// The variants of the union `ty` (of `live`, `None`: all) that can hold a value, where
    /// some can't: `{ ok: true; value: never }` of a `Result<never, string>`, which TypeScript
    /// assigns to every `Result<T, string>`.
    fn without_valueless(&mut self, ty: TyId, live: Option<Vec<u32>>) -> Option<Vec<u32>> {
        let members = self.cx.union_members(ty).unwrap_or_default();
        let live = live.unwrap_or_else(|| (0..members.len() as u32).collect());
        let mut rest = live.clone();
        rest.retain(|&v| !self.valueless(members[v as usize]));
        (rest.len() < live.len() && !rest.is_empty()).then_some(rest)
    }

    /// Is `t` an object type with a member of type `never`, so that no value has it?
    fn valueless(&mut self, t: TyId) -> bool {
        let hir::TyKind::Adt(d, args) = self.cx.ty.kind(t).clone() else {
            return false;
        };
        if !self.cx.is_object_type(t) {
            return false;
        }
        let fields: Vec<TyId> = (self.cx.adt(d).into_iter())
            .flat_map(|a| a.fields.iter().filter(|f| !f.optional).map(|f| f.ty))
            .collect();
        let never = self.cx.ty.never;
        (fields.into_iter()).any(|f| self.cx.subst(f, &args) == never)
    }

    /// Union value `h` that holds one of its variants `live` (`None`: any) → union `exp`, as
    /// [`Self::retag`] (a field read a test narrowed: `field_narrow`).
    pub(crate) fn retag_live(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        live: Option<Vec<u32>>,
    ) -> Result<hir::Expr, hir::Expr> {
        let targets = self.cx.union_members(exp).unwrap_or_default();
        self.retag_in(h, exp, &targets, live)
    }

    fn retag_in(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        targets: &[TyId],
        live: Option<Vec<u32>>,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.cx.union_def(exp).is_none() {
            return Err(h);
        }
        self.map_members_in(h, exp, live, &mut |s, value| {
            let mut value = value;
            if let Some(j) = s.closest_member(value.ty, targets) {
                match s.try_coerce_or_same(value, targets[j]) {
                    Ok(c) => return Some(s.member_variant(j, c, exp, targets)),
                    Err(back) => value = back,
                }
            }
            for j in s.order_tried(value.ty, targets) {
                match s.try_coerce(value, targets[j]) {
                    Ok(c) => return Some(s.member_variant(j, c, exp, targets)),
                    Err(back) => value = back,
                }
            }
            // A type parameter's value whose bound's members are all `exp`'s (`K` of `K |
            // Falsy` as `KeyValue | Falsy`, #379) is the whole union, its member picked at run
            // time (`union_bound_value`).
            s.union_bound_value(value, exp).ok()
        })
    }

    /// Union value `h` → non-union `exp` that every member it can hold converts to (a union of
    /// literals to their base type, subclasses to a base class, implementors to an interface).
    pub(super) fn union_to_common(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        // A module constant's union converted to a common type (`share_module_const`).
        let h = self.share_module_const(h);
        // When every member converts, convert as an unnarrowed value does: one match over all
        // of them, which a union of literals folds to a table read (a narrowing would add an
        // unreachable arm that keeps it from folding).
        let all = self.map_members_in(h, exp, None, &mut |s, value| s.try_coerce(value, exp).ok());
        all.or_else(|h| self.map_members(h, exp, &mut |s, value| s.try_coerce(value, exp).ok()))
    }

    /// `h` shared when it is a module constant or a part of one (`X`, `O.u`) of a type that
    /// isn't copied, kept in the module state first (`crate::kept_consts::keep`): converted
    /// from a reference into an owned value (a box, an interface view), it would otherwise own
    /// no count of the object, and, evaluated at each use, each conversion would be another
    /// object, where Node has the one (#5025). Anything else as it is.
    pub(super) fn share_module_const(&mut self, h: hir::Expr) -> hir::Expr {
        let H::Global(d) = crate::body::places::root_expr(&h).kind else {
            return h;
        };
        if self.cx.is_copy(h.ty) {
            return h;
        }
        crate::kept_consts::keep(self.cx, d);
        self.share_if_place(h)
    }

    /// Union value `h`, narrowed by `instanceof` to class `target`, of the members it can
    /// still hold (`Error | MyErr` tested for `MyErr`), as a `target`: each member is it, one of
    /// its subclasses, or downcast to it.
    pub(crate) fn union_downcast(
        &mut self,
        h: hir::Expr,
        target: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        self.map_members(h, target, &mut |s, value| {
            if value.ty == target {
                return Some(value);
            }
            // A subclass of it (`Gone` of `Error | Io | Gone`, tested for `Io`): always one.
            if s.downcast_applies(target, value.ty) && s.cx.class_of(target).is_some() {
                return Some(s.coerce(value, target));
            }
            let span = value.span;
            s.downcast_applies(value.ty, target)
                .then(|| s.mk(H::Downcast(Box::new(value)), target, span))
        })
    }

    /// `match (h) { V(m) => f(m), ... }` over the variants union value `h` can hold (narrowing
    /// included); `Err(h)` when `f` rejects a member. Literal members are matched without a
    /// binding and passed as their constant.
    pub(super) fn map_members(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        f: &mut dyn FnMut(&mut Self, hir::Expr) -> Option<hir::Expr>,
    ) -> Result<hir::Expr, hir::Expr> {
        let live = self.typed_variants(&h);
        self.map_members_in(h, exp, live, f)
    }

    /// [`map_members`](Self::map_members) over the variants `live` (`None`: all).
    pub(crate) fn map_members_in(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        live: Option<Vec<u32>>,
        f: &mut dyn FnMut(&mut Self, hir::Expr) -> Option<hir::Expr>,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some((sdef, _)) = self.cx.union_def(h.ty) else {
            return Err(h);
        };
        if !self.cx.var_union_matches && self.cx.mentions_err_var(h.ty) {
            self.cx.var_union_matches = true;
        }
        let src = self.cx.union_members(h.ty).unwrap_or_default();
        let live = live.unwrap_or_else(|| (0..src.len() as u32).collect());
        let span = h.span;
        let consume = !seen_place(&h) || outer_mode(&h) == Some(UseMode::Move);
        let mut arms = vec![];
        for v in &live {
            let m = src[*v as usize];
            let (sub, value) = self.member_binding(m, consume, span);
            let Some(body) = f(self, value) else {
                return Err(h);
            };
            let pat = hir::Pat {
                kind: P::Variant {
                    def: sdef,
                    variant: *v,
                    args: vec![sub],
                },
                ty: h.ty,
                span,
            };
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        let what = "converting the union value";
        let mut view = |s: &mut Self, v: hir::Expr| {
            let again = v.clone();
            f(s, v).or_else(|| s.view_retag(again, exp, span))
        };
        arms.extend(self.view_arm(h.ty, consume, span, what, &mut view));
        self.view_of_this_round(h.ty, span, &mut view);
        if live.len() < src.len() {
            let retag = self.field_retag || self.reads_tested_copy(&h);
            let outer = std::mem::replace(&mut self.field_retag, retag);
            arms.push(self.unreachable_arm(h.ty, span));
            self.field_retag = outer;
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        let e = self.mk(kind, exp, span);
        Ok(self.undefined_converted(e))
    }

    /// The payload pattern and value of a union member of type `m` in a re-tagging arm.
    pub(super) fn member_binding(
        &mut self,
        m: TyId,
        consume: bool,
        span: Span,
    ) -> (hir::Pat, hir::Expr) {
        if self.cx.lit_value(m).is_some() {
            let wild = hir::Pat {
                kind: P::Wildcard,
                ty: m,
                span,
            };
            return (wild, self.lit_const(m, span));
        }
        let mode = if self.cx.is_copy(m) {
            UseMode::Copy
        } else if consume {
            UseMode::Move
        } else {
            UseMode::Borrow
        };
        let b = self.new_local("<union>", m, false, span, LocalKind::Bind);
        let bind = hir::Pat {
            kind: P::Binding(b, mode),
            ty: m,
            span,
        };
        (bind, self.mk(H::Local(b, mode), m, span))
    }

    /// `T | null` → `U | null` for a type `U` that `T` converts to (a union, an interface, a
    /// base class, ...): `match (h) { Some(v) => Some(<v as U>), null => null }`. When `T` is a
    /// union narrowed to `members` (the variants a flow test left), the payload converts as the
    /// narrowed union.
    pub(crate) fn option_to_option_narrowed(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        members: Option<Vec<u32>>,
    ) -> Result<hir::Expr, hir::Expr> {
        let (Some(hp), Some(ep)) = (self.cx.ty.opt_payload(h.ty), self.cx.ty.opt_payload(exp))
        else {
            return Err(h);
        };
        let span = h.span;
        let consume = !seen_place(&h) || outer_mode(&h) == Some(UseMode::Move);
        let mode = if self.cx.is_copy(hp) {
            UseMode::Copy
        } else if consume {
            UseMode::Move
        } else {
            UseMode::Borrow
        };
        let b = self.new_local("<some>", hp, false, span, LocalKind::Bind);
        if let Some(vs) = members {
            self.narrow_members(b, vs);
        }
        let value = self.mk(H::Local(b, mode), hp, span);
        let Ok(converted) = self.try_coerce(value, ep) else {
            return Err(h);
        };
        let bind = hir::Pat {
            kind: P::Binding(b, mode),
            ty: hp,
            span,
        };
        let arms = vec![
            hir::Arm {
                pat: hir::Pat {
                    kind: P::Some(Box::new(bind)),
                    ty: h.ty,
                    span,
                },
                guard: None,
                body: self.mk(H::WrapSome(Box::new(converted)), exp, span),
            },
            hir::Arm {
                pat: hir::Pat {
                    kind: P::None,
                    ty: h.ty,
                    span,
                },
                guard: None,
                body: self.mk(H::Lit(hir::Lit::Null), exp, span),
            },
        ];
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, exp, span))
    }

    /// `_ => panic(...)` for variants flow narrowing ruled out.
    pub(super) fn unreachable_arm(&self, ty: TyId, span: Span) -> hir::Arm {
        // A narrowed field is read again where it is used: a call since the test may have
        // changed it (the message of lowering's one-member check, `check_narrowed_variant`).
        let msg = match self.field_retag {
            true => {
                "TypeError: a narrowed field was set to a value of another type before this read"
            }
            false => "unreachable union member",
        };
        let msg = self.str_lit(msg, span);
        let never = self.cx.ty.never;
        hir::Arm {
            pat: hir::Pat {
                kind: P::Wildcard,
                ty,
                span,
            },
            guard: None,
            body: self.intrinsic(Intrinsic::Panic, vec![msg], never, span),
        }
    }

    /// The type an argument `h` gives a type parameter: of a union variable a test narrowed to
    /// some of its members, the union of those (`g(y)` with `y: S<T> | boolean` that is no
    /// `boolean` here); else its own.
    pub(super) fn narrowed_union_ty(&mut self, h: &hir::Expr) -> TyId {
        let Some(live) = self.narrowed_variants(h).filter(|vs| vs.len() > 1) else {
            return h.ty;
        };
        match self.cx.union_members(h.ty) {
            Some(ms) if live.len() < ms.len() => {
                let left: Vec<TyId> = live.iter().map(|v| ms[*v as usize]).collect();
                self.cx.union_of(&left, false, h.span)
            }
            _ => h.ty,
        }
    }

    /// The variants a (narrowed) union local read `h` can hold, if narrowed. A checked copy read as
    /// it is may hold any: what it was copied from may have changed since the test.
    pub(super) fn narrowed_variants(&self, h: &hir::Expr) -> Option<Vec<u32>> {
        match &h.kind {
            H::Local(l, _) if self.is_unsure_copy(*l) => None,
            H::Local(l, _) => self.allowed_members(*l),
            H::UnwrapSome(base, _) => self.narrowed_variants(base),
            // An awaited copy, whose payload is checked (`await_cleared::checked_base`).
            H::Downcast(base) if matches!(base.kind, H::Local(..)) && base.ty == h.ty => {
                self.narrowed_variants(base)
            }
            _ => None,
        }
    }
}

pub(super) fn outer_mode(e: &hir::Expr) -> Option<UseMode> {
    match e.kind {
        H::Local(_, m)
        | H::Field { mode: m, .. }
        | H::Index { mode: m, .. }
        | H::UnwrapSome(_, m)
        | H::UnwrapVariant { mode: m, .. } => Some(m),
        H::Downcast(ref x) | H::Upcast(ref x) => outer_mode(x),
        _ => None,
    }
}
