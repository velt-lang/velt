//! An operation on a record that may be a view of a proxy, whose traps may throw (#5424): the
//! body throws what the traps throw, as a typed proxy's field read does (`proxy_field_src`) and
//! under the same conditions, so a caller's `catch` takes it as in JavaScript. std's `Record`
//! methods throw nothing. An operation with a string key keeps its method, and velt_vir calls the
//! `Proxy` method at the call (`lower/record_routed.rs`); any other calls the hook of
//! std/lang/hooks/proxy_record.velt that stands for the method and throws. Where the errors
//! don't count (a function type that allows none, a program with no such trap), the method is
//! called as in a program without `Proxy`.

use velt_common::{std_key, Span};
use velt_syntax::ast;

use super::json_errors::Key;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::record_traps::{record_trap_method, record_traps};

/// The traps of `Object.assign` and a spread: the source's reads, and the target's writes.
const COPY_TRAPS: [&str; 5] = [
    "ownKeys",
    "getOwnPropertyDescriptor",
    "get",
    "set",
    "defineProperty",
];

impl FnCx<'_, '_> {
    /// Does an operation at `span` on a record of type `t`, which runs `traps` on a view of a
    /// proxy, count what they throw here (module docs)?
    fn record_errors_count(&mut self, t: TyId, traps: &[&str], span: Span) -> bool {
        self.record_of_strings(t) && self.trap_errors_count(traps, span)
    }

    /// [`record_errors_count`](Self::record_errors_count) of an operation whose value may hold a
    /// proxy whatever its type.
    fn trap_errors_count(&mut self, traps: &[&str], span: Span) -> bool {
        let m = self.module;
        if traps.is_empty()
            || self.cx.fn_sites.seeds.proxy_fields_off
            || self.cx.scopes[m].is_std
            || !self.uses_proxy()
            || self.cx.is_generated_module(m)
        {
            return false;
        }
        if self.f.catch_depth == 0 && (self.f.proxy_kept || self.proxy_fields_off_here()) {
            return false;
        }
        if !self.program_traps(traps) {
            return false;
        }
        self.cx.fn_sites.proxy_fields = true;
        self.proxy_field_spans.insert(span);
        true
    }

    /// A call of `JSON.stringify` (or of a hook that is it) of a value of `targs`' type, outside a
    /// `try` with a `catch` in its function: the body throws what the traps of a proxy in the
    /// value throw, which the writers keep and `JSON.stringify` throws at its end
    /// (std/lang/hooks/json_fault.velt). A `catch` in the function takes that already, with
    /// Node's own errors, which stay faults of the function (`std_hooks::text_faults`).
    pub(super) fn json_trap_src(&mut self, targs: &[TyId], span: Span) {
        let plain = (targs.first()).is_some_and(|&t| {
            use crate::hir::TyKind as K;
            let t = self.cx.ty.core(t).unwrap_or(t);
            matches!(
                self.cx.ty.kind(t),
                K::Str | K::Bool | K::Int(_) | K::Float(_) | K::Literal(_)
            )
        });
        if plain || self.f.catch_depth > 0 {
            return;
        }
        self.json_method_src(targs, span);
        let traps = ["get", "ownKeys", "getOwnPropertyDescriptor"];
        if !self.trap_errors_count(&traps, span) {
            return;
        }
        self.proxy_src_named(std_key!(proxy_get), span);
        self.proxy_src_named(std_key!(proxy_keys), span);
    }

    /// Before a call of `Record`'s method `method`, with a string key or none, on a record of
    /// type `t`: the body throws what the `Proxy` method behind it throws, and what a view's
    /// source refuses.
    pub(super) fn record_trap_src(&mut self, t: TyId, method: &str, key: Key, span: Span) {
        self.view_refusal_src(t, method, span);
        // Of a view of an object with getters: what one throws (velt_vir record_view_caught.rs).
        if method == std_key!(record_get) && self.record_of_strings(t) {
            self.count_getter_read(hir::Intrinsic::AnyGet, &[], key, span);
        }
        if let Some(name) = record_trap_method(method) {
            if self.record_errors_count(t, record_traps(method), span) {
                self.proxy_src_named(name, span);
            }
        }
    }

    /// `obj.method(args)` of a `Record` method that has a hook throwing the traps' errors, where
    /// they count (module docs); `Err(obj)`: another method, or they don't.
    pub(super) fn record_trap_call(
        &mut self,
        obj: hir::Expr,
        method: &str,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if record_trap_method(method).is_some()
            || !self.record_errors_count(obj.ty, record_traps(method), span)
        {
            return Err(obj);
        }
        let obj = self.unview(obj);
        let obj = self.share_if_place(obj);
        Ok(self.with_temp("<record>", obj, span, span, |cx, r| {
            let r = r.clone();
            let call = match (method, args) {
                (std_key!(record_values), []) => {
                    hooks::record_values_proxy(vec![], ty::Record::of(r)).ast(span)
                }
                (std_key!(record_entries), []) => {
                    hooks::record_entries_proxy(vec![], ty::Record::of(r)).ast(span)
                }
                (std_key!(record_own_keys), []) => {
                    hooks::record_own_keys_proxy(vec![], ty::Record::of(r)).ast(span)
                }
                (std_key!(record_own_symbols), []) => {
                    hooks::record_own_symbols_proxy(vec![], ty::Record::of(r)).ast(span)
                }
                (std_key!(record_descriptor), [k]) => {
                    let (r, k) = (ty::Record::of(r), ty::Union::of(k.clone()));
                    hooks::record_descriptor_proxy(vec![], r, k).ast(span)
                }
                (std_key!(record_get_keyed), [k]) => {
                    let (r, k) = (ty::Record::of(r), ty::Union::of(k.clone()));
                    hooks::record_get_key_proxy(vec![], r, k).ast(span)
                }
                (std_key!(record_set_keyed), [k, v]) => {
                    let (r, k) = (ty::Record::of(r), ty::Union::of(k.clone()));
                    hooks::record_set_key_proxy(vec![], r, k, ty::Gen::of(v.clone())).ast(span)
                }
                (std_key!(record_delete) | std_key!(record_delete_keyed), [k]) => {
                    let (r, k) = (ty::Record::of(r), ty::Union::of(k.clone()));
                    hooks::record_delete_key_proxy(vec![], r, k).ast(span)
                }
                (std_key!(record_has_keyed), [k]) => {
                    let (r, k) = (ty::Record::of(r), ty::Union::of(k.clone()));
                    hooks::record_has_key_proxy(vec![], r, k).ast(span)
                }
                (std_key!(record_in_keyed), [k]) => {
                    let (k, r) = (ty::Union::of(k.clone()), ty::Record::of(r));
                    hooks::record_in_key_proxy(vec![], k, r).ast(span)
                }
                _ => panic!("ICE: no hook throws the traps' errors for `{method}`"),
            };
            cx.expr(&call, None, Want::Move)
        }))
    }

    /// [`record_trap_call`](Self::record_trap_call) of a `string | symbol` key `key`, checked, and
    /// the value of a write, checked (`value`) or as written (`rest`). `Err`: the parts, unused.
    #[allow(clippy::result_large_err, clippy::type_complexity)] // the parts go on as they came
    pub(super) fn record_trap_keyed(
        &mut self,
        obj: hir::Expr,
        method: &str,
        key: hir::Expr,
        value: Option<hir::Expr>,
        (rest, span): (&[ast::Expr], Span),
    ) -> Result<hir::Expr, (hir::Expr, hir::Expr, Option<hir::Expr>)> {
        if record_trap_method(method).is_some()
            || !self.record_errors_count(obj.ty, record_traps(method), span)
        {
            return Err((obj, key, value));
        }
        let obj = self.share_if_place(obj);
        let key = self.share_if_place(key);
        Ok(self.with_temp("<record>", obj, span, span, |cx, r| {
            cx.with_temp("<key>", key, span, span, |cx, k| {
                let call = |cx: &mut Self, v: &[ast::Expr]| {
                    let obj = cx.expr(r, None, Want::Borrow);
                    let args: Vec<_> = std::iter::once(k).chain(v).cloned().collect();
                    match cx.record_trap_call(obj, method, &args, span) {
                        Ok(h) => h,
                        Err(_) => panic!("ICE: a keyed record operation counted once only"),
                    }
                };
                match value {
                    Some(v) => cx.with_temp("<value>", v, span, span, |cx, v| {
                        call(cx, std::slice::from_ref(v))
                    }),
                    None => call(cx, rest),
                }
            })
        }))
    }

    /// `e`, a record spread into a literal: read through a proxy's traps first, where their
    /// errors count.
    pub(super) fn record_trap_spread(&mut self, e: &ast::Expr) -> ast::Expr {
        let t = self.trial_type(e);
        if !t.is_some_and(|t| self.record_errors_count(t, &COPY_TRAPS[..3], e.span)) {
            return e.clone();
        }
        hooks::record_spread_proxy(vec![], ty::Record::of(e.clone())).ast(e.span)
    }

    /// [`record_trap_spread`](Self::record_trap_spread) of an `e` that may be `null` or
    /// `undefined`, held in a temporary (onto `stmts`): `e == null ? e : <the record's>`.
    pub(super) fn record_trap_spread_maybe(
        &mut self,
        e: &ast::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> ast::Expr {
        let t = self.trial_type(e);
        if !t.is_some_and(|t| self.record_errors_count(t, &COPY_TRAPS[..3], e.span)) {
            return e.clone();
        }
        let h = self.expr(e, None, Want::Borrow);
        let h = self.share_if_place(h);
        let name = format!("<spread@{}>", e.span.lo);
        self.named_temp(&name, h, stmts);
        let ident = ast::Ident { name, span: e.span };
        let x = synth(ast::ExprKind::Ident(ident), e.span);
        let none = ast::ExprKind::Binary {
            op: ast::BinaryOp::Eq,
            lhs: Box::new(x.clone()),
            rhs: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Null), e.span)),
        };
        let r = ty::Record::of(x.clone());
        let read = hooks::record_spread_proxy(vec![], r).ast(e.span);
        let cond = ast::ExprKind::Cond {
            cond: Box::new(synth(none, e.span)),
            then: Box::new(x),
            els: Box::new(read),
        };
        synth(cond, e.span)
    }

    /// `key in r` of a string `key`, throwing what a proxy's `has` trap throws; `None` where that
    /// doesn't count.
    pub(super) fn record_trap_in(
        &mut self,
        key: &ast::Expr,
        r: &ast::Expr,
        span: Span,
    ) -> Option<ast::Expr> {
        let t = self.trial_type(r)?;
        if !self.record_errors_count(t, &["has"], span) {
            return None;
        }
        let (k, r) = (ty::Union::of(key.clone()), ty::Record::of(r.clone()));
        Some(hooks::record_in_key_proxy(vec![], k, r).ast(span))
    }

    /// `Object.assign(into, from)` of two records, `from` a variable, where a proxy's traps'
    /// errors count; `Err(into)` where they don't.
    pub(super) fn record_trap_assign(
        &mut self,
        into: hir::Expr,
        from: &ast::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.record_errors_count(into.ty, &COPY_TRAPS, span) {
            return Err(into);
        }
        let into = self.share_if_place(into);
        Ok(self.with_temp("<into>", into, span, span, |cx, r| {
            let (r, from) = (ty::Record::of(r.clone()), ty::Record::of(from.clone()));
            hooks::record_assign_proxy(vec![], r, from).check(cx, span)
        }))
    }

    /// The step of a `for...in` loop over the list `keys` of the keys of the record `rec`, of type
    /// `t`, from the one at `i`, throwing the presence test's trap errors: the next `i`, 0 at the
    /// end. `None` where they don't count.
    pub(in crate::body) fn record_trap_step(
        &mut self,
        t: TyId,
        (rec, keys, i): (&ast::Expr, ast::Expr, ast::Expr),
        span: Span,
    ) -> Option<ast::Expr> {
        if !self.record_errors_count(t, &["getOwnPropertyDescriptor"], span) {
            return None;
        }
        let (r, keys) = (ty::Record::of(rec.clone()), ty::OrNull::of(keys));
        Some(hooks::record_key_step_proxy(vec![], r, keys, ty::USize::of(i)).ast(span))
    }
}
