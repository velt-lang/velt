//! The results of implementing and overriding methods that convert to those of the interface's or
//! base class's methods as a call's result converts where it is used (#5885): `number` for
//! `number | string`, `"a" | "b"` for `string`, `{ a: number; b: string }` for `{ a: number }`,
//! anything for `unknown`. Collection makes the entry (`collect::covariant`), a method that
//! returns the call of the implementing one, and compares only what it can tell without the
//! checker; the conversion is the checker's own, made here.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::converted_params::take_from;
use super::setters::synth;
use crate::body::{FnCx, Frame, Want};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{self, Def, ExprKind, StmtKind as S, TyId, TyKind, UseMode};
use crate::resolve::TyEnv;

/// An entry whose result converts to its own type, as the call of `method` it returns would, and
/// the error if it doesn't.
#[derive(Clone)]
pub(crate) struct ConvertedResult {
    pub entry: hir::DefId,
    pub method: hir::DefId,
    /// Where the entry's type is written: a promise in it takes the errors of `method`'s.
    pub site: Option<Span>,
    pub unless: Diagnostic,
}

/// Converts the results of the entries that wait for it (`Ctx::converted_results`), or reports
/// the signature that doesn't fit; of the entries from definition `from` on, the others still wait.
pub(crate) fn build(cx: &mut Ctx, from: u32) {
    for r in take_from(&mut cx.converted_results, from, |r| r.entry) {
        let ConvertedResult {
            entry,
            method,
            site,
            unless,
        } = r;
        let (before, checks) = (cx.diags.len(), cx.fresh_checks.len());
        // At the method's name, where the signature is wrong or a conversion is refused.
        let at = unless.labels.first().map(|l| l.span);
        let converts = convert(cx, (entry, method), site, at);
        // What a conversion reports of itself speaks of the entry's call: the signature is wrong.
        if !converts || cx.diags[before..].iter().any(|d| d.is_error()) {
            cx.diags.truncate(before);
            cx.error(unless);
            continue;
        }
        if let Some(to) = held(cx, checks) {
            cx.fresh_checks.truncate(checks);
            let d = unless.with_note(
                "TypeScript allows this; Velt doesn't because it makes an array or a tuple one of other element types only where nothing else holds it (a write through one would not show in the other), and a field holds it, as a method that may be overridden may",
            );
            cx.error(match cx.ty.array_elem(to) {
                Some(_) => d.with_note("declare the wider array `readonly`"),
                None => d,
            });
        }
    }
}

/// The type of a value converted since check number `since` which only a new value converts to,
/// when what gives the value is another entry (the class's slot's, or that of a slot it
/// overrides) or a field's getter. Of a method called by name, whether it returns a value that
/// is held elsewhere is known (`crate::fresh_returns`).
fn held(cx: &Ctx, since: usize) -> Option<TyId> {
    let entry = |d: &hir::DefId| cx.try_fn(*d).is_some_and(|f| !f.source.is_some());
    let mut checks = cx.fresh_checks[since..].iter();
    checks.find(|c| c.callees.iter().any(entry)).map(|c| c.to)
}

/// Converts what entry `def` returns to its result type; false when it doesn't convert.
fn convert(
    cx: &mut Ctx,
    (def, method): (hir::DefId, hir::DefId),
    site: Option<Span>,
    at: Option<Span>,
) -> bool {
    let want = cx.fn_info(def).ret;
    let given = cx.fn_info(method).ret;
    if cx.ty.promise_payload(given).is_some() {
        return convert_promise(cx, (def, method), (want, site), at);
    }
    in_entry(cx, def, |g, stmts| {
        // A method that returns something for one that returns nothing: as it is.
        let Some(hir::Stmt {
            kind: S::Return(result @ Some(_)),
            ..
        }) = stmts.last_mut()
        else {
            return true;
        };
        let mut value = result.take().expect("ICE: just matched");
        value.span = at.unwrap_or(value.span);
        // The implementing method may give an array or a record it keeps: a read-only array of
        // another element type is a view of it, as of a variable's (`readonly_array_cast`), and a
        // record of another value type is copied or viewed as one (`widen_record_copy`), so it is
        // read from one.
        let mut lets = vec![];
        if g.reads_kept_as(value.ty, want) {
            let (ty, span) = (value.ty, value.span);
            let l = g.let_temp("<result>", value, false, &mut lets);
            value = g.mk(ExprKind::Local(l, UseMode::Move), ty, span);
        }
        let (value, converts) = match g.try_coerce(value, want) {
            Ok(v) => (v, true),
            Err(v) => (v, false),
        };
        *result = Some(value);
        stmts.splice(stmts.len() - 1..stmts.len() - 1, lets);
        converts
    })
}

/// The same where `method` gives a promise: its call is checked as one in a body, `this.m(p…)`,
/// for what the promise rejects with. For a method that returns nothing it is only started, as
/// an async function given for a `() => void` is.
fn convert_promise(
    cx: &mut Ctx,
    (def, method): (hir::DefId, hir::DefId),
    (want, site): (TyId, Option<Span>),
    at: Option<Span>,
) -> bool {
    let name = cx.fn_info(method).name.clone();
    let name = name.rsplit('.').next().unwrap_or_default().to_string();
    // The checked call says what is thrown, which for an async method is nothing.
    cx.fn_info_mut(def).throw_srcs = vec![];
    in_entry(cx, def, |g, stmts| {
        let last = stmts
            .pop()
            .expect("ICE: a synthesized method returns its call");
        let (S::Return(Some(old)) | S::Expr(old)) = &last.kind else {
            panic!("ICE: a synthesized method returns its call");
        };
        let span = at.unwrap_or(last.span);
        let ExprKind::Call { args, .. } = &old.kind else {
            panic!("ICE: a synthesized method returns its call");
        };
        let ident = |name: String| ast::Ident { name, span };
        g.push_scope();
        let this = "this".to_string();
        g.innermost_scope().names.insert(this, hir::LocalId(0));
        let mut passed = vec![];
        for (i, a) in args.iter().enumerate().skip(1) {
            let ExprKind::Local(l, _) = a.kind else {
                panic!("ICE: a synthesized method passes its parameters on");
            };
            let p = format!("<p{i}>");
            g.innermost_scope().names.insert(p.clone(), l);
            passed.push(synth(ast::ExprKind::Ident(ident(p)), span));
        }
        let member = ast::ExprKind::Member {
            object: Box::new(synth(ast::ExprKind::This, span)),
            prop: ident(name),
            optional: false,
        };
        let call = ast::ExprKind::Call {
            callee: Box::new(synth(member, span)),
            type_args: vec![],
            args: passed,
            optional: false,
        };
        let value = g.expr(&synth(call, span), None, Want::Move);
        g.pop_scope();
        let (kind, converts) = if want == g.cx.ty.unit {
            let mut lets = vec![];
            g.let_temp("<result>", value, false, &mut lets);
            (lets.remove(0).kind, true)
        } else {
            let outer = g.set_target(site);
            let value = g.try_coerce(value, want);
            g.set_target(outer);
            match value {
                Ok(v) => (S::Return(Some(v)), true),
                Err(v) => (S::Return(Some(v)), false),
            }
        };
        stmts.push(hir::Stmt { kind, span });
        converts
    })
}

/// Runs `f` as the check of synthesized method `def`'s body, on its statements.
pub(super) fn in_entry<R>(
    cx: &mut Ctx,
    def: hir::DefId,
    f: impl FnOnce(&mut FnCx, &mut Vec<hir::Stmt>) -> R,
) -> R {
    let info = cx.fn_info(def);
    let (module, owner, name) = (info.module, info.owner, info.name.clone());
    let (names, want) = (info.generics.names.clone(), info.ret);
    let (kinds, mut srcs) = (info.local_kinds.clone(), info.throw_srcs.clone());
    let Some(Def::Fn(body)) = &mut cx.defs[def.0 as usize] else {
        panic!("ICE: a synthesized method has a body");
    };
    let mut stmts = std::mem::take(&mut body.body.block.stmts);
    let locals = std::mem::take(&mut body.body.locals);
    let env = TyEnv::new(module, &names);
    let mut g = FnCx::new(cx, module, env, Frame::new(FnKind::Method, Some(want)));
    g.fn_name = name;
    g.owner = owner;
    g.body_def = Some(def);
    g.f.locals = locals;
    g.f.kinds = kinds;
    g.cx.checking.push(def);
    let out = f(&mut g, &mut stmts);
    g.cx.checking.pop();
    let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Method, None));
    drop(g);
    if let Some(Def::Fn(body)) = &mut cx.defs[def.0 as usize] {
        body.body.locals = frame.locals;
        body.body.block.stmts = stmts;
    }
    srcs.extend(frame.uncaught);
    let info = cx.fn_info_mut(def);
    info.local_kinds = frame.kinds;
    info.throw_srcs = srcs;
    out
}

impl FnCx<'_, '_> {
    /// Is `from` an array (or one or nothing) of another element type than the read-only array
    /// `to` is of, or a record of another value type than the record `to`?
    fn reads_kept_as(&self, from: TyId, to: TyId) -> bool {
        let ty = &self.cx.ty;
        let (from, to) = (ty.core(from).unwrap_or(from), ty.core(to).unwrap_or(to));
        if let (Some(f), Some(t)) = (self.record_args(from), self.record_args(to)) {
            return f != t;
        }
        ty.is_readonly_array(to)
            && matches!(ty.kind(from), TyKind::Array(_))
            && ty.array_elem(from) != ty.array_elem(to)
    }
}
