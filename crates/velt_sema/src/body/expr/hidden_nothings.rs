//! Nothings held by a union member (#1268). `T | string | undefined` at `T = number | null`
//! keeps the generic union's layout (velt_sema `anon::canon_union`, velt_vir `canon_union`):
//! its `null` is the `T` member holding `null`, while the same type written out,
//! `number | string | null | undefined`, is one option of a plain union. A value converts
//! between the two forms state by state: each nothing and each member of the source becomes
//! the target's.
//!
//! Outside generic code, a value of such a type (a generic function's result, a field of a
//! generic class) is converted to the written-out form where it is read
//! (`flatten_hidden_nothings`), so `== null`, `??` and narrowing see every nothing it holds. So is
//! one with a union as a member (`T | boolean` at `T = string | number`). A variable written with
//! such a type (`f: OneOrMore<string | null>`, #6799) has the written-out type itself, which tests
//! of it narrow: a declared one ([`FnCx::flat_type`]), and a parameter or a name of a pattern as
//! a variable of the same name made from it ([`FnCx::flat_names`]) where the body needs it
//! (`body/flat_uses.rs`).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::flat_uses::FlatUses;
use crate::body::places::{is_place, seen_place, set_place_mode};
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, LocalId, Nothing, PatKind as P, TyId, UseMode};

impl FnCx<'_, '_> {
    /// The nothings `t` holds through members of its union (`None`: none).
    pub(crate) fn hidden_nothing(&mut self, t: TyId) -> Option<Nothing> {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.cx.union_def(core)?;
        let members = self.cx.union_members(core)?;
        members
            .iter()
            .filter_map(|m| match *m == self.cx.ty.unit {
                // A `void` member (`R | Promise<R>` at `R = void`, `Ctx::void_members_kept`).
                true => Some(Nothing::Undefined),
                false => self.cx.ty.nothing_of(*m),
            })
            .reduce(Nothing::join)
    }

    /// Every nothing `t` holds: its own and its members'.
    pub(super) fn all_nothings(&mut self, t: TyId) -> Option<Nothing> {
        match (self.cx.ty.nothing_of(t), self.hidden_nothing(t)) {
            (Some(a), Some(b)) => Some(a.join(b)),
            (a, b) => a.or(b),
        }
    }

    /// Does a value of `from` convert to `exp` state by state (`coerce_hidden_nothings`):
    /// either holds a nothing through a union member, and `from` has states to match on.
    pub(super) fn converts_by_state(&mut self, from: TyId, exp: TyId) -> bool {
        if self.hidden_nothing(from).is_none() && self.hidden_nothing(exp).is_none() {
            return false;
        }
        let core = self.cx.ty.core(from).unwrap_or(from);
        self.cx.ty.nothing_of(from).is_some() || self.cx.union_def(core).is_some()
    }

    /// `h` converted to `exp` state by state (`converts_by_state` holds): `Err` when a
    /// nothing or a member of `h` has no place in `exp`.
    pub(super) fn coerce_hidden_nothings(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let found = self.all_nothings(h.ty);
        let want = self.all_nothings(exp);
        if let Some(f) = found {
            if !want.is_some_and(|w| f.within(w)) {
                return Err(h);
            }
        }
        self.by_state(h, exp, None)
    }

    /// `h` as `exp`, each nothing and member of its own (`live`: the members it can be).
    pub(crate) fn by_state(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        live: Option<&[u32]>,
    ) -> Result<hir::Expr, hir::Expr> {
        self.by_state_with(h, exp, live, &mut |s, v| s.try_coerce(v, exp))
    }

    /// [`Self::by_state`], each member's value made one of `exp` by `convert`.
    pub(crate) fn by_state_with(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        live: Option<&[u32]>,
        convert: &mut dyn FnMut(&mut Self, hir::Expr) -> Result<hir::Expr, hir::Expr>,
    ) -> Result<hir::Expr, hir::Expr> {
        let sty = h.ty;
        let span = h.span;
        let consume = !seen_place(&h) || super::union_coerce::outer_mode(&h) == Some(UseMode::Move);
        let mut arms = vec![];
        for n in self.nothing_arms(sty) {
            let pat = self.one_nothing_pat(n, sty, span);
            let Some(body) = self.nothing_as(n, exp, span) else {
                return Err(h);
            };
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        let core = self.cx.ty.core(sty).unwrap_or(sty);
        let parts: Vec<(Option<u32>, TyId)> = match self.cx.union_def(core) {
            Some(_) => self
                .cx
                .union_members(core)
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .map(|(v, m)| (Some(v as u32), m))
                .collect(),
            None => vec![(None, core)],
        };
        let def = self.cx.union_def(core).map(|(d, _)| d);
        let ruled_out = |v: &Option<u32>| v.is_some_and(|v| live.is_some_and(|l| !l.contains(&v)));
        let partial = parts.iter().any(|(v, _)| ruled_out(v));
        for (v, m) in parts.into_iter().filter(|(v, _)| !ruled_out(v)) {
            let (sub, value) = self.member_binding(m, consume, span);
            let body = match m == self.cx.ty.unit {
                true => self.nothing_as(Nothing::Undefined, exp, span),
                false => convert(self, value).ok(),
            };
            let Some(body) = body else {
                return Err(h);
            };
            let mut pat = match (def, v) {
                (Some(def), Some(variant)) => self.pat(
                    P::Variant {
                        def,
                        variant,
                        args: vec![sub],
                    },
                    core,
                    span,
                ),
                _ => sub,
            };
            if core != sty {
                pat = self.present_pat(pat, sty, span);
            }
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        if partial {
            arms.push(self.unreachable_arm(sty, span));
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, exp, span))
    }

    /// Nothing `which` as a value of `exp`: its own, or a member's (`nothing_in_member`).
    fn nothing_as(&mut self, which: Nothing, exp: TyId, span: Span) -> Option<hir::Expr> {
        let own = self.cx.ty.nothing_of(exp).is_some_and(|n| match which {
            Nothing::Undefined => n.has_undefined(),
            _ => n.has_null(),
        });
        if own {
            return Some(self.nothing_value(which, exp, span));
        }
        self.nothing_in_member(which, exp, span)
    }

    /// `h` in the written-out form of its type when that holds a nothing through a union member
    /// (module docs): `T | string | undefined` at `T = number | null` becomes
    /// `number | string | null | undefined`. A place is read as a share. So is one with a union as a
    /// member and no nothing where the body needs it (`body/flat_uses.rs`).
    pub(crate) fn flatten_hidden_nothings(&mut self, mut h: hir::Expr) -> hir::Expr {
        let Some(flat) = self.written_out(h.ty, h.span) else {
            return h;
        };
        if !self.reads_flat(h.ty, h.span) {
            return h;
        }
        if is_place(&h) {
            set_place_mode(&mut h, UseMode::Borrow);
        }
        match self.coerce_hidden_nothings(h, flat) {
            Ok(h) | Err(h) => h,
        }
    }

    /// [`Self::written_out`] of the type of a variable or a field path of the program.
    pub(crate) fn flat_type(&mut self, t: TyId, span: Span) -> Option<TyId> {
        let flat = self.written_out(t, span)?;
        let core = self.cx.ty.core(t).unwrap_or(t);
        let members = self.cx.union_members(core)?;
        // One with a `void` member alone (`void | Promise<void>`) is a variable's as it is.
        let nested = members.iter().any(|&m| self.has_states(m));
        (nested && self.written_here() && !self.hidden_beside_fn(t)).then_some(flat)
    }

    /// Is `t` a union with a function beside a member that may be nothing (`T | (() => T)` at
    /// `T = string | null`)? A test for the function leaves its result in the other form.
    fn hidden_beside_fn(&mut self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        let members = self.cx.union_members(core).unwrap_or_default();
        self.hidden_nothing(t).is_some() && members.iter().any(|&m| self.cx.is_function_ty(m))
    }

    /// Is this code the program's, neither std's nor generated? What a generator makes for a union
    /// (std's `writeJson`) goes by the members as they are.
    pub(crate) fn written_here(&self) -> bool {
        let generated = self.cx.modules[self.module]
            .path
            .starts_with("<generated>/");
        !generated && !self.cx.scopes[self.module].is_std
    }

    /// Is member `m` of a union one itself, or one that may be nothing?
    fn has_states(&self, m: TyId) -> bool {
        self.cx.ty.nothing_of(m).is_some() || self.cx.union_def(m).is_some()
    }

    /// The written-out form of `t`, a union with a member that is a union, may be nothing or is
    /// `void`, whose value is `undefined` (module docs); `None` when it is that form, or depends on a type parameter.
    pub(crate) fn written_out(&mut self, t: TyId, span: Span) -> Option<TyId> {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.cx.union_def(core)?;
        let members = self.cx.union_members(core)?;
        let nested = |m: &TyId| *m == self.cx.ty.unit || self.has_states(*m);
        if !members.iter().any(nested) || self.cx.has_type_params(t) {
            return None;
        }
        let own = self.cx.ty.nothing_of(t);
        let flat = self.cx.union_with(&members, own, span);
        (flat != t && !self.cx.ty.has_error(flat)).then_some(flat)
    }

    /// [`Self::flat_names`] of the names pattern `p` binds.
    /// `body`: the loop's, whose uses are all there are.
    pub(crate) fn flat_bindings(
        &mut self,
        p: &hir::Pat,
        body: Option<&ast::Block>,
        out: &mut Vec<hir::Stmt>,
    ) {
        let name = |l: LocalId| self.f.locals[l.0 as usize].name.clone();
        let bound = crate::ownership::derived::pat_locals(p);
        let names: Vec<String> = bound.into_iter().map(name).collect();
        self.flat_names(
            names.iter().map(String::as_str),
            &|u| body.is_some_and(|b| u.of_fn(std::iter::empty(), b)),
            out,
        );
    }

    /// The names of `names` declared in this scope whose type has a written-out form, declared
    /// again with it: the statements setting them. `scan` looks at the code using the names, which
    /// are left as they are where it needs none; it says whether it did.
    pub(crate) fn flat_names<'n, 'b>(
        &mut self,
        names: impl Iterator<Item = &'n str>,
        scan: &dyn Fn(&mut FlatUses<'b>) -> bool,
        out: &mut Vec<hir::Stmt>,
    ) {
        let mut uses = None;
        for name in names {
            let scope = self.f.scopes.last().expect("ICE: no scope");
            let Some(&l) = scope.names.get(name) else {
                continue;
            };
            let def = &self.f.locals[l.0 as usize];
            let (ty, mutable, span) = (def.ty, def.mutable, def.span);
            let Some(flat) = self.flat_type(ty, span) else {
                continue;
            };
            let uses = uses.get_or_insert_with(|| {
                let mut u = FlatUses::default();
                scan(&mut u).then_some(u)
            });
            // `#param0`, a parameter taken apart, is no name of the code's.
            let left = |u: &FlatUses| !name.starts_with('#') && !u.needs(name);
            if !self.flat.all && uses.as_ref().is_some_and(left) {
                self.flat.left = true;
                continue;
            }
            let read = self.mk(H::Local(l, UseMode::Borrow), ty, span);
            let Ok(init) = self.coerce_hidden_nothings(read, flat) else {
                continue;
            };
            let kind = match self.local_kind(l) {
                LocalKind::Const => LocalKind::Const,
                _ => LocalKind::Let,
            };
            let shadow = self.new_local(name, flat, mutable, span, kind);
            let scope = self.f.scopes.last_mut().expect("ICE: no scope");
            scope.names.insert(name.into(), shadow);
            out.push(hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: shadow,
                    init: Some(init),
                },
                span,
            });
        }
    }

    /// The run-time test of `s == null` / `s === null` / `s === undefined` (`word`, `strict`),
    /// negated for `!=` / `!==`.
    pub(super) fn null_compare_test(
        &mut self,
        s: hir::Expr,
        word: &str,
        strict: bool,
        is_eq: bool,
        span: Span,
    ) -> hir::Expr {
        let b = self.cx.ty.bool_;
        let e = match (strict, word) {
            (true, "null") => self.intrinsic(hir::Intrinsic::IsNull, vec![s], b, span),
            (true, _) => self.undefined_test(s, span),
            _ => self.intrinsic(hir::Intrinsic::IsNullish, vec![s], b, span),
        };
        self.negated(e, !is_eq, span)
    }
}
