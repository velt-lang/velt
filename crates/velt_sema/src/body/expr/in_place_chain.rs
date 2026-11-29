//! Chaining on the in-place array methods: `xs.sort().join(",")`, `xs.reverse().length`,
//! `s.split(",").sort().map(f)`. In JS `sort`, `reverse`, `fill` and `copyWithin` return the
//! array itself; in Velt they return nothing, since returning the array would share it, which
//! makes every array of its type reference counted (std/prelude/array.velt). Used as the
//! receiver of a member access, though, the result is only borrowed, so the chain reads the
//! array they changed:
//! - on a place (`xs`, `this.items`, `rows[i]`) the place is read again after the call;
//! - on a temporary (`s.split(",")`) the temporary is kept in a local of a block expression,
//!   changed there and then borrowed, and dropped at the end of the block.
//!
//! Other uses of the result (`return xs.sort()`, `const ys = xs.sort()`) stay errors whose note
//! names the fix (`toSorted`, or call it on its own line).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, StmtKind as S, TyKind, UseMode};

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
    fn typed_sort_name(&mut self, prop: &ast::Ident, cmp: &ast::Expr) -> Option<ast::Ident> {
        if !self.cx.fn_sites.seeds.any_calls_throw || self.cx.scopes[self.module].is_std {
            return None;
        }
        if !self.throws_any_now(cmp) {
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
        let (Some(throws), Some(any)) = (throws, self.cx.any_type()) else {
            return false;
        };
        self.cx.error_members(throws).contains(&any) && self.cx.any_sort_found(found.span, any)
    }

    /// Is comparator `cmp` a named function, or a variable holding a function, already known to
    /// throw `any` (checked before this use)? Its type says so where it is used, so it sorts as
    /// one the previous check found to throw `any` does ([`Self::typed_sort_name`]).
    fn throws_any_now(&mut self, cmp: &ast::Expr) -> bool {
        let ast::ExprKind::Ident(id) = &super::method_value::strip_parens(cmp).kind else {
            return false;
        };
        let Some(any) = self.cx.any_type() else {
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
    fn may_throw(&self, cmp: &ast::Expr) -> bool {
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
        let any_calls = self.cx.fn_sites.seeds.any_calls_throw && literal && seen.calls;
        seen.throws || proxies || any_calls
    }

    /// `recv`, checked from `object`, as the receiver of a member access: when `object` is a
    /// call of `sort`, `reverse`, `fill` or `copyWithin` on an array, the call runs first and the
    /// receiver is the array it changed.
    pub(super) fn in_place_receiver(&mut self, object: &ast::Expr, recv: hir::Expr) -> Receiver {
        // `s.add(1).add(2)`: the call runs first, then the receiver it hands back is borrowed.
        let recv = match self.split_hand_back(recv) {
            Ok((before, recv)) => return Receiver { before, recv },
            Err(recv) => recv,
        };
        // `a.sort().reverse()`: the inner chain's statements run first, then this call.
        let (mut before, mut recv) = match recv.kind {
            H::Block(hir::Block {
                stmts,
                value: Some(value),
                ..
            }) if matches!(value.kind, H::Call { .. }) => (stmts, *value),
            kind => (vec![], hir::Expr { kind, ..recv }),
        };
        let unit = self.cx.ty.unit;
        // A frozen array's test around the call (`frozen_array.rs`): the test and the call run
        // first, then the place is read again.
        if let H::If { cond, els, .. } = &recv.kind {
            let tested = matches!(
                cond.kind,
                H::Call {
                    callee: hir::Callee::Intrinsic(hir::Intrinsic::IsFrozen),
                    ..
                }
            );
            let place = match &els.kind {
                H::Call { args, .. }
                    if tested && recv.ty == unit && in_place_call(object).is_some() =>
                {
                    args.first()
                        .filter(|a| self.cx.ty.array_elem(a.ty).is_some() && is_pure_place(a))
                }
                _ => None,
            };
            if let Some(again) = place.cloned() {
                let span = recv.span;
                before.push(stmt(S::Expr(recv), span));
                return Receiver {
                    before,
                    recv: again,
                };
            }
        }
        let array = match &mut recv.kind {
            H::Call { args, .. } if recv.ty == unit && in_place_call(object).is_some() => args
                .first_mut()
                .filter(|a| self.cx.ty.array_elem(a.ty).is_some()),
            _ => None,
        };
        let Some(array) = array else {
            return Receiver {
                recv: self.after_receiver(before, recv),
                before: vec![],
            };
        };
        let span = recv.span;
        if is_pure_place(array) {
            let again = array.clone();
            before.push(stmt(S::Expr(recv), span));
            return Receiver {
                before,
                recv: again,
            };
        }
        // A temporary: keep it in a local, change it there, then borrow it.
        let ty = array.ty;
        let tmp = self.new_local("<changed array>", ty, true, span, LocalKind::Temp);
        let changed = self.mk(H::Local(tmp, UseMode::BorrowMut), ty, span);
        let mut temporary = std::mem::replace(array, changed);
        set_place_mode(&mut temporary, UseMode::Move);
        let keep = S::Let {
            local: tmp,
            init: Some(temporary),
        };
        before.extend([stmt(keep, span), stmt(S::Expr(recv), span)]);
        Receiver {
            before,
            recv: self.mk(H::Local(tmp, UseMode::Borrow), ty, span),
        }
    }

    /// `h`, checked from `e`: when `e` calls `sort`, `reverse`, `fill` or `copyWithin` on a
    /// temporary array (`Object.keys(r).sort()`, `[...xs].sort(cmp)`), the array it changed, as
    /// in JavaScript. Nothing else holds the temporary, so returning it shares nothing. On a
    /// place (`xs.sort()`) the result stays `void` (`in_place_note`).
    pub(super) fn in_place_value(&mut self, e: &ast::Expr, h: hir::Expr) -> hir::Expr {
        let unit = self.cx.ty.unit;
        if h.ty != unit || in_place_call(e).is_none() {
            return h;
        }
        let (mut stmts, mut call) = match h.kind {
            H::Block(hir::Block {
                stmts,
                value: Some(value),
                ..
            }) if matches!(value.kind, H::Call { .. }) => (stmts, *value),
            kind => (vec![], hir::Expr { kind, ..h }),
        };
        let array = match &mut call.kind {
            H::Call { args, .. } => args
                .first_mut()
                .filter(|a| self.cx.ty.array_elem(a.ty).is_some() && !is_place(a)),
            _ => None,
        };
        let Some(array) = array else {
            return self.after_receiver(stmts, call);
        };
        let (ty, span) = (array.ty, call.span);
        let tmp = self.new_local("<changed array>", ty, true, span, LocalKind::Temp);
        let changed = self.mk(H::Local(tmp, UseMode::BorrowMut), ty, span);
        let temporary = std::mem::replace(array, changed);
        let keep = S::Let {
            local: tmp,
            init: Some(temporary),
        };
        stmts.extend([stmt(keep, span), stmt(S::Expr(call), span)]);
        let value = self.mk(H::Local(tmp, UseMode::Move), ty, span);
        self.after_receiver(stmts, value)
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

impl FnCx<'_, '_> {
    /// The note for code that uses the result of `xs.sort()`, `xs.reverse()`, `xs.fill(v)` or
    /// `xs.copyWithin(t, s)` on an array (`h`, checked from `e`) as a value other than a
    /// receiver, as in TypeScript.
    pub(crate) fn in_place_note(&self, e: &ast::Expr, h: &hir::Expr) -> Option<String> {
        let call = match &h.kind {
            H::Block(hir::Block {
                value: Some(value), ..
            }) => value,
            _ => h,
        };
        let H::Call { args, .. } = &call.kind else {
            return None;
        };
        let on_array = args
            .first()
            .is_some_and(|a| self.cx.ty.array_elem(a.ty).is_some());
        if h.ty != self.cx.ty.unit || !on_array {
            return None;
        }
        let (object, m) = in_place_call(e)?;
        let call = match m {
            "fill" => "fill(v)",
            "copyWithin" => "copyWithin(t, s)",
            _ => &format!("{m}()"),
        };
        let what = format!(
            "`{m}` changes the array in place and returns nothing in Velt (TypeScript returns the \
             same array; sharing it would make every array of its type reference counted)"
        );
        let then_use = if is_ast_place(object) {
            let xs = crate::body::switch::cases::source_text(object);
            format!("call `{xs}.{call};` on its own line, then use `{xs}`")
        } else {
            format!("store the array in a variable first (`const a = …; a.{call};`), then use `a`")
        };
        let copy = match m {
            "sort" => "; for a sorted copy that leaves the array unchanged, call `toSorted`",
            "reverse" => "; for a reversed copy that leaves the array unchanged, call `toReversed`",
            _ => "",
        };
        Some(format!(
            "{what}: {then_use}{copy}; a chained call such as `.{call}.join()` works as in \
             TypeScript"
        ))
    }

    /// `e` (checked as `h`) where a value of type `exp` is expected: reports the result of an
    /// in-place array method, which is `void`, with the fix; false for anything else.
    pub(crate) fn in_place_misuse(&mut self, e: &ast::Expr, h: &hir::Expr, exp: hir::TyId) -> bool {
        if exp == self.cx.ty.unit || self.cx.ty.is_bottom(exp) {
            return false;
        }
        let Some(note) = self.in_place_note(e, h) else {
            return false;
        };
        let expected = self.cx.display(exp);
        self.cx.error(
            velt_common::Diagnostic::error(format!("expected `{expected}`, found `void`"), e.span)
                .with_note(note),
        );
        true
    }
}

/// The receiver and method name of `x.sort(…)`, `x.reverse()`, `x.fill(…)` or
/// `x.copyWithin(…)` (possibly parenthesized).
fn in_place_call(e: &ast::Expr) -> Option<(&ast::Expr, &str)> {
    match &e.kind {
        ast::ExprKind::Paren(inner) => in_place_call(inner),
        ast::ExprKind::Call { callee, .. } => match &callee.kind {
            ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } if matches!(
                prop.name.as_str(),
                "sort" | "reverse" | "fill" | "copyWithin"
            ) =>
            {
                Some((object, prop.name.as_str()))
            }
            _ => None,
        },
        _ => None,
    }
}

/// A variable or a field path of one (`xs`, `this.items`), as opposed to a temporary.
fn is_ast_place(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => is_ast_place(object),
        ast::ExprKind::Paren(inner) => is_ast_place(inner),
        _ => false,
    }
}

/// A place that reads the same value again without running anything: a local and field or
/// index projections of one (with a local or literal index).
fn is_pure_place(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Local(..) => true,
        H::Field { base, .. } | H::UnwrapSome(base, _) | H::Downcast(base) => is_pure_place(base),
        H::UnwrapVariant { expr, .. } => is_pure_place(expr),
        H::Index { base, index, .. } => {
            is_pure_place(base) && matches!(index.kind, H::Local(..) | H::Lit(_))
        }
        _ => false,
    }
}

/// A place of any kind (a variable, a field or an element of one, a module variable), as
/// opposed to a temporary value; a local moved out (the array an inner `sort()` changed) is
/// a temporary.
fn is_place(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Local(_, mode) => *mode != UseMode::Move,
        H::Block(hir::Block { value, .. }) => value.as_deref().is_none_or(is_place),
        _ => matches!(
            e.kind,
            H::Global(_)
                | H::Field { .. }
                | H::Index { .. }
                | H::UnwrapSome(..)
                | H::UnwrapVariant { .. }
                | H::Downcast(_)
        ),
    }
}

fn stmt(kind: S, span: Span) -> hir::Stmt {
    hir::Stmt { kind, span }
}
