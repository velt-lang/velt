//! What an index assignment used as a value (`(a[i] = v)`) has to hold while its index and value
//! run (#5488): JavaScript fixes the array first, so when either may put another one in the
//! variable's or field's place, the array is bound to a temporary before them, whatever path
//! leads to it ([`FnCx::fixed_path`]).
//!
//! Whether something may is asked of the checked code, not of how it is written: `this.next` is a
//! field or a getter, and `x + 1` runs `x`'s `valueOf` where `x` is an `any`. Whatever isn't known
//! to run nothing of the program's counts as able to replace the array.

use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::operators::SET_INDEX;

use super::assign_paths::{is_hoisted, is_literal, is_plain_path, strip_parens};
use super::setters::{side_effect_free, synth};
use crate::body::places::is_place;
use crate::body::{FnCx, Want};
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::visit_ref;

/// What a value is used for.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Stored: converted when it is an `any` and the place is not.
    Stored { into_any: bool },
    /// An operand or an index: an object's `valueOf` or `toString` runs.
    Operand,
}

impl FnCx<'_, '_> {
    /// Target `t` of an assignment used as a value, an element or a member, with the object it
    /// writes into bound first when code of the program's runs before the target is read again:
    /// in an index, in `value`, or in the path itself (a getter). JavaScript evaluates the path
    /// from left to right, then the index, then the value, and writes into the object the path
    /// gave. Where nothing runs `t` stays as it is.
    pub(super) fn bind_replaceable(
        &mut self,
        mut t: ast::Expr,
        value: &ast::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> ast::Expr {
        match &mut t.kind {
            ast::ExprKind::Index {
                object,
                index,
                more,
                ..
            } => {
                let index_runs = self.runs_code(index, Use::Operand)
                    || more.iter().any(|k| self.runs_code(k, Use::Operand));
                // The assignment to an `any` or a typed array (an indexer class) holds a variable
                // or field itself while the value runs.
                if !index_runs && is_plain_path(object) && self.holds_itself(object) {
                    return t;
                }
                let into_any = self.holds_any(object);
                let later = index_runs || self.runs_code(value, Use::Stored { into_any });
                **object = self.fixed_path(object, later, stmts);
            }
            ast::ExprKind::Member { object, .. } => {
                let later = self.runs_code(value, Use::Stored { into_any: false });
                **object = self.fixed_path(object, later, stmts);
            }
            _ => {}
        }
        t
    }

    /// Can't `target`, assigned `value`, be read back for the assignment's value as it is written:
    /// no plain path, one from a variable `value` assigns, one through a narrowed value, which
    /// `value` may clear, or a member whose object a getter gives or `value` may replace (#5549)?
    pub(super) fn not_read_back(&mut self, target: &ast::Expr, value: &ast::Expr) -> bool {
        !is_plain_path(target)
            || super::assign_start::reassigns_root(target, value)
            || (self.has_breakable_narrowing() && self.through_narrowed(target))
            || self.member_object_changes(target, value)
    }

    /// Is `target` a member of an object that isn't the same when `target` is read again after
    /// `value` was assigned to it: a getter gives it, or `value` may put another in its place?
    fn member_object_changes(&mut self, target: &ast::Expr, value: &ast::Expr) -> bool {
        let ast::ExprKind::Member { object, .. } = &strip_parens(target).kind else {
            return false;
        };
        if self.never_replaced(object) {
            return false;
        }
        let h = self.peeked(object);
        // `r.x` of a record gives an entry that may be missing.
        let ty = self.cx.ty.opt_payload(h.ty).unwrap_or(h.ty);
        self.is_reference(ty)
            && (self.code_in(&h) || self.runs_code(value, Use::Stored { into_any: false }))
    }

    /// `target op= value` on a record's key, the record and the key bound first where reading the
    /// target twice, as `r[k] = r[k] op value` does, runs something twice. `None` when it doesn't.
    pub(super) fn record_compound_once(
        &mut self,
        op: ast::BinaryOp,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        self.push_scope();
        let mut stmts = vec![];
        let t = self.read_twice(target, &mut stmts).or_else(|| {
            let mut t = strip_parens(target).clone();
            let (ast::ExprKind::Index { object, .. } | ast::ExprKind::Member { object, .. }) =
                &mut t.kind
            else {
                return None;
            };
            if side_effect_free(object) {
                return None;
            }
            **object = self.bind_hoisted(object, &mut stmts);
            Some(t)
        });
        let h = t.map(|t| self.assign(Some(op), &t, value, span));
        self.pop_scope();
        h.map(|h| self.with_temps_value(stmts, h))
    }

    /// Target `t` of `??=`, `||=` or `&&=`, which reads it and may then write it, as one that can
    /// be read twice: what runs something in its path or its index (a getter, `next()`) is bound
    /// first, in order. `None` when nothing does.
    pub(super) fn read_twice(
        &mut self,
        t: &ast::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> Option<ast::Expr> {
        let mut t = strip_parens(t).clone();
        match &mut t.kind {
            ast::ExprKind::Index {
                object,
                index,
                more,
                optional: false,
            } if more.is_empty() => {
                let index_runs = self.runs_code(index, Use::Operand);
                if !index_runs && is_simple(object) && self.reads_only(object) {
                    return None;
                }
                **object = self.fixed_path(object, index_runs, stmts);
                if index_runs {
                    **index = self.bind_hoisted(index, stmts);
                }
            }
            ast::ExprKind::Member {
                object,
                optional: false,
                ..
            } => {
                if is_simple(object) && self.reads_only(object) {
                    return None;
                }
                **object = self.fixed_path(object, false, stmts);
            }
            _ => return None,
        }
        (!stmts.is_empty()).then_some(t)
    }

    /// Path `e` as one that gives the same object when it is read again: as it is when nothing
    /// runs (`later`: code of the program's runs before that), else with the object bound to a
    /// temporary, each part before the index that comes after it.
    fn fixed_path(&mut self, e: &ast::Expr, later: bool, stmts: &mut Vec<hir::Stmt>) -> ast::Expr {
        if is_hoisted(e) || self.never_replaced(e) {
            return e.clone();
        }
        // What is known of the path is known of it with its object bound (`x.next.next`, not null).
        let known = self.facts_about(e);
        let mut e = strip_parens(e).clone();
        let is_path = is_simple(&e);
        match &mut e.kind {
            ast::ExprKind::Ident(_) | ast::ExprKind::This | ast::ExprKind::Super => {}
            ast::ExprKind::Member {
                object,
                optional: false,
                ..
            } => **object = self.fixed_path(object, false, stmts),
            ast::ExprKind::Index {
                object,
                index,
                more,
                optional: false,
            } => {
                let keys = std::iter::once(&mut **index).chain(more.iter_mut());
                let mut keys: Vec<&mut ast::Expr> = keys.collect();
                let runs: Vec<bool> = (keys.iter())
                    .map(|k| self.runs_code(k, Use::Operand))
                    .collect();
                let index_runs = runs.contains(&true);
                **object = self.fixed_path(object, index_runs, stmts);
                let mut after = later || index_runs;
                for (k, &runs) in keys.iter_mut().zip(&runs) {
                    // A variable may be assigned before it is read again.
                    if runs || (after && !is_literal(k) && !is_hoisted(k)) {
                        **k = self.bind_hoisted(k, stmts);
                    }
                    after |= runs;
                }
            }
            ast::ExprKind::NonNull(inner) | ast::ExprKind::Cast { expr: inner, .. } => {
                **inner = self.fixed_path(inner, false, stmts)
            }
            // A call, or another expression that is no path.
            _ if !is_path => return self.bind_hoisted(&e, stmts),
            _ => {}
        }
        self.narrow_as(&e, &known);
        let h = self.peeked(&e);
        let runs = self.code_in(&h);
        if !later && !runs {
            return e;
        }
        if matches!(self.cx.ty.kind(h.ty), TyKind::Tuple(_)) && self.names_held(&e) {
            return self.bind_tuple(&e, stmts);
        }
        if self.is_reference(h.ty) {
            return self.bind_hoisted(&e, stmts);
        }
        // A record's entry read by its name: there, or the assignment to a member of it stops.
        let entry = self.cx.ty.opt_payload(h.ty);
        if entry.is_some_and(|t| self.is_reference(t)) && self.is_record_entry(&e) {
            let there = synth(ast::ExprKind::NonNull(Box::new(e.clone())), e.span);
            return match entry.map(|t| self.cx.ty.kind(t)) {
                Some(TyKind::Tuple(_)) => self.bind_tuple(&there, stmts),
                _ => self.bind_hoisted(&there, stmts),
            };
        }
        if let ast::ExprKind::Member { object, .. }
        | ast::ExprKind::Index { object, .. }
        | ast::ExprKind::NonNull(object)
        | ast::ExprKind::Cast { expr: object, .. } = &mut e.kind
        {
            **object = self.fixed_path(object, true, stmts);
        }
        e
    }

    /// Does `e` name a value held somewhere, a variable, field, element or a record's entry
    /// (through `!` and `as`), not one a call made?
    fn names_held(&mut self, e: &ast::Expr) -> bool {
        let mut e = strip_parens(e);
        while let ast::ExprKind::NonNull(x) | ast::ExprKind::Cast { expr: x, .. } = &e.kind {
            e = strip_parens(x);
        }
        let h = self.peeked(e);
        // A field read through an interface's or bound's getter slot (`iface_field`).
        let slot = matches!(
            &h.kind,
            H::Call {
                callee: Callee::ParamMethod { .. } | Callee::Dyn { .. },
                ..
            }
        ) && matches!(e.kind, ast::ExprKind::Member { .. });
        slot || is_place(&h) || self.is_record_entry(e)
    }

    /// Is `e` an entry of a record, `r.x` or `r[k]`?
    fn is_record_entry(&mut self, e: &ast::Expr) -> bool {
        let (ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. }) = &e.kind
        else {
            return false;
        };
        let ty = self.peeked(object).ty;
        self.record_args(ty).is_some()
    }

    /// Is a value of type `t` a reference to an object, which a temporary holding it shares: not
    /// a struct or a union, whose copy it would be? A tuple is one once it has a second name.
    fn is_reference(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Dyn(..) => true,
            TyKind::Adt(d, _) => self.cx.enum_info(*d).is_none() && !self.cx.declared_struct(t),
            _ => false,
        }
    }

    /// Is `object` an `any` or of an indexer class (a typed array), whose element's assignment
    /// binds it itself before the value?
    fn holds_itself(&mut self, object: &ast::Expr) -> bool {
        let ty = self.peeked(object).ty;
        self.record_args(ty).is_none()
            && (self.cx.dynamic(ty).is_some() || self.has_instance_op(ty, SET_INDEX))
    }

    /// Is `object` (a path) an array or record of `any`, whose elements take one as it is?
    fn holds_any(&mut self, object: &ast::Expr) -> bool {
        if !is_simple(object) {
            return false;
        }
        let ty = self.peeked(object).ty;
        let element = match self.cx.ty.kind(ty) {
            TyKind::Array(e) => Some(*e),
            _ => self.record_args(ty).map(|(_, v)| v),
        };
        element.is_some_and(|e| self.cx.dynamic(e).is_some())
    }

    /// May evaluating `e`, or using its value as `used`, run code of the program's?
    fn runs_code(&mut self, e: &ast::Expr, used: Use) -> bool {
        // A temporary holds what ran, and is no other value than it was: bound again, a target
        // that is assigned as rewritten would be rewritten without end.
        if is_hoisted(strip_parens(e)) {
            return false;
        }
        match &strip_parens(e).kind {
            ast::ExprKind::Unary { expr, .. } => self.runs_code(expr, Use::Operand),
            ast::ExprKind::Binary { op, lhs, rhs } => {
                let logical = matches!(
                    op,
                    ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish
                );
                let used = if logical { used } else { Use::Operand };
                self.runs_code(lhs, used) || self.runs_code(rhs, used)
            }
            ast::ExprKind::Cond { cond, then, els } => {
                [cond, then, els].iter().any(|e| self.runs_code(e, used))
            }
            // A conversion of an `any` reads its fields.
            ast::ExprKind::Cast { expr, .. } => match used {
                Use::Stored { .. } => self.runs_code(expr, Use::Stored { into_any: false }),
                Use::Operand => self.runs_code(expr, used),
            },
            ast::ExprKind::NonNull(expr) => self.runs_code(expr, used),
            ast::ExprKind::Call { callee, args, .. } => {
                !self.is_math_fn(callee) || args.iter().any(|a| self.runs_code(a, Use::Operand))
            }
            // Into an array's element (`a[0] = a[1] = 0`), which replaces no variable or field.
            ast::ExprKind::Assign { op, target, value } => {
                let target = strip_parens(target);
                let ast::ExprKind::Index { object, index, .. } = &target.kind else {
                    return true;
                };
                let array = is_simple(target)
                    && self
                        .peek_ty(object)
                        .is_some_and(|t| matches!(self.cx.ty.kind(t), TyKind::Array(_)));
                let used = match op {
                    Some(_) => Use::Operand,
                    None => Use::Stored { into_any: false },
                };
                !array
                    || !self.reads_only(object)
                    || self.runs_code(index, Use::Operand)
                    || self.runs_code(value, used)
            }
            _ if is_simple(e) => {
                let h = self.peeked(e);
                let quiet = match used {
                    Use::Stored { into_any } => into_any || self.cx.dynamic(h.ty).is_none(),
                    Use::Operand => self.is_primitive(h.ty),
                };
                !quiet || self.code_in(&h)
            }
            _ => true,
        }
    }

    /// Does reading `e` (a path) run nothing: variables and fields, no accessor?
    fn reads_only(&mut self, e: &ast::Expr) -> bool {
        let h = self.peeked(e);
        !self.code_in(&h)
    }

    /// `e`, a pure value, checked an extra time to look at.
    pub(super) fn peeked(&mut self, e: &ast::Expr) -> hir::Expr {
        let mark = self.cx.diags.len();
        let h = self.expr(e, None, Want::Borrow);
        self.cx.diags.truncate(mark);
        h
    }

    /// May evaluating the checked `index` put another array in the place `base` of `base[index]`:
    /// does it run code of the program's, or assign an object somewhere itself (`xs[(xs = ys, 0)]`)?
    pub(super) fn may_replace_array(&mut self, index: &hir::Expr, base: &hir::Expr) -> bool {
        if self.const_local(base) {
            return false;
        }
        let mut assigns = false;
        visit_ref::exprs_in(index, &mut |e| {
            if let H::Assign { place, .. } = &e.kind {
                assigns |= !self.is_primitive(place.ty);
            }
        });
        assigns || self.code_in(index)
    }

    /// May the checked `h` (a variable, member, element or literal, or an operator on such) run
    /// code of the program's? A call may, but one of std's or the compiler's on values that
    /// hold none (`xs.length`, an element of a typed array); and any read of an object where a
    /// proxy may be one.
    fn code_in(&mut self, h: &hir::Expr) -> bool {
        let proxies = self.program_makes_proxies();
        let (mut calls, mut runs): (Vec<Vec<TyId>>, bool) = (vec![], false);
        visit_ref::exprs_in(h, &mut |e| match &e.kind {
            H::Call { callee, args } => match callee {
                Callee::Intrinsic(Intrinsic::ArrayLen | Intrinsic::StrLen) => {}
                Callee::Intrinsic(i) if crate::effects::runs_user_code(*i) => runs = true,
                Callee::Intrinsic(_) => calls.push(args.iter().map(|a| a.ty).collect()),
                Callee::Def(d, _) if crate::any_iface_sites::std_def(self.cx, *d) => {
                    calls.push(args.iter().map(|a| a.ty).collect())
                }
                _ => runs = true,
            },
            H::Field { .. } | H::Index { .. } => runs |= proxies,
            H::Await(_) | H::New { .. } | H::Closure(_) | H::Throw(_) => runs = true,
            _ => {}
        });
        runs || calls.into_iter().flatten().any(|t| !self.holds_no_code(t))
    }

    /// Is the object that `target` is a member of held in a variable, in fields or in records, so
    /// that only a proxy's trap may run as it is read? A getter may give another object each time, whose
    /// member is not what was written.
    pub(super) fn held_in_fields(&mut self, target: &ast::Expr) -> bool {
        let (ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. }) =
            &strip_parens(target).kind
        else {
            return false;
        };
        let h = self.peeked(object);
        let mut fields = true;
        visit_ref::exprs_in(&h, &mut |e| {
            fields &= match &e.kind {
                H::Call { callee, .. } => match callee {
                    Callee::Intrinsic(_) => true,
                    // std's read of a record's entry; the path has no call of the program's.
                    Callee::Def(d, _) => {
                        let module = self.cx.try_fn(*d).map(|f| f.module);
                        module.is_some_and(|m| self.cx.scopes[m].is_std)
                    }
                    _ => false,
                },
                H::Await(_) | H::New { .. } | H::Closure(_) => false,
                _ => true,
            }
        });
        fields
    }

    /// Is a value of type `t` one std's code can use without running the program's: a primitive,
    /// or an object of a class of std's (a record may have accessors)?
    fn holds_no_code(&mut self, t: TyId) -> bool {
        if self.is_primitive(t) {
            return true;
        }
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, args) => {
                args.is_empty()
                    && self.cx.enum_info(*d).is_none()
                    && crate::any_iface_sites::std_def(self.cx, *d)
            }
            _ => false,
        }
    }

    /// Is every value of `t` a primitive of JavaScript's (or a nothing)?
    pub(super) fn is_primitive(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Symbol
            | TyKind::Literal(_)
            | TyKind::Error => true,
            TyKind::Option(p, _) => self.is_primitive(*p),
            TyKind::Adt(d, _) => self.cx.enum_info(*d).is_some_and(|e| {
                (e.variants.iter()).all(|v| v.payload.iter().all(|&p| self.is_primitive(p)))
            }),
            _ => false,
        }
    }

    /// Is `callee` a function of JavaScript's `Math` (`Math.abs`), not of a name of the program's?
    fn is_math_fn(&mut self, callee: &ast::Expr) -> bool {
        let ast::ExprKind::Member { object, .. } = &strip_parens(callee).kind else {
            return false;
        };
        let ast::ExprKind::Ident(m) = &object.kind else {
            return false;
        };
        if crate::global_this::global_spelling(&m.name) != "Math" || self.is_local_name(&m.name) {
            return false;
        }
        let item = self.cx.lookup_item_at(self.module, "Math", m.span);
        let math = self.cx.prelude_adt("Math");
        math.is_some_and(|m| matches!(item, Some(crate::ctx::Item::Def(d)) if d == m))
    }

    /// Does path `e` name the same object whatever runs: `this`, or a `const`?
    fn never_replaced(&mut self, e: &ast::Expr) -> bool {
        let e = strip_parens(e);
        if !matches!(e.kind, ast::ExprKind::Ident(_)) {
            return matches!(e.kind, ast::ExprKind::This);
        }
        let h = self.peeked(e);
        match h.kind {
            H::Global(d) => self.cx.global(d).is_some_and(|g| !g.mutable),
            _ => self.const_local(&h),
        }
    }
}

/// Is `e` made of names, literals, members, elements and operators only, in parentheses or not:
/// something that can be checked an extra time to see what it runs?
fn is_simple(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(_) | ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Paren(inner) => is_simple(inner),
        ast::ExprKind::Unary { expr, .. } => is_simple(expr),
        ast::ExprKind::Binary { lhs, rhs, .. } => is_simple(lhs) && is_simple(rhs),
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => is_simple(object),
        ast::ExprKind::Index {
            object,
            index,
            more,
            optional: false,
        } => is_simple(object) && is_simple(index) && more.iter().all(is_simple),
        _ => false,
    }
}
