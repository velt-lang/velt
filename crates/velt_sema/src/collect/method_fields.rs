//! Fields in the place of a base class's method: `step = () => 7` over `step()`, abstract or not,
//! `toString = () => "…"` in an error class. In JavaScript the instance has the field, and calls
//! through the base class call it. So the class gets a method calling the function the field holds,
//! which fills the method's vtable slot. While the field holds nothing (the base class's
//! constructor runs before it is set), the base class's method is the one called.
//!
//! The method gives what the base class's gives. Where that is taken from its body (`ret_infer`), it is
//! made to give what the field's function gives, and put right once the other is known ([`given`]).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::abstracts::inherited;
use super::fill_defaults::{same_literal, written_default};
use super::forwarders::{synth_method, Host, Target};
use super::lookup::Found;
use super::ret_infer;
use crate::body::expr::converted_results::ConvertedResult;
use crate::ctx::Ctx;
use crate::defs::{RetCheck, RetSource, RetWant, ThrowSrc};
use crate::hir::{
    self, Callee, Def, DefId, ExprKind as H, Intrinsic, LocalId, StmtKind as S, TyId, TyKind,
    UseMode,
};

/// The method or getter with a body that class `d` of the program inherits and declares its own
/// field `index`, named `key`, in the place of.
fn replaced(cx: &Ctx, d: DefId, index: usize, key: &str) -> Option<DefId> {
    let own = index >= cx.adt(d)?.own_fields_start;
    // A `#x` is each class's own: no base class's stands in its place.
    let private = key.starts_with(ast::PRIVATE_NAME_PREFIX);
    if !own || private || cx.declared_in_std(d) || crate::decorators::own::marks(cx, d, key) {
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

/// Reports the fields of class `d` in the place of a generic method, which has no vtable slot for
/// them to fill. (One in the place of an accessor, which TypeScript refuses (TS2610), is taken: the
/// object has the field, as in JavaScript.)
pub(super) fn check(cx: &mut Ctx, d: DefId) {
    let Some(a) = cx.adt(d) else { return };
    let fields: Vec<(usize, String, Span)> = (a.fields.iter().enumerate())
        .skip(a.own_fields_start)
        .map(|(i, f)| (i, f.name.clone(), f.span))
        .collect();
    for (i, name, span) in fields {
        let method = replaced(cx, d, i, &name).filter(|m| !cx.fn_info(*m).is_getter);
        if method.is_some_and(|m| generic(cx, m)) {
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
    let pending = ret_infer::is_pending(cx, base.def());
    let ret = match (cx.ty.kind(fn_ty), pending) {
        (TyKind::FnPtr { ret, .. }, true) => *ret,
        _ => cx.subst(ret, &args),
    };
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
    let (true, Some(rejects)) = (cx.same_tys(&takes, &given), rejects(cx, gives, ret)) else {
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
    let field = (index, fn_ty, takes.len());
    gives_as(
        cx,
        def,
        field,
        (!is_abstract).then(|| (base.def(), args.clone())),
        ret,
    );
    if !is_abstract {
        let src = ThrowSrc::Call(base.def(), args.clone(), span);
        cx.fn_info_mut(def).throw_srcs.push(src);
    }
    if let Some(e) = rejects {
        match e == cx.ty.never {
            true => cx.promise_forwarders.push((def, gives)),
            false => super::forwarders::await_forwarded(cx, def, gives, e, span),
        }
    } else if !same && ret != cx.ty.unit {
        cx.converted_results.push(ConvertedResult {
            entry: def,
            method: def,
            site: None,
            unless,
        });
    }
    if pending {
        cx.fn_info_mut(def).ret_source = RetSource::Base(base.def(), args.clone());
        cx.ret_checks.push(RetCheck {
            def,
            args: vec![],
            want: RetWant::Field(index, base.def(), args),
            span,
            message: String::new(),
        });
    }
    Some(def)
}

/// What the promise of a field's function, which gives `gives`, rejects with, if it gives one (`Some(None)`:
/// it doesn't), in the place of a method that gives `ret`; `None` where it doesn't fit. A promise may
/// reject with other errors than the method's; one of another value would convert only as a call's
/// result does.
fn rejects(cx: &mut Ctx, gives: TyId, ret: TyId) -> Option<Option<TyId>> {
    match (cx.ty.promise_payload(gives), cx.ty.promise_payload(ret)) {
        (Some(g), Some(r)) => cx.same_ty(g, r).then(|| cx.ty.promise_error(gives)),
        (None, _) => Some(None),
        (Some(_), None) => (ret == cx.ty.unit).then_some(None),
    }
}

/// Method `def`, made for field `index` in the place of method `base` (of a class with these arguments)
/// before the result of that one was known, which is `ret`.
pub(super) fn given(
    cx: &mut Ctx,
    def: DefId,
    (index, base, args): (usize, DefId, &[TyId]),
    ret: TyId,
    span: Span,
) {
    let owner = cx.fn_info(def).owner.and_then(|d| cx.adt(d));
    let Some(f) = owner.and_then(|a| a.fields.get(index)) else {
        return;
    };
    let (fn_ty, name) = (f.ty, f.name.clone());
    let TyKind::FnPtr {
        params, ret: gives, ..
    } = cx.ty.kind(fn_ty).clone()
    else {
        return;
    };
    cx.fn_info_mut(def).ret_source = RetSource::Known;
    if cx.same_ty(gives, ret) || cx.ty.has_error(ret) {
        return;
    }
    let wants: Vec<TyId> = cx.fn_info(def).params.iter().map(|p| p.ty).collect();
    let unless = mismatch(cx, (&name, span), fn_ty, (&wants, ret), false);
    match rejects(cx, gives, ret) {
        None => return cx.error(unless),
        // (The same value, whatever it rejects with: that is in its type already.)
        Some(Some(_)) => return,
        Some(None) => {}
    }
    let field = (index, fn_ty, params.len());
    gives_as(cx, def, field, Some((base, args.to_vec())), ret);
    if ret != cx.ty.unit {
        cx.converted_results.push(ConvertedResult {
            entry: def,
            method: def,
            site: None,
            unless,
        });
        // (The other entries have their conversion since before the bodies were checked.)
        crate::body::expr::converted_results::build(cx, def.0);
    }
}

/// Makes the synthesized method `def`, whose last statement calls the function in field `index` (of type
/// `fn_ty`, which takes `takes` parameters), give `ret`, and call `base` while the field is unset.
fn gives_as(
    cx: &mut Ctx,
    def: DefId,
    (index, fn_ty, takes): (usize, TyId, usize),
    base: Option<(DefId, Vec<TyId>)>,
    ret: TyId,
) {
    let unit = cx.ty.unit;
    let Some(Def::Fn(body)) = &mut cx.defs[def.0 as usize] else {
        panic!("ICE: a synthesized method has a body");
    };
    body.ret = ret;
    let (self_ty, span) = (body.self_ty, body.span);
    let stmts = &mut body.body.block.stmts;
    let last = stmts
        .pop()
        .expect("ICE: a synthesized method returns its call");
    let (S::Return(Some(mut call)) | S::Expr(mut call)) = last.kind else {
        panic!("ICE: a synthesized method returns its call");
    };
    if let H::Call { args, .. } = &mut call.kind {
        args.truncate(takes);
    }
    let kind = match ret == unit {
        true => S::Expr(call),
        false => S::Return(Some(call)),
    };
    let call = hir::Stmt { kind, span };
    let self_ty = self_ty.expect("ICE: a method has a this");
    let unset = base.map(|b| base_call(cx, self_ty, (index, fn_ty), b, def, ret, span));
    if let Some(Def::Fn(body)) = &mut cx.defs[def.0 as usize] {
        body.body.block.stmts = unset.into_iter().chain([call]).collect();
    }
    cx.fn_info_mut(def).ret = ret;
}

/// `if (<field unset>) return base(this, …)`, the first statement of method `def`.
fn base_call(
    cx: &mut Ctx,
    self_ty: TyId,
    (index, fn_ty): (usize, TyId),
    base: (DefId, Vec<TyId>),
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
    let callee = Callee::Def(base.0, base.1);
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
