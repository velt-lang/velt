//! Narrowing by assignment, as TypeScript does: after `x = v` (and `let x: T = v`) the variable
//! holds what `v` is until the next assignment or join. A value that is not nullish rules out
//! `null` (`WrapSome`); a value of one member of a union local's type narrows the local to that
//! member (`let u: string | number = "x"; u.length`, `else { p = new B(); } p.b`). A value
//! cast to a type (`v = "7" as number | string`) has that whole type, as in TypeScript: it narrows
//! to what the type rules out (`null` for `r = x as Record<string, number>`), not to the value.

use velt_syntax::ast;

use super::expr::member::is_as_const;
use super::narrow::Fact;
use super::FnCx;
use crate::hir::{self, ExprKind as H, LocalId, Nothing};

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

    /// `let u: string | number = "x"` (`local` of type `ty`, `v` checked from `from`) holds a
    /// `string` until it is assigned, as in TypeScript.
    pub(crate) fn narrow_declared(
        &mut self,
        local: LocalId,
        ty: hir::TyId,
        from: &ast::Expr,
        v: &hir::Expr,
    ) {
        match narrowing_cast(from).filter(|_| !self.never_comes(v)) {
            Some(cast) => self.narrow_to_cast(local, ty, cast, v),
            None => self.narrow_to_assigned(local, ty, v),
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
            // A module variable: the members of the value, also of a union that is never null.
            H::Global(_) => self.switched_global(target),
            // `s.v = c ? f() : g()`: each branch converted to the option on its own.
            _ if copy
                || never
                || matches!(v.kind, H::WrapSome(_))
                || (self.cx.ty.opt_payload(v.ty).is_some() && self.branches_present(v)) =>
            {
                self.field_token(target)
            }
            _ => None,
        };
        let Some(t) = token else {
            return;
        };
        if let Some(cast) = narrowing_cast(value).filter(|_| !never) {
            return self.narrow_to_cast(t, place.ty, cast, v);
        }
        match copy {
            true => self.narrow(&Fact::NonNull(t)),
            false => self.narrow_to_assigned(t, place.ty, v),
        }
    }

    /// `token` (of type `ty`) was just assigned `v`, a value cast to the type `cast`: the facts
    /// that type establishes, whatever the value is. A field, a module variable and a variable a
    /// closure assigns may be cleared by a call: they are not null only where that is needed
    /// (`cast_narrowed`).
    pub(crate) fn narrow_to_cast(
        &mut self,
        token: LocalId,
        ty: hir::TyId,
        cast: &ast::TypeExpr,
        v: &hir::Expr,
    ) {
        let Some(to) = self.resolve_quiet(cast) else {
            return;
        };
        if self.cx.dynamic(to).is_some() || self.cx.ty.core(ty) == Some(self.cx.ty.never) {
            return;
        }
        let core = self.cx.ty.core(to).unwrap_or(to);
        self.f.written_paths.remove(&token);
        if self.may_be_cleared(token) {
            if self.cx.ty.nothing_of(to).is_none() && self.cx.ty.core(ty).is_some() {
                self.narrow(&Fact::Excludes(token, Nothing::Both));
            }
            return;
        }
        if self.cx.ty.nothing_of(to).is_some() {
            if let (Some(n), true) = (self.cx.ty.nothing_of(to), self.is_three_state(ty)) {
                match n {
                    Nothing::Null => self.narrow(&Fact::Excludes(token, Nothing::Undefined)),
                    Nothing::Undefined => self.narrow(&Fact::Excludes(token, Nothing::Null)),
                    Nothing::Both => {}
                }
            }
            return;
        }
        // A cast to one of Velt's own number types converts (`0.1 as f16`): the variable is still
        // compared as its declared type.
        let converts = core != self.cx.ty.f64
            && (self.cx.ty.is_numeric(core) || self.cx.ty.is_storage_float(core));
        if self.cx.union_def(core).is_none() && !converts {
            // One type: the value is that member.
            return self.narrow_to_assigned(token, ty, v);
        }
        if self.cx.ty.core(ty).is_some() {
            self.narrow(&Fact::NonNull(token));
        }
        let union = self.cx.ty.core(ty).unwrap_or(ty);
        if self.cx.union_view_new(union).is_some() {
            return;
        }
        let (Some(all), Some(some)) = (self.cx.union_members(union), self.cx.union_members(core))
        else {
            return;
        };
        let kept: Vec<u32> = (0..all.len() as u32)
            .filter(|&i| some.contains(&all[i as usize]))
            .collect();
        if kept.len() == some.len() && kept.len() < all.len() {
            self.narrow(&Fact::Members(token, kept));
        }
    }

    /// Is a value cast to `cast` of that one type: no union, nor one that may be null, nor an
    /// `any`, nor one of Velt's own number types?
    pub(crate) fn casts_to_one(&mut self, cast: &ast::TypeExpr) -> bool {
        if is_as_const(cast) {
            return true;
        }
        let Some(to) = self.resolve_quiet(cast) else {
            return false;
        };
        if self.cx.dynamic(to).is_some() || self.cx.union_def(to).is_some() {
            return false;
        }
        let ty = &self.cx.ty;
        let converts = to != ty.f64 && (ty.is_numeric(to) || ty.is_storage_float(to));
        !converts && ty.nothing_of(to).is_none()
    }

    /// `token` (a local or the token of a field path, of type `ty`) was just assigned the
    /// checked value `v`: the facts `v` establishes.
    pub(crate) fn narrow_to_assigned(&mut self, token: LocalId, ty: hir::TyId, v: &hir::Expr) {
        // Its nothings may be in a member (`hidden_nothings.rs`): a read tests it again.
        if self.flat_type(ty, v.span).is_some() {
            return;
        }
        // A value that never comes (`x = document.createElement("div")`, whose read of
        // `document` throws as on Node) leaves nothing after it to run: there the variable holds
        // what the expression's type says, which isn't null, as under `tsc`.
        if self.never_comes(v) {
            self.narrow(&Fact::NonNull(token));
            return;
        }
        self.narrow_to_enum(token, v);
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
        if self.token_path(token).is_some() {
            return;
        }
        let union = self.cx.ty.core(ty).unwrap_or(ty);
        if self.cx.union_def(union).is_some_and(|(d, _)| d == *def) && inner.ty == union {
            // A view (`x as U`, a literal with getters, `crate::union_views`) is no member, also
            // in the round that first makes one, before its family is assumed.
            if self
                .cx
                .view_at(union)
                .is_some_and(|(_, v, _)| v == *variant)
            {
                return;
            }
            self.narrow(&Fact::Members(token, vec![*variant]));
            // Any call may set a module variable again.
            if self.token_global_ty(token).is_some() {
                return;
            }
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
        if v.ty != union || self.token_path(token).is_some() {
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

/// The type of a cast that says what its value is: not `as const`, which leaves that to the value.
fn narrowing_cast(e: &ast::Expr) -> Option<&ast::TypeExpr> {
    cast_type(e).filter(|t| !is_as_const(t))
}

/// The type `T` of a cast `x as T` (in parentheses or not).
pub(crate) fn cast_type(e: &ast::Expr) -> Option<&ast::TypeExpr> {
    match &e.kind {
        ast::ExprKind::Paren(x) => cast_type(x),
        ast::ExprKind::Cast { ty, .. } => Some(ty),
        _ => None,
    }
}
