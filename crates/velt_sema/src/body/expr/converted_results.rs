//! The results of implementing and overriding methods that convert to those of the interface's or
//! base class's methods as a call's result converts where it is used (#5885): `number` for
//! `number | string`, `"a" | "b"` for `string`, `{ a: number; b: string }` for `{ a: number }`,
//! anything for `unknown`. Collection makes the entry (`collect::covariant`), a method that
//! returns the call of the implementing one, and compares only what it can tell without the
//! checker; the conversion is the checker's own, made here.

use velt_common::Span;

use crate::body::{FnCx, Frame};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{self, Def, ExprKind, StmtKind as S, TyId, TyKind, UseMode};
use crate::resolve::TyEnv;

/// Converts the results of the entries that wait for it (`Ctx::converted_results`), or reports
/// the signature that doesn't fit.
pub(crate) fn build(cx: &mut Ctx) {
    for (entry, unless) in std::mem::take(&mut cx.converted_results) {
        let (before, checks) = (cx.diags.len(), cx.fresh_checks.len());
        // At the method's name, where the signature is wrong or a conversion is refused.
        let at = unless.labels.first().map(|l| l.span);
        let converts = convert(cx, entry, at);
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
fn convert(cx: &mut Ctx, def: hir::DefId, at: Option<Span>) -> bool {
    let info = cx.fn_info(def);
    let (module, owner, name) = (info.module, info.owner, info.name.clone());
    let (names, want) = (info.generics.names.clone(), info.ret);
    let (kinds, mut srcs) = (info.local_kinds.clone(), info.throw_srcs.clone());
    let Some(Def::Fn(f)) = &mut cx.defs[def.0 as usize] else {
        panic!("ICE: a synthesized method has a body");
    };
    let Some(last) = f.body.block.stmts.pop() else {
        panic!("ICE: a synthesized method returns its call");
    };
    let value = match last.kind {
        S::Return(Some(value)) => hir::Expr {
            span: at.unwrap_or(value.span),
            ..value
        },
        // A method that returns something for one that returns nothing: as it is.
        kind => {
            f.body.block.stmts.push(hir::Stmt { kind, ..last });
            return true;
        }
    };
    let locals = std::mem::take(&mut f.body.locals);
    let env = TyEnv::new(module, &names);
    let mut g = FnCx::new(cx, module, env, Frame::new(FnKind::Method, Some(want)));
    g.fn_name = name;
    g.owner = owner;
    g.body_def = Some(def);
    g.f.locals = locals;
    g.f.kinds = kinds;
    g.cx.checking.push(def);
    // The implementing method may give an array or a record it keeps: a read-only array of another
    // element type is a view of it, as of a variable's (`readonly_array_cast`), and a record of
    // another value type is one only where the program can't tell the two apart
    // (`widen_record_copy`), so it is read from one.
    let mut lets = vec![];
    let value = match g.reads_kept_as(value.ty, want) {
        true => {
            let (ty, span) = (value.ty, value.span);
            let l = g.let_temp("<result>", value, false, &mut lets);
            g.mk(ExprKind::Local(l, UseMode::Move), ty, span)
        }
        false => value,
    };
    let (value, converts) = match g.try_coerce(value, want) {
        Ok(v) => (v, true),
        Err(v) => (v, false),
    };
    g.cx.checking.pop();
    let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Method, None));
    drop(g);
    if let Some(Def::Fn(f)) = &mut cx.defs[def.0 as usize] {
        f.body.locals = frame.locals;
        f.body.block.stmts.extend(lets);
        f.body.block.stmts.push(hir::Stmt {
            kind: S::Return(Some(value)),
            span: last.span,
        });
    }
    srcs.extend(frame.uncaught);
    let info = cx.fn_info_mut(def);
    info.local_kinds = frame.kinds;
    info.throw_srcs = srcs;
    converts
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
