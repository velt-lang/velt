//! Sorting arrays of `any` values by a comparator that returns a dynamic value or may throw
//! ([`FnCx::dynamic_sort_name`]), and the receiver of a member access that is a call handing
//! back its receiver: `xs.sort().join(",")`, `s.add(1).add(2)` ([`FnCx::in_place_receiver`]).
//! `sort`, `reverse`, `fill` and `copyWithin` return the array as in JavaScript (#3760): they
//! return `this`, so a call hands back its receiver (`crate::hand_back`) and a chain borrows it
//! again.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyKind};

/// What a comparator written as a name names (`FnCx::named_cmp`).
enum NamedCmp {
    /// A function.
    Fn(hir::DefId),
    /// A local or module variable, of this type.
    Value(hir::TyId),
}

/// The receiver of a member access, with the statements that must run before it.
pub(super) struct Receiver {
    pub before: Vec<hir::Stmt>,
    pub recv: hir::Expr,
}

impl FnCx<'_, '_> {
    /// The method `sort(cmp)` or `toSorted(cmp)` of the array of `any` values of type `recv`
    /// calls (std/prelude/sort.velt): one whose comparator returns a dynamic value, which Node
    /// converts to a number (`true` is 1, `"-1"` is -1, `NaN` is 0; #2577), or else one whose
    /// comparator may throw.
    pub(super) fn dynamic_sort_name(
        &mut self,
        recv: hir::TyId,
        prop: &ast::Ident,
        args: &[ast::Expr],
    ) -> Option<ast::Ident> {
        let ([cmp], "sort" | "toSorted") = (args, prop.name.as_str()) else {
            return None;
        };
        let Some(elem) = self.cx.ty.array_elem(recv) else {
            // A typed array (`Float64Array`): its comparators are typed too.
            return match self.has_dynamic_sort(recv) {
                true => self.typed_sort_name(prop, cmp),
                false => None,
            };
        };
        if self.cx.dynamic(elem) != Some(crate::any::Dynamic::Any) {
            return self.typed_sort_name(prop, cmp);
        }
        let name = match (prop.name.as_str(), self.returns_dynamic(cmp)) {
            ("sort", true) => "sortAnyResult",
            ("toSorted", true) => "toSortedAnyResult",
            // A comparator that can't be seen to throw sorts as a typed array's.
            _ if !self.may_throw(cmp) => return self.typed_sort_name(prop, cmp),
            ("sort", false) => "sortDynamic",
            _ => "toSortedDynamic",
        };
        Some(ast::Ident {
            name: name.to_string(),
            span: prop.span,
        })
    }

    /// `sort(cmp)` or `toSorted(cmp)` of an array of typed elements, a typed array, or an `any[]`
    /// whose comparator can't be seen to throw, in a user module of a program whose calls through
    /// `any` throw (`throws::any_calls`). The comparator type of such a sort allows no error, so
    /// a comparator that calls what calls through `any` (a helper, a method, a closure of its
    /// own) throws what that type can't hold. One rule, whatever the comparator's shape (an
    /// arrow, a name, a member, a call, a conditional): the check that finds its type throwing
    /// `any` (`Ctx::any_sort_found`, for the comparators noted here in `FnSites::sort_cmps`: from
    /// a closure's inferred errors, a function value's, or a "mismatched types" of the argument)
    /// has the program checked again, and there it sorts as [`Self::dynamic_sort_name`]'s
    /// comparators that may throw do (`sortDynamic`, which sends the error to the caller as in
    /// JavaScript). A name already known to throw `any` sorts so at once. Every other comparator
    /// sorts as before, at its cost. So does every sort in the standard library (`toSorted`
    /// passing its comparator on to `sort`), which a program's comparator types never reach
    /// (std's nullable `cmp` is no comparator found throwing `any`): the check is defensive.
    /// A comparator found throwing the `ReferenceError` of a `const` read before its
    /// declaration sorts so too, in any user module (#4505).
    fn typed_sort_name(&mut self, prop: &ast::Ident, cmp: &ast::Expr) -> Option<ast::Ident> {
        // Also in a program without calls through `any`: a comparator reading a `const` before
        // its declaration throws its `ReferenceError` (`Ctx::any_sort_found`, #4505).
        if self.cx.scopes[self.module].is_std {
            return None;
        }
        if !(self.cx.any_calls_now() && self.throws_any_now(cmp)) {
            let at = super::method_value::strip_parens(cmp).span;
            let held = self.held_closure_span(cmp);
            let seeds = &self.cx.fn_sites.seeds.any_sorts;
            if !seeds.contains(&at) && !held.is_some_and(|s| seeds.contains(&s)) {
                self.cx.fn_sites.sort_cmps.insert(at);
                self.cx.fn_sites.sort_cmps.extend(held);
                return None;
            }
        }
        let name = match prop.name.as_str() {
            "sort" => "sortDynamic",
            _ => "toSortedDynamic",
        };
        Some(ast::Ident {
            name: name.to_string(),
            span: prop.span,
        })
    }

    /// When comparator `cmp` names a variable holding a closure (`const byKey = (a, b) => ...`):
    /// where the closure was written, the span its errors are reported at (the comparator's own
    /// span is the other one, `typed_sort_name`).
    fn held_closure_span(&mut self, cmp: &ast::Expr) -> Option<Span> {
        let ast::ExprKind::Ident(id) = &super::method_value::strip_parens(cmp).kind else {
            return None;
        };
        let Some(NamedCmp::Value(t)) = self.named_cmp(id) else {
            return None;
        };
        match self.cx.ty.kind(t) {
            TyKind::Closure(d) => Some(self.cx.fn_info(*d).span),
            _ => None,
        }
    }

    /// Does `recv` (a typed array) have the sort a comparator that may throw sorts with
    /// (`sortDynamic`, std/lang/typed_array)?
    fn has_dynamic_sort(&mut self, recv: hir::TyId) -> bool {
        let TyKind::Adt(d, args) = self.cx.ty.kind(recv).clone() else {
            return false;
        };
        crate::collect::lookup_method(self.cx, d, &args, "sortDynamic").is_some()
    }

    /// A "mismatched types" of `found` that is a typed sort's comparator (`FnSites::sort_cmps`)
    /// whose function type throws `any`: checked again, sorting as an `any[]`'s
    /// (`typed_sort_name`). True when so (the report is dropped).
    pub(super) fn any_sort_mismatch(&mut self, found: &hir::Expr) -> bool {
        let throws = match self.cx.ty.kind(found.ty).clone() {
            TyKind::FnPtr { throws, .. } => Some(throws),
            TyKind::Closure(d) => crate::throws::throws_now(self.cx, d, &[]),
            _ => None,
        };
        let Some(throws) = throws else {
            return false;
        };
        let members = self.cx.error_members(throws);
        let m = members.into_iter().find(|m| self.cx.sort_error(*m));
        m.is_some_and(|m| self.cx.any_sort_found(found.span, m))
    }

    /// Is comparator `cmp` a named function, or a variable holding a function, already known to
    /// throw `any` (checked before this use)? Its type says so where it is used, so it sorts as
    /// one the previous check found to throw `any` does ([`Self::typed_sort_name`]).
    fn throws_any_now(&mut self, cmp: &ast::Expr) -> bool {
        let ast::ExprKind::Ident(id) = &super::method_value::strip_parens(cmp).kind else {
            return false;
        };
        let Some(any) = self.cx.any_error() else {
            return false;
        };
        let throws = match self.named_cmp(id) {
            Some(NamedCmp::Fn(d)) => crate::throws::throws_now(self.cx, d, &[]),
            Some(NamedCmp::Value(t)) => match self.cx.ty.kind(t).clone() {
                TyKind::FnPtr { throws, .. } => Some(throws),
                TyKind::Closure(d) => crate::throws::throws_now(self.cx, d, &[]),
                _ => None,
            },
            None => None,
        };
        throws.is_some_and(|t| self.cx.error_members(t).contains(&any))
    }

    /// What comparator `id` names: a function, or a local or module variable of a type.
    fn named_cmp(&mut self, id: &ast::Ident) -> Option<NamedCmp> {
        if let Some(l) = self.lookup_local(&id.name, id.span) {
            return Some(NamedCmp::Value(self.local_ty(l)));
        }
        let Some(crate::ctx::Item::Def(d)) = self.lookup_item(&id.name, id.span) else {
            return None;
        };
        match &self.cx.info[d.0 as usize] {
            crate::defs::DefInfo::Fn(_) => Some(NamedCmp::Fn(d)),
            crate::defs::DefInfo::Global(_) => self.cx.global(d).map(|g| NamedCmp::Value(g.ty)),
            _ => None,
        }
    }

    /// Does comparator `cmp` return an `any` or `unknown`: an arrow or a function declared so, or a
    /// variable holding a function that does, or an `any` itself (called through `any`)? An arrow
    /// whose result is an `any` without saying so, or a member (`o.cmp`), is not seen yet: it
    /// sorts as before, and a result that is not a number stops it.
    fn returns_dynamic(&mut self, cmp: &ast::Expr) -> bool {
        let dynamic = |t: &ast::TypeExpr| match &t.kind {
            ast::TypeExprKind::Named { path, args } => {
                args.is_empty()
                    && matches!(path.as_slice(), [p] if p.name == "any" || p.name == "unknown")
            }
            _ => false,
        };
        match &super::method_value::strip_parens(cmp).kind {
            ast::ExprKind::Arrow { ret: Some(r), .. } => dynamic(r),
            ast::ExprKind::Ident(id) => {
                let Some(l) = self.lookup_local(&id.name, id.span) else {
                    // A function declared to return one (`function cmp(a: any, b: any): any`).
                    return match self.lookup_item(&id.name, id.span) {
                        Some(crate::ctx::Item::Def(d))
                            if matches!(
                                self.cx.info[d.0 as usize],
                                crate::defs::DefInfo::Fn(_)
                            ) =>
                        {
                            let ret = self.cx.fn_info(d).ret;
                            self.cx.dynamic(ret).is_some()
                        }
                        _ => false,
                    };
                };
                let t = self.local_ty(l);
                match self.cx.ty.kind(t).clone() {
                    TyKind::FnPtr { ret, .. } => self.cx.dynamic(ret).is_some(),
                    _ => self.cx.dynamic(t).is_some(),
                }
            }
            _ => false,
        }
    }

    /// May comparator `cmp` of an `any[]` throw? It writes a `throw`; or in a program with
    /// proxies (whose traps may throw) it reads through its `any` parameters or calls something,
    /// and a function named there may do anything; or in a program whose calls through `any`
    /// throw (`throws::any_calls`), the arrow or function expression calls something (a read
    /// through `any` throws nothing there; a named comparator is found by
    /// [`Self::typed_sort_name`]). Any other comparator sorts as before, at its cost.
    fn may_throw(&mut self, cmp: &ast::Expr) -> bool {
        use velt_syntax::visit::{walk_expr, Visit};
        struct Seen {
            throws: bool,
            reads: bool,
            calls: bool,
        }
        impl<'a> Visit<'a> for Seen {
            fn stmt(&mut self, s: &'a ast::Stmt) {
                self.throws |= matches!(s.kind, ast::StmtKind::Throw(_));
            }
            fn expr(&mut self, e: &'a ast::Expr) {
                use ast::ExprKind as E;
                self.reads |= matches!(e.kind, E::Member { .. } | E::Index { .. } | E::Call { .. });
                self.calls |= matches!(e.kind, E::Call { .. });
            }
        }
        let mut seen = Seen {
            throws: false,
            reads: false,
            calls: false,
        };
        let literal = matches!(
            super::method_value::strip_parens(cmp).kind,
            ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_)
        );
        let arrow = matches!(
            super::method_value::strip_parens(cmp).kind,
            ast::ExprKind::Arrow { .. }
        );
        walk_expr(cmp, &mut seen);
        let proxies = self.uses_proxy() && (seen.reads || !arrow);
        let any_calls = literal && seen.calls && self.cx.any_calls_now();
        seen.throws || proxies || any_calls
    }

    /// `recv`, checked from `object`, as the receiver of a member access: a call that hands back
    /// its receiver (`s.add(1).add(2)`, `xs.sort().join()`, `hand_back`) runs first and the
    /// receiver it hands back is borrowed.
    pub(super) fn in_place_receiver(&mut self, _object: &ast::Expr, recv: hir::Expr) -> Receiver {
        match self.split_hand_back(recv) {
            Ok((before, recv)) => Receiver { before, recv },
            Err(recv) => Receiver {
                before: vec![],
                recv,
            },
        }
    }

    /// `access`, run after `before` (a block expression when there are statements).
    pub(super) fn after_receiver(
        &mut self,
        before: Vec<hir::Stmt>,
        access: hir::Expr,
    ) -> hir::Expr {
        if before.is_empty() {
            return access;
        }
        let (ty, span) = (access.ty, access.span);
        let block = hir::Block {
            stmts: before,
            value: Some(Box::new(access)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }
}
