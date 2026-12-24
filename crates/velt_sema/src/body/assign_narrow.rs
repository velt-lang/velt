//! Narrowing by assignment, as TypeScript does: after `x = v` (and `let x: T = v`) the variable
//! holds what `v` is until the next assignment or join. A value that is not nullish rules out
//! `null` (`WrapSome`); a value of one member of a union local's type narrows the local to that
//! member (`let u: string | number = "x"; u.length`, `else { p = new B(); } p.b`). A cast value
//! is what the cast says, as in TypeScript, not what is cast: `p = api.v as T` holds a `T`
//! (#6116), and one cast to the variable's whole type (`v = "7" as number | string`) narrows
//! nothing ([`CastSays`]).

use velt_syntax::ast;

use super::narrow::Fact;
use super::FnCx;
use crate::hir::{self, ExprKind as H, LocalId, Nothing};

/// What the variable holds that a value is assigned to, going by the type the value is cast to.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CastSays {
    /// The value itself tells: it isn't cast, or to one type.
    Value,
    /// It is not null: cast to a union, whose members it may all be, or to one of the variable's
    /// number types.
    Present,
    /// It is not `undefined`: cast to a `T | null`.
    NotUndefined,
    /// Nothing more than the variable's type: cast to that, to a `T | undefined`, or to `any`.
    Nothing,
}

impl FnCx<'_, '_> {
    /// `target = value` (`place = v` checked) narrows the target like a check would (TS): to
    /// non-null, or to the union member assigned. A narrowed checked copy (`st.b = b` with
    /// `const b = st.b`) narrows a field path or a module variable, whose reads are checked, to
    /// non-null (`checked_copies`). A value that never comes (`pc = document.createElement("div")`,
    /// a cast of one too) narrows to what its type says, as under `tsc`. A local assigned in a
    /// `try` body may keep the narrowing the body started with (`expr::catch_kept`).
    pub(crate) fn narrow_after_assign(
        &mut self,
        place: &hir::Expr,
        target: &ast::Expr,
        value: &ast::Expr,
        v: &hir::Expr,
    ) {
        self.narrow_assigned(place, target, value, v);
        if let H::Local(l, _) = place.kind {
            self.assigned_in_try(l);
        }
    }

    fn narrow_assigned(
        &mut self,
        place: &hir::Expr,
        target: &ast::Expr,
        value: &ast::Expr,
        v: &hir::Expr,
    ) {
        let never = self.never_comes(v);
        let copy = !matches!(place.kind, H::Local(..)) && self.narrowed_copy(value);
        let token = match place.kind {
            H::Local(l, _) => Some(l),
            _ if copy || never || matches!(v.kind, H::WrapSome(_)) => self.field_token(target),
            _ => None,
        };
        let Some(t) = token else {
            return;
        };
        match copy {
            true => self.narrow(&Fact::NonNull(t)),
            false => self.narrow_to_value(t, place.ty, value, v),
        }
    }

    /// `token`, of type `ty`, was just assigned `value`, checked as `v`.
    pub(crate) fn narrow_to_value(
        &mut self,
        token: LocalId,
        ty: hir::TyId,
        value: &ast::Expr,
        v: &hir::Expr,
    ) {
        let says = match self.never_comes(v) {
            true => CastSays::Value,
            false => self.cast_says(value, ty),
        };
        match says {
            CastSays::Value => self.narrow_to_assigned(token, ty, v),
            CastSays::Present if matches!(v.kind, H::WrapSome(_)) => {
                self.narrow(&Fact::NonNull(token));
            }
            CastSays::NotUndefined
                if self.is_three_state(v.ty) && matches!(v.kind, H::WrapSome(_)) =>
            {
                self.narrow(&Fact::Excludes(token, Nothing::Undefined));
            }
            _ => {}
        }
    }

    /// What `value`, assigned to a variable of type `ty`, is by the type it is cast to.
    pub(crate) fn cast_says(&mut self, value: &ast::Expr, ty: hir::TyId) -> CastSays {
        let to = match cast_type(value) {
            Some(to) if !super::expr::member::is_as_const(to) => to,
            _ => return CastSays::Value,
        };
        let Some(to) = self.resolve_quiet(to) else {
            return CastSays::Nothing;
        };
        if to == ty || self.cx.dynamic(to).is_some() {
            return CastSays::Nothing;
        }
        match (self.cx.ty.nothing_of(to), self.cx.union_members(to)) {
            (Some(Nothing::Null), _) => CastSays::NotUndefined,
            (Some(_), _) => CastSays::Nothing,
            (None, Some(_)) => CastSays::Present,
            (None, None) if self.number_kind(to, ty) => CastSays::Present,
            (None, None) => CastSays::Value,
        }
    }

    /// Is `to` a number type that says how a number of the union `ty` is kept
    /// (`const z: u8 | string = 0 as u8`)? The variable stays any member then. A `number` does so
    /// only beside others (`u8 | number`).
    fn number_kind(&mut self, to: hir::TyId, ty: hir::TyId) -> bool {
        let union = self.cx.ty.core(ty).unwrap_or(ty);
        let members = self.cx.union_members(union).unwrap_or_default();
        let is_number = |&&m: &&hir::TyId| self.is_kept_number(m);
        self.is_kept_number(to)
            && (to != self.cx.ty.f64 || members.iter().filter(is_number).count() > 1)
    }

    fn is_kept_number(&self, t: hir::TyId) -> bool {
        self.cx.ty.is_numeric(t) || self.cx.ty.is_storage_float(t)
    }

    /// `token` (a local or the token of a field path, of type `ty`) was just assigned the
    /// checked value `v`: the facts `v` establishes.
    pub(crate) fn narrow_to_assigned(&mut self, token: LocalId, ty: hir::TyId, v: &hir::Expr) {
        // A value that never comes (`x = document.createElement("div")`, whose read of
        // `document` throws as on Node) leaves nothing after it to run: there the variable holds
        // what the expression's type says, which isn't null, as under `tsc`.
        if self.never_comes(v) {
            self.narrow(&Fact::NonNull(token));
            return;
        }
        let mut inner = v;
        if let H::WrapSome(x) = &v.kind {
            // On a `T | null | undefined` a `WrapSome` of a `T | null` only rules out
            // `undefined`.
            let present = !self.is_three_state(v.ty) || matches!(x.kind, H::WrapSome(_));
            if present {
                self.narrow(&Fact::NonNull(token));
            } else {
                self.narrow(&Fact::Excludes(token, Nothing::Undefined));
            }
            inner = match &x.kind {
                H::WrapSome(y) if present && self.is_three_state(v.ty) => y,
                _ if present => x,
                _ => return,
            };
        }
        // A conditional whose branches each give a value (`c = test ? x.d : x`, each branch
        // converted to the option on its own): not null either.
        if !matches!(v.kind, H::WrapSome(_))
            && !self.is_three_state(v.ty)
            && self.cx.ty.opt_payload(v.ty).is_some()
            && self.branches_present(v)
        {
            self.narrow(&Fact::NonNull(token));
            return;
        }
        if matches!(inner.kind, H::Match { .. } | H::If { .. } | H::Block(_)) {
            return self.narrow_to_branches(token, ty, inner);
        }
        let H::Variant { def, variant, .. } = &inner.kind else {
            return;
        };
        if self.token_path(token).is_some() || self.token_global_ty(token).is_some() {
            return;
        }
        let union = self.cx.ty.core(ty).unwrap_or(ty);
        if self.cx.union_def(union).is_some_and(|(d, _)| d == *def) && inner.ty == union {
            // A view (`x as U`, a literal with getters, `crate::union_views`) is no member, also
            // in the round that first makes one, before its family is assumed.
            if self
                .cx
                .union_view_new(union)
                .is_some_and(|(_, v, _)| v == *variant)
            {
                return;
            }
            self.narrow(&Fact::Members(token, vec![*variant]));
            if let Some(s) = self.f.scopes.last_mut() {
                s.held.push(token);
            }
        }
    }
}

impl FnCx<'_, '_> {
    /// Does the checked value `v` never come (`document.createElement("div")`, also cast: a cast
    /// of a `never` is a `never`)?
    pub(crate) fn never_comes(&self, v: &hir::Expr) -> bool {
        v.ty == self.cx.ty.never
    }

    /// A union value made of branches that each give some of the members of `token`'s union
    /// type: a re-tag (`result = await result` of a `R | Promise<R>` where `R` is `A | B`), or
    /// a conditional, `||` or `&&` (`x &&= "c"` on `"" | "a" | "c"` after `x = s` with
    /// `s: "" | "a"`, #3370): those members.
    fn narrow_to_branches(&mut self, token: LocalId, ty: hir::TyId, v: &hir::Expr) {
        let union = self.cx.ty.core(ty).unwrap_or(ty);
        let Some((udef, _)) = self.cx.union_def(union) else {
            return;
        };
        if v.ty != union
            || self.token_path(token).is_some()
            || self.token_global_ty(token).is_some()
        {
            return;
        }
        // A union with a view (`crate::union_views`, a variant after the members) may hold the
        // view whatever is assigned.
        let n = self.cx.union_members(union).map_or(0, |ms| ms.len() as u32);
        let mut vs = vec![];
        if !self.branch_variants(v, udef, n, &mut vs) {
            return;
        }
        vs.sort_unstable();
        vs.dedup();
        self.narrow(&Fact::Members(token, vs));
    }

    /// Does every branch of the conditional `e` give a present value (a `WrapSome`, or one that
    /// never comes)? False for a value that isn't a conditional.
    fn branches_present(&self, e: &hir::Expr) -> bool {
        let present = |x: &hir::Expr| {
            self.cx.ty.is_bottom(x.ty)
                || matches!(x.kind, H::WrapSome(_))
                || self.branches_present(x)
        };
        match &e.kind {
            H::Match { arms, .. } => !arms.is_empty() && arms.iter().all(|a| present(&a.body)),
            H::If { then, els, .. } => present(then) && present(els),
            H::Block(b) => b.value.as_deref().is_some_and(present),
            _ => false,
        }
    }

    /// The members (variants below `n` of union `udef`) that value `e` may be, gathered into
    /// `vs` through its branches; false when some branch gives something else.
    fn branch_variants(&self, e: &hir::Expr, udef: hir::DefId, n: u32, vs: &mut Vec<u32>) -> bool {
        if self.cx.ty.is_bottom(e.ty) {
            return true;
        }
        match &e.kind {
            H::Variant { def, variant, .. } if *def == udef && *variant < n => {
                vs.push(*variant);
                true
            }
            H::Match { arms, .. } => {
                (arms.iter()).all(|a| self.branch_variants(&a.body, udef, n, vs))
            }
            H::If { then, els, .. } => {
                self.branch_variants(then, udef, n, vs) && self.branch_variants(els, udef, n, vs)
            }
            H::Block(b) => {
                (b.value.as_deref()).is_some_and(|x| self.branch_variants(x, udef, n, vs))
            }
            _ => false,
        }
    }
}

/// Is `e` (in parentheses or not) a cast, `x as T`?
pub(crate) fn is_cast(e: &ast::Expr) -> bool {
    cast_type(e).is_some()
}

/// The `T` of `e`, a cast `x as T` (in parentheses or not).
fn cast_type(e: &ast::Expr) -> Option<&ast::TypeExpr> {
    match &e.kind {
        ast::ExprKind::Paren(x) => cast_type(x),
        ast::ExprKind::Cast { ty, .. } => Some(ty),
        _ => None,
    }
}
