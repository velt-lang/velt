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
        if held_array(cx, entry) {
            cx.error(unless.with_note(
                "TypeScript allows this; Velt doesn't because an array becomes one of another element type only where nothing else holds it (a write through one would not show in the other), which can't be told of a method that may be overridden: declare the wider result `readonly`",
            ));
            continue;
        }
        let before = cx.diags.len();
        // At the method's name, where the signature is wrong or a conversion is refused.
        let at = unless.labels.first().map(|l| l.span);
        let converts = convert(cx, entry, at);
        // What a conversion reports of itself speaks of the entry's call: the signature is wrong.
        if !converts || cx.diags[before..].iter().any(|d| d.is_error()) {
            cx.diags.truncate(before);
            cx.error(unless);
        }
    }
}

/// Does entry `def` return the array another entry gives (the class's slot's, or that of a slot
/// it overrides) as one of another element type? Of a method called by name, whether it returns
/// an array that is held elsewhere is known (`crate::fresh_returns`).
fn held_array(cx: &Ctx, def: hir::DefId) -> bool {
    let want = cx.fn_info(def).ret;
    let mutable = |t| matches!(cx.ty.kind(t), TyKind::Array(_)) && !cx.ty.is_readonly_array(t);
    let Some(Def::Fn(f)) = &cx.defs[def.0 as usize] else {
        return false;
    };
    let Some(S::Return(Some(value))) = f.body.block.stmts.last().map(|s| &s.kind) else {
        return false;
    };
    let ExprKind::Call { callee, .. } = &value.kind else {
        return false;
    };
    let entry = matches!(callee, hir::Callee::Def(d, _) if !cx.fn_info(*d).source.is_some());
    entry && mutable(want) && mutable(value.ty)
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
    // The implementing method may give an array it keeps: a read-only one of another element type
    // is a view of it, as of a variable's (`readonly_array_cast`), so it is read from one.
    let mut lets = vec![];
    let value = match g.reads_array_as(value.ty, want) {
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
    /// `to` is of?
    fn reads_array_as(&self, from: TyId, to: TyId) -> bool {
        let ty = &self.cx.ty;
        let (from, to) = (ty.core(from).unwrap_or(from), ty.core(to).unwrap_or(to));
        ty.is_readonly_array(to)
            && matches!(ty.kind(from), TyKind::Array(_))
            && ty.array_elem(from) != ty.array_elem(to)
    }
}
