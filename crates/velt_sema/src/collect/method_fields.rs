//! Fields in the place of a base class's method: `step = () => 7` over `step()`, abstract or not,
//! `toString = () => "…"` in an error class. In JavaScript the instance has the field, and calls
//! through the base class call it. So the class gets a method calling the function the field holds,
//! which fills the method's vtable slot. While the field holds nothing (the base class's
//! constructor runs before it is set), the base class's method is the one called.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::abstracts::inherited;
use super::fill_defaults::{same_literal, written_default};
use super::forwarders::{synth_method, Host, Target};
use super::lookup::Found;
use crate::body::expr::converted_results::ConvertedResult;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{
    self, Callee, Def, DefId, ExprKind as H, Intrinsic, LocalId, StmtKind as S, TyId, TyKind,
    UseMode,
};

/// The method or getter with a body that class `d` of the program inherits and declares its own
/// field `index`, named `key`, in the place of.
fn replaced(cx: &Ctx, d: DefId, index: usize, key: &str) -> Option<DefId> {
    let own = index >= cx.adt(d)?.own_fields_start;
    if !own || cx.declared_in_std(d) || crate::decorators::own::marks(cx, d, key) {
        return None;
    }
    inherited(cx, d, key).filter(|m| !cx.abstract_methods.contains(m))
}

/// Does field `index` of class `d` take the place of method `key`, which a vtable slot calls?
pub(super) fn replaces(cx: &Ctx, d: DefId, index: usize, key: &str) -> bool {
    replaced(cx, d, index, key).is_some_and(|m| {
        let f = cx.fn_info(m);
        !f.is_getter && !key.starts_with("set ") && !generic(cx, m)
    })
}

/// Has method `m` type parameters of its own, besides its class's?
fn generic(cx: &Ctx, m: DefId) -> bool {
    let f = cx.fn_info(m);
    let class = f
        .owner
        .and_then(|o| cx.adt(o))
        .map_or(0, |a| a.generics.len());
    f.generics.len() > class
}

/// Reports the fields of class `d` in the place of a member they can't stand for: an accessor
/// (TypeScript's TS2610), and a generic method, which has no vtable slot.
pub(super) fn check(cx: &mut Ctx, d: DefId) {
    let Some(a) = cx.adt(d) else { return };
    let fields: Vec<(usize, String, Span)> = (a.fields.iter().enumerate())
        .skip(a.own_fields_start)
        .map(|(i, f)| (i, f.name.clone(), f.span))
        .collect();
    for (i, name, span) in fields {
        let member = [name.clone(), format!("set {name}")]
            .iter()
            .find_map(|key| replaced(cx, d, i, key).map(|m| (m, key.starts_with("set "))));
        let Some((m, setter)) = member else { continue };
        let info = cx.fn_info(m);
        let accessor = info.is_getter || setter;
        let std = info.owner.is_some_and(|o| cx.declared_in_std(o));
        if accessor && !std {
            cx.error(
                Diagnostic::error(
                    format!("field `{name}` takes the place of an accessor of the base class (TypeScript's TS2610)"),
                    span,
                )
                .with_note(format!("declare it as the base class does: `get {name}() {{ … }}`")),
            );
        } else if !accessor && generic(cx, m) {
            cx.error(
                Diagnostic::error(
                    format!("a field can't take the place of the generic method `{name}` yet"),
                    span,
                )
                .with_note("declare a method in its place, with `override`"),
            );
        }
    }
}

/// The method that calls the function in field `index` of class `d` (self type `self_ty`) in the
/// place of method `base`, which it takes the parameters and the result of. The function may take
/// fewer parameters, and give a result that converts to the method's, or one the method, which
/// gives nothing, leaves out. `None`, reported, when its type doesn't fit.
pub(super) fn method(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    base: &Found,
) -> Option<DefId> {
    let is_abstract = cx.abstract_methods.contains(&base.def());
    let f = &cx.adt(d)?.fields[index];
    let (fn_ty, name, span) = (f.ty, f.name.clone(), f.span);
    let args = base.owner_args();
    let info = cx.fn_info(base.def());
    let (mut params, ret) = (info.params.clone(), info.ret);
    for p in &mut params {
        p.ty = cx.subst(p.ty, &args);
    }
    let ret = cx.subst(ret, &args);
    let wants: Vec<TyId> = params.iter().map(|p| p.ty).collect();
    let unless = mismatch(cx, (&name, span), fn_ty, (&wants, ret), is_abstract);
    let TyKind::FnPtr {
        params: takes,
        ret: gives,
        ..
    } = cx.ty.kind(fn_ty).clone()
    else {
        cx.error(unless);
        return None;
    };
    let given: Vec<TyId> = params.iter().take(takes.len()).map(|p| p.ty).collect();
    let same = cx.same_ty(gives, ret);
    // A promise may reject with other errors than the method's; one of another value would convert
    // only as a call's result does.
    let promise = match (cx.ty.promise_payload(gives), cx.ty.promise_payload(ret)) {
        (Some(g), Some(r)) => cx.same_ty(g, r).then(|| cx.ty.promise_error(gives)),
        (None, _) => Some(None),
        (Some(_), None) => (ret == cx.ty.unit).then_some(None),
    };
    let (true, Some(rejects)) = (cx.same_tys(&takes, &given), promise) else {
        cx.error(unless);
        return None;
    };
    if let Some(p) = other_default(cx, d, &name, base.def(), takes.len()) {
        let msg = format!(
            "a field in the place of `{name}`, which gives `{p}` a default, is not supported yet"
        );
        cx.error(
            Diagnostic::error(msg, span)
                .with_note("the function in the field gets `undefined` there in JavaScript, not that default")
                .with_note(format!("declare a method in its place: `override {name}(…) {{ … }}`")),
        );
        return None;
    }
    let host = Host::adt(cx, d);
    let name = format!("{}.{name}", cx.adt(d)?.qual_name);
    let target = Target::Field {
        index: index as u32,
        fn_ty,
        this: None,
    };
    let result = if same { ret } else { gives };
    let def = synth_method(cx, &host, self_ty, name, params, result, false, target);
    let unset =
        (!is_abstract).then(|| base_call(cx, self_ty, (index, fn_ty), base, def, ret, span));
    let unit = cx.ty.unit;
    let Some(Def::Fn(body)) = &mut cx.defs[def.0 as usize] else {
        panic!("ICE: a synthesized method has a body");
    };
    body.ret = ret;
    let stmts = &mut body.body.block.stmts;
    let last = stmts
        .pop()
        .expect("ICE: a synthesized method returns its call");
    let (S::Return(Some(mut call)) | S::Expr(mut call)) = last.kind else {
        panic!("ICE: a synthesized method returns its call");
    };
    if let H::Call { args, .. } = &mut call.kind {
        args.truncate(takes.len());
    }
    stmts.extend(unset);
    let kind = match ret == unit {
        true => S::Expr(call),
        false => S::Return(Some(call)),
    };
    stmts.push(hir::Stmt { kind, span });
    cx.fn_info_mut(def).ret = ret;
    if !is_abstract {
        let src = ThrowSrc::Call(base.def(), args, span);
        cx.fn_info_mut(def).throw_srcs.push(src);
    }
    if let Some(e) = rejects {
        match e == cx.ty.never {
            true => cx.promise_forwarders.push((def, gives)),
            false => super::forwarders::await_forwarded(cx, def, gives, e, span),
        }
    } else if !same && ret != unit {
        cx.converted_results.push(ConvertedResult {
            entry: def,
            method: def,
            site: None,
            unless,
        });
    }
    Some(def)
}

/// `if (<field unset>) return base(this, …)`, the first statement of method `def`.
fn base_call(
    cx: &mut Ctx,
    self_ty: TyId,
    (index, fn_ty): (usize, TyId),
    base: &Found,
    def: DefId,
    ret: TyId,
    span: Span,
) -> hir::Stmt {
    let mk = |kind, ty| hir::Expr { kind, ty, span };
    let this = || mk(H::Local(LocalId(0), UseMode::Borrow), self_ty);
    let field = mk(
        H::Field {
            base: Box::new(this()),
            index: index as u32,
            mode: UseMode::Borrow,
        },
        fn_ty,
    );
    let mut args = vec![this()];
    for (i, p) in cx.fn_info(def).params.clone().iter().enumerate() {
        let mode = match cx.is_copy(p.ty) {
            true => UseMode::Copy,
            false => UseMode::Borrow,
        };
        let p = mk(H::Local(LocalId(i as u32 + 1), mode), p.ty);
        args.push(crate::body::never_params::forwarded(cx, p));
    }
    let callee = Callee::Def(base.def(), base.owner_args());
    let call = mk(H::Call { callee, args }, ret);
    let unit = cx.ty.unit;
    let stmt = |kind| hir::Stmt { kind, span };
    let stmts = match ret == unit {
        true => vec![stmt(S::Expr(call)), stmt(S::Return(None))],
        false => vec![stmt(S::Return(Some(call)))],
    };
    let unset = H::Call {
        callee: Callee::Intrinsic(Intrinsic::FieldUnset),
        args: vec![field],
    };
    let block = |stmts| {
        let b = hir::Block {
            stmts,
            value: None,
            span,
        };
        Box::new(mk(H::Block(b), unit))
    };
    stmt(S::Expr(mk(
        H::If {
            cond: Box::new(mk(unset, cx.ty.bool_)),
            then: block(stmts),
            els: block(vec![]),
        },
        unit,
    )))
}

/// The error for field `name` of function type `fn_ty` in the place of a method taking `params`
/// and giving `ret`: TypeScript's where the types can't fit, else that it isn't supported.
fn mismatch(
    cx: &Ctx,
    (name, span): (&str, Span),
    fn_ty: TyId,
    (params, ret): (&[TyId], TyId),
    is_abstract: bool,
) -> Diagnostic {
    let method = match is_abstract {
        true => "abstract method it implements",
        false => "base class's method it takes the place of",
    };
    let scalar = |t: TyId| match cx.ty.kind(cx.ty.promise_payload(t).unwrap_or(t)) {
        TyKind::Int(_) | TyKind::Float(_) => Some(0),
        TyKind::Str => Some(1),
        TyKind::Bool => Some(2),
        _ => None,
    };
    let apart = |a: TyId, b: TyId| matches!((scalar(a), scalar(b)), (Some(a), Some(b)) if a != b);
    let wrong = match cx.ty.kind(fn_ty) {
        TyKind::FnPtr {
            params: p, ret: r, ..
        } => apart(*r, ret) || p.iter().zip(params).any(|(&a, &b)| apart(a, b)),
        _ => true,
    };
    if wrong {
        return Diagnostic::error(
            format!("field `{name}` does not have the type of the {method} (TypeScript's TS2416)"),
            span,
        )
        .with_note(format!(
            "declare its function type, with the method's parameters and result (`{name}: (…) => T = …`)"
        ));
    }
    Diagnostic::error(
        format!("field `{name}` with another type than the {method} is not supported yet"),
        span,
    )
    .with_note(format!(
        "give its function the method's parameter types and result, or declare a method: `override {name}(…) {{ … }}`"
    ))
}

/// The parameter of method `base` whose default a call through the base class would give the
/// function in field `name` of class `d`, which takes `takes` parameters: in JavaScript it gets
/// `undefined`, and its own default if it has one. One that writes the same default is as well.
fn other_default(cx: &Ctx, d: DefId, name: &str, base: DefId, takes: usize) -> Option<String> {
    let decl = cx.adt(d)?.decl.get()?;
    let field = decl
        .fields
        .iter()
        .find(|f| !f.is_static && f.name.name == name);
    let arrow = match field.and_then(|f| f.default.as_ref()).map(|e| &e.kind) {
        Some(ast::ExprKind::Arrow { params, .. }) => &params[..],
        _ => &[],
    };
    (0..takes).find_map(|k| {
        let theirs = written_default(cx, base, k)?;
        let own = arrow.get(k).and_then(|p| p.default.as_ref());
        let same = own.is_some_and(|o| same_literal(o, theirs));
        (!same).then(|| cx.fn_info(base).params[k].name.clone())
    })
}
