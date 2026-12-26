//! Default parameter values (`f(a: i64, b: i64 = 2)`): checked once per signature, in the
//! declaring module, and inserted at call sites that omit the argument (`args::check_call`).
//! A default of a parameter of a dynamic type (`x: any = "d"`) is the exception: a passed
//! `undefined` takes it too, and the function may be called through an interface, a base class
//! or a function value whose signature does not know it. So the function applies it itself, at
//! the start of its body (`default_prologue`), and its callers pass `undefined` for it. So does a
//! constructor whose defaults must wait for the field initializers (`collect::ctor_defaults`).
//! Interface methods have their own defaults (used for calls through interface values and
//! bounded generics); an inherited interface method takes the defaults of the ancestor that
//! declares it, substituted into the inheriting interface.

use velt_common::Span;
use velt_syntax::ast;

use super::detached_closures::make_apart;
use super::driver::detached;
use super::narrow::Fact;
use super::{LocalKind, Want};
use crate::ctx::Ctx;
use crate::defs::FnSource;
use crate::hir::{DefId, Nothing, TyId};

pub(crate) fn fn_sig_ast<'m>(src: FnSource<'m>) -> &'m ast::FnSig {
    match src {
        FnSource::Decl(f) => &f.sig,
        FnSource::Default(s, _) => s,
    }
}

/// Does function `d` end in a rest parameter (`function f(a: A, ...xs: T[])`)?
pub(crate) fn has_rest(cx: &Ctx, d: DefId) -> bool {
    cx.fn_info(d).rest
}

/// Check the parameter defaults of function `d` (once; later calls return at once).
///
/// A default being checked may load std modules, and with them check the bodies left
/// (`added_bodies::check_added`). A call of `d` there needs its defaults, so they are checked for
/// it once more, with those modules loaded; the check under way then gives the same.
pub(crate) fn param_defaults(cx: &mut Ctx, d: DefId) {
    if !cx.defaults_checked.insert(d) {
        let open = cx.defaults_open.iter().rev().find(|(o, _)| *o == d);
        if open.is_none_or(|(_, adding)| *adding == cx.adding) {
            return;
        }
    }
    let source = cx.fn_info(d).source.get();
    if !source.is_some_and(|s| fn_sig_ast(s).params.iter().any(|p| p.default.is_some())) {
        return;
    }
    cx.defaults_open.push((d, cx.adding));
    let what = super::recheck::once_done::Once::Params(d);
    super::recheck::once_done::check(cx, what, |cx| check_param_defaults(cx, d));
    cx.defaults_open.pop();
}

fn check_param_defaults(cx: &mut Ctx, d: DefId) {
    let f = cx.fn_info(d);
    let Some(src) = f.source.get() else { return };
    let (module, names, name, owner) =
        (f.module, f.generics.names.clone(), f.name.clone(), f.owner);
    let has_body = !f.is_generator;
    let sig = fn_sig_ast(src);
    for (i, p) in sig.params.iter().enumerate() {
        let Some(e) = &p.default else { continue };
        let (ty, at) = (cx.fn_info(d).params[i].ty, cx.fn_info(d).params[i].span);
        // A rest parameter typed by a type parameter has no default: a call always passes the
        // tuple of its arguments (`FnCx::rest_param_tuple`).
        if p.rest && matches!(cx.ty.kind(ty), crate::hir::TyKind::Param(_)) {
            continue;
        }
        let mut h = match p.optional || (has_body && in_callee(cx, e, ty)) {
            true => optional_default(cx, module, &names, e, ty),
            false => check_default(cx, module, &names, (&name, owner, Some(at)), e, ty),
        };
        if !names.is_empty() && holds_closure(&h) {
            let g = GenericDefault {
                module,
                names: names.clone(),
                value: e,
                ty,
                at: h.span,
                args: None,
                inherited: vec![],
            };
            cx.generic_defaults.insert(h.span, g);
        }
        make_apart(cx, &mut h, names.len());
        cx.fn_info_mut(d).params[i].default = Some(h);
    }
}

/// A parameter default of a generic function that holds a closure (`g: (t: T) => string = String`,
/// a named function wrapped for its parameter types). The closure is one of the function's `T`,
/// which a caller doesn't have (lowering finds no code for it), so a call checks the default
/// again as its own, with its type arguments (`FnCx::placed_default`).
#[derive(Clone)]
pub(crate) struct GenericDefault<'m> {
    module: usize,
    names: Vec<String>,
    value: &'m ast::Expr,
    ty: TyId,
    /// The default as its function has it.
    pub(crate) at: Span,
    /// For a constructor a class inherits: the type arguments its declaring class gets, in the
    /// inheriting class's terms (`class C<U> extends B<U[]>`: `[U[]]`).
    pub(crate) args: Option<Vec<TyId>>,
    /// The spans `inherited_default` gave this default, by those arguments.
    inherited: Vec<(Vec<TyId>, Span)>,
}

/// Default `e` of a constructor that a class inherits, whose declaring class gets `args`: a
/// closure's is noted with them, under a span of its own that is in no file.
pub(crate) fn inherited_default(cx: &mut Ctx, e: &mut crate::hir::Expr, args: &[TyId]) {
    let count = cx.generic_defaults.len() as u32;
    let Some(g) = cx.generic_defaults.get_mut(&e.span) else {
        return;
    };
    if let Some((_, at)) = g.inherited.iter().find(|(a, _)| a == args) {
        e.span = *at;
        return;
    }
    let at = Span::new(e.span.file, u32::MAX - count, u32::MAX - count);
    g.inherited.push((args.to_vec(), at));
    let own = GenericDefault {
        args: Some(args.to_vec()),
        inherited: vec![],
        ..g.clone()
    };
    cx.generic_defaults.insert(at, own);
    e.span = at;
}

/// Default `d` for a call with `type_args` in a function with the type parameters `caller`.
pub(crate) fn default_at(
    cx: &mut Ctx,
    d: &GenericDefault,
    caller: &[String],
    type_args: &[TyId],
) -> crate::hir::Expr {
    let own: Option<Vec<TyId>> =
        (d.args.as_ref()).map(|a| a.iter().map(|&t| cx.subst(t, type_args)).collect());
    let type_args = own.as_deref().unwrap_or(type_args);
    let ty = cx.subst(d.ty, type_args);
    let mut fcx = detached(cx, d.module, caller);
    // The function's own names, where the default writes one (`f as (x: T) => string`).
    let named = d.names.iter().cloned().zip(type_args.iter().copied());
    fcx.env.locals = named.collect();
    let mut h = fcx.expr_coerce(d.value, ty, Want::Move);
    make_apart(cx, &mut h, caller.len());
    h
}

/// Does `h` hold a closure?
fn holds_closure(h: &crate::hir::Expr) -> bool {
    let mut found = false;
    crate::visit::exprs_in(&mut h.clone(), &mut |e| {
        found |= matches!(e.kind, crate::hir::ExprKind::Closure(_));
    });
    found
}

fn check_default(
    cx: &mut Ctx,
    module: usize,
    names: &[String],
    (fn_name, owner, param): (&str, Option<DefId>, Option<velt_common::Span>),
    e: &ast::Expr,
    ty: TyId,
) -> crate::hir::Expr {
    let saved = std::mem::replace(&mut cx.display_params, names.to_vec());
    let mut fcx = detached(cx, module, names);
    fcx.fn_name = fn_name.to_string();
    fcx.owner = owner;
    // Stored into its parameter as an argument is (`arg_site`): a promise's error type there
    // takes what the default may reject with.
    let site = param.and_then(|at| fcx.cx.store_site(at, ty));
    let h = fcx.stored_into(site, |fx| fx.expr_coerce(e, ty, Want::Move));
    // What the default may throw, which each call placing it throws too (`placed_default`).
    let throws = std::mem::take(&mut fcx.f.uncaught);
    cx.display_params = saved;
    if !throws.is_empty() {
        cx.default_throws.insert(h.span, throws);
    }
    undefined_default(cx, e, ty);
    h
}

/// Does the function apply default `e` of a parameter of type `ty` itself (see the module
/// doc)? For a dynamic type, unless the default is `undefined`, which a call passes anyway.
pub(crate) fn in_callee(cx: &mut Ctx, e: &ast::Expr, ty: TyId) -> bool {
    (cx.dynamic(ty).is_some() || takes_undefined(cx, ty)) && !is_undefined(e)
}

/// Does parameter type `ty` allow `undefined` ([`without_undefined`])?
pub(crate) fn takes_undefined(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        crate::hir::TyKind::Option(inner, n) => {
            n.has_undefined() && cx.ty.nothing_of(*inner).is_none() && cx.dynamic(ty).is_none()
        }
        _ => false,
    }
}

/// The `T` of a parameter type `T | undefined`, or the `T | null` of a `T | null | undefined`: a
/// default of such a parameter is applied by the function itself, to a passed `undefined` too
/// (`default_prologue`), and the parameter is a `T` in the body.
pub(crate) fn without_undefined(cx: &mut Ctx, ty: TyId) -> Option<TyId> {
    if !takes_undefined(cx, ty) {
        return None;
    }
    let inner = cx.ty.opt_payload(ty)?;
    Some(match cx.ty.nothing_of(ty) {
        Some(Nothing::Both) => cx.ty.option_of(inner, Nothing::Null),
        _ => inner,
    })
}

/// The value of an optional parameter (`p?: T`) a call leaves out: `undefined`, as in
/// JavaScript. The parser gives it the default `undefined` (`T | undefined`, #930); a dynamic
/// type (`any`, `unknown`) holds its own `undefined` instead, so that
/// `p === undefined`, `typeof p` and printing see `undefined`. A parameter whose function
/// applies its default itself (`in_callee`) is passed `undefined` too.
fn optional_default(
    cx: &mut Ctx,
    module: usize,
    names: &[String],
    e: &ast::Expr,
    ty: TyId,
) -> crate::hir::Expr {
    let saved = std::mem::replace(&mut cx.display_params, names.to_vec());
    let mut fcx = detached(cx, module, names);
    let h = if fcx.cx.dynamic(ty).is_some() {
        fcx.dynamic_nothing(crate::hir::Nothing::Undefined, ty, e.span)
    } else if takes_undefined(fcx.cx, ty) {
        let u = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Lit(ast::Lit::Undefined),
            span: e.span,
        };
        fcx.expr_coerce(&u, ty, Want::Move)
    } else {
        fcx.expr_coerce(e, ty, Want::Move)
    };
    cx.display_params = saved;
    h
}

/// Default `e` of parameter `optional` (written `x?: T`) or not, of type `ty`, of a method
/// of the interface an object literal with no expected type implements
/// (`expr/literal_iface.rs`): checked as an interface method's. One the method applies itself
/// (`in_callee`: its parameter takes `undefined`, as an arrow's) is checked as an arrow's.
pub(crate) fn literal_method_default(
    cx: &mut Ctx,
    module: usize,
    (e, optional): (&ast::Expr, bool),
    ty: TyId,
    fn_name: &str,
) -> crate::hir::Expr {
    let mut h = match optional || in_callee(cx, e, ty) {
        true => optional_default(cx, module, &[], e, ty),
        false => check_default(cx, module, &[], (fn_name, None, None), e, ty),
    };
    make_apart(cx, &mut h, 0);
    h
}

/// A default of a parameter whose type allows `undefined`: JavaScript applies it to a passed
/// `undefined` too, which calls do not do yet; only a default of `undefined` itself (the same
/// either way) is accepted (issue #930).
fn undefined_default(cx: &mut Ctx, e: &ast::Expr, ty: TyId) {
    if !cx.ty.nothing_of(ty).is_some_and(|n| n.has_undefined()) || is_undefined(e) {
        return;
    }
    let tn = cx.display(ty);
    cx.error(
        velt_common::Diagnostic::error(
            format!("a default on a parameter whose type allows `undefined` (`{tn}`) is not supported yet (#930)"),
            e.span,
        )
        .with_note("JavaScript applies it to a passed `undefined` too; test inside the function instead (`x ?? default`)"),
    );
}

/// Is the default `e` a `null` or `undefined` as written?
pub(crate) fn gives_nothing(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Null) => true,
        ast::ExprKind::Paren(inner) => gives_nothing(inner),
        _ => is_undefined(e),
    }
}

pub(crate) fn is_undefined(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Undefined) => true,
        ast::ExprKind::Paren(inner) => is_undefined(inner),
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Void,
            expr,
        } => matches!(expr.kind, ast::ExprKind::Lit(_)),
        _ => false,
    }
}

/// Defaults of an arrow's parameters (`(x: T = e) => …`), checked like a function's: in the
/// module's scope, and evaluated at the call site; with `has_body`, those the arrow applies
/// itself (`in_callee`, `default_prologue`) are passed `undefined`.
pub(crate) fn arrow_defaults(
    cx: &mut Ctx,
    module: usize,
    closure: DefId,
    params: &[ast::ArrowParam],
    has_body: bool,
) {
    let name = cx.fn_info(closure).name.clone();
    for (i, p) in params.iter().enumerate() {
        let Some(e) = &p.default else { continue };
        let Some(ty) = cx.fn_info(closure).params.get(i).map(|p| p.ty) else {
            continue;
        };
        let mut h = match p.optional || (has_body && in_callee(cx, e, ty)) {
            true => optional_default(cx, module, &[], e, ty),
            false => check_default(cx, module, &[], (&name, None, None), e, ty),
        };
        make_apart(cx, &mut h, 0);
        cx.fn_info_mut(closure).params[i].default = Some(h);
    }
}

/// A parameter: its name, default, whether it is optional, its type as written and as its
/// function has it.
pub(crate) type OwnDefault<'p> = (
    &'p ast::Ident,
    Option<&'p ast::Expr>,
    bool,
    Option<&'p ast::TypeExpr>,
    TyId,
);

impl super::FnCx<'_, '_> {
    /// Default `e`, which the function applies itself, of a parameter of type `ty`, `inner |
    /// undefined`: an `inner`, or `Err` where it may be `undefined` or is an `any`. Only a
    /// parameter `written` with an `undefined` (or without a type) takes one; else the default is
    /// an `inner`, as where a call places it: `t: number = xs[1]`.
    pub(crate) fn own_default(
        &mut self,
        e: &ast::Expr,
        ty: TyId,
        inner: TyId,
        written: Option<&ast::TypeExpr>,
    ) -> Result<crate::hir::Expr, crate::hir::Expr> {
        if written.is_some_and(|w| self.written_a_value(w)) {
            let d = match self.adapted_fn_value(e, inner) {
                Some(h) => h,
                None => self.expr(e, Some(inner), Want::Move),
            };
            return match self.cx.dynamic(d.ty) {
                Some(_) => Err(d),
                None => Ok(self.coerce(d, inner)),
            };
        }
        // Checked against the parameter's own type (`c ? [] : undefined` is one), then narrowed
        // only when the value has no `undefined`.
        let own = self.present_choice(e).then_some(inner);
        let d = self.expr(e, Some(own.unwrap_or(ty)), Want::Move);
        let undefined = (self.cx.ty.nothing_of(d.ty)).is_some_and(|n| n.has_undefined());
        match undefined || self.cx.dynamic(d.ty).is_some() {
            true => Err(d),
            false => self.try_coerce(d, inner),
        }
    }

    /// Is the parameter type `t`, but for the `undefined` the parser adds, one without
    /// `undefined`? Its errors were reported with the signature.
    fn written_a_value(&mut self, t: &ast::TypeExpr) -> bool {
        let t = crate::resolve::written_type(t);
        let mark = super::recheck::Mark::here(self.cx);
        let (ty, _) = self.resolve_as(&t, false);
        mark.rollback(self.cx);
        !self.cx.ty.has_error(ty) && !(self.cx.ty.nothing_of(ty)).is_some_and(|n| n.has_undefined())
    }

    /// `let p = typeof p === "undefined" ? <default> : p;` for each parameter ([`OwnDefault`]) whose default the function applies itself
    /// (`in_callee`), appended to `out`: the start of the body, before destructured parameters
    /// are unpacked. The local hides the parameter, whose argument stays the caller's.
    pub(crate) fn default_prologue<'p>(
        &mut self,
        params: impl IntoIterator<Item = OwnDefault<'p>>,
        out: &mut Vec<crate::hir::Stmt>,
    ) {
        for (name, default, optional, written, ty) in params {
            let Some(e) = default.filter(|e| !optional && in_callee(self.cx, e, ty)) else {
                continue;
            };
            let span = e.span;
            let synth = |kind| ast::Expr {
                id: ast::NodeId(u32::MAX),
                kind,
                span,
            };
            let param = || synth(ast::ExprKind::Ident(name.clone()));
            let test = undefined_test(param(), span);
            let cond = self.cond(&test);
            // A `T | undefined` parameter is a `T` once its default is applied, unless the
            // default may itself be `undefined` (`config: C | undefined = current()`): then it
            // stays a `T | undefined`, as in TypeScript.
            let mut trusted = None;
            let param_ty = ty;
            let (ty, then, value) = match without_undefined(self.cx, ty) {
                Some(inner) => {
                    let default = self.own_default(e, ty, inner, written);
                    let dynamic = |d: &crate::hir::Expr| self.cx.dynamic(d.ty).is_some();
                    match default {
                        Ok(then) => (inner, then, param()),
                        Err(d) => {
                            // An `any` default may hold `undefined` too (#2666): TypeScript types the
                            // parameter `T`, so it stays a `T | undefined` read as a `T` where it
                            // is used as one (`record_present`), as an open record's read is.
                            trusted = dynamic(&d).then_some(inner);
                            (ty, self.coerce(d, ty), param())
                        }
                    }
                }
                None => (ty, self.expr_coerce(e, ty, Want::Move), param()),
            };
            let els = match self.present_param(name, ty) {
                Some(h) => h,
                None => {
                    // No `undefined` is left where the default isn't taken.
                    self.push_scope();
                    if let Some(l) = self.named_local(&value) {
                        match self.cx.ty.nothing_of(param_ty) {
                            Some(Nothing::Both) => {
                                self.narrow(&Fact::Excludes(l, Nothing::Undefined))
                            }
                            Some(Nothing::Undefined) if ty != param_ty => {
                                self.narrow(&Fact::NonNull(l))
                            }
                            _ => {}
                        }
                    }
                    let h = self.expr_coerce(&value, ty, Want::Move);
                    self.pop_scope();
                    h
                }
            };
            let pick = crate::hir::ExprKind::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(els),
            };
            let init = self.mk(pick, ty, span);
            let local = self.new_local(&name.name, ty, false, name.span, LocalKind::Let);
            let scope = self.f.scopes.last_mut().expect("ICE: no scope");
            scope.names.insert(name.name.clone(), local);
            self.rec_local_decl(local);
            if let Some(v) = trusted {
                self.f.trusted_locals.insert(local, (v, false));
            }
            out.push(crate::hir::Stmt {
                kind: crate::hir::StmtKind::Let {
                    local,
                    init: Some(init),
                },
                span,
            });
        }
    }
}

impl super::FnCx<'_, '_> {
    /// The parameter `name`, a `T | undefined`, as the `T` `ty` where a `T` may hold a `null` in a
    /// member of its union (`x: OneOrMore<string | null> = "a"`): its own `undefined` is ruled
    /// out, the `null` is a value, which a `!` of the type written out would refuse. `None` for
    /// any other.
    fn present_param(&mut self, name: &ast::Ident, ty: TyId) -> Option<crate::hir::Expr> {
        self.flat_type(ty, name.span)?;
        let l = *self.f.scopes.last()?.names.get(&name.name)?;
        let own = self.local_ty(l);
        // (Of a `T | null | undefined` the `null` stays, which this would drop too.)
        let only = self.cx.ty.nothing_of(own) == Some(Nothing::Undefined);
        if !only || without_undefined(self.cx, own) != Some(ty) {
            return None;
        }
        let read = crate::hir::ExprKind::Local(l, crate::hir::UseMode::Move);
        let read = self.mk(read, own, name.span);
        Some(self.non_null_present(
            read,
            "a passed parameter is present",
            None,
            false,
            name.span,
        ))
    }

    /// Is default `e` a choice (`a ? 1 : 2`) whose value is never `undefined`? Checked against a
    /// `T | undefined` it has that type whatever its branches are.
    fn present_choice(&mut self, e: &ast::Expr) -> bool {
        let mut choice = e;
        while let ast::ExprKind::Paren(x) = &choice.kind {
            choice = x;
        }
        if !matches!(choice.kind, ast::ExprKind::Cond { .. }) {
            return false;
        }
        let own = self.trial_type(e);
        own.is_some_and(|t| {
            let undefined = (self.cx.ty.nothing_of(t)).is_some_and(|n| n.has_undefined());
            !undefined && self.cx.dynamic(t).is_none() && !self.cx.ty.has_error(t)
        })
    }
}

/// `typeof <x> === "undefined"`: for a dynamic `x`, a test of its kind, where `x === undefined`
/// compares it with a boxed `undefined`.
pub(crate) fn undefined_test(x: ast::Expr, span: velt_common::Span) -> ast::Expr {
    let synth = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    };
    let typeof_ = synth(ast::ExprKind::Unary {
        op: ast::UnaryOp::TypeOf,
        expr: Box::new(x),
    });
    synth(ast::ExprKind::Binary {
        op: ast::BinaryOp::StrictEq,
        lhs: Box::new(typeof_),
        rhs: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Str("undefined".into())))),
    })
}

/// The type of an arrow parameter written with only a default (`(digits = 2) => …`), for its
/// callers: the `T` TypeScript infers, and they place the default (`arrow_defaults`; a call through
/// `any`, `any_defaults::arrows`). A default that throws is applied by the arrow itself, whose
/// errors its type names: its type is `T | undefined`, as the parser makes the type of one written
/// `digits: T = 2` (`check_param_defaults`). A `T` that holds a `null` or an `undefined`, or is
/// dynamic, stays.
pub(crate) fn untyped_param(cx: &mut Ctx, module: usize, e: &ast::Expr) -> TyId {
    let mut fcx = detached(cx, module, &[]);
    let h = fcx.expr(e, None, Want::Move);
    let t = fcx.widen_value(h).ty;
    let srcs = std::mem::take(&mut fcx.f.uncaught);
    let plain = cx.dynamic(t).is_none()
        && cx.ty.nothing_of(t).is_none()
        && !cx.ty.is_bottom(t)
        && !cx.ty.has_error(t);
    let throws = plain && !srcs.is_empty() && {
        let t = crate::throws::srcs_now(cx, &srcs);
        t.is_some_and(|t| !cx.ty.is_bottom(t))
    };
    match throws && !is_undefined(e) {
        true => cx.ty.option_of(t, crate::hir::Nothing::Undefined),
        false => t,
    }
}

/// The defaults of the interfaces' methods, of the definitions from `from` on: the `undefined` of
/// each parameter a call may leave out (`from?: usize`). Right after the definitions are
/// collected: from then on any step may check a body for its result (a field's inferred type, a
/// decorator, a module constant, a class's field), and a call in it through an interface needs them.
pub(crate) fn iface_defaults(cx: &mut Ctx, from: u32) {
    if crate::filled::left_out(cx, "iface_defaults") {
        return;
    }
    fill_iface_defaults(cx, from, false);
    let end = cx.info.len() as u32;
    cx.iface_defaults.settle(from, end);
}

/// [`iface_defaults`] before a signature asks for the result of a function (`ReturnType<typeof
/// f>`), whose body is checked while signatures are collected: those of optional
/// and rest parameters.
pub(crate) fn iface_defaults_before_bodies(cx: &mut Ctx, from: u32) {
    if crate::filled::left_out(cx, "iface_defaults") {
        return;
    }
    let left = fill_iface_defaults(cx, from, true);
    let end = cx.info.len() as u32;
    cx.iface_defaults.settle_early(from, end, left);
}

/// The interfaces `before_bodies` leaves some defaults of for [`iface_defaults`].
fn fill_iface_defaults(cx: &mut Ctx, from: u32, before_bodies: bool) -> Vec<DefId> {
    let ifaces: Vec<DefId> = (from..cx.info.len() as u32)
        .map(DefId)
        .filter(|d| cx.iface(*d).is_some_and(|i| i.decl.is_some()))
        .collect();
    let mut left = vec![];
    for &d in &ifaces {
        if !own_iface_defaults(cx, d, before_bodies) {
            left.push(d);
        }
    }
    for &d in &ifaces {
        inherited_iface_defaults(cx, d);
    }
    left
}

/// Whether all of `d`'s own are filled.
fn own_iface_defaults(cx: &mut Ctx, d: DefId, before_bodies: bool) -> bool {
    let mut all = true;
    let i = cx.iface(d).expect("ICE: iface");
    let (decl, module, qual) = (
        i.decl.get().expect("ICE: decl"),
        i.module,
        i.qual_name.clone(),
    );
    let mut names = i.generics.names.clone();
    names.push("Self".into());
    for m in &decl.methods {
        let key = cx.method_key(module, &m.sig.name, m.is_setter);
        let Some(slot) = cx
            .iface(d)
            .and_then(|i| i.methods.iter().position(|x| x.name == key))
        else {
            continue;
        };
        for (k, p) in m.sig.params.iter().enumerate() {
            let Some(e) = &p.default else { continue };
            if before_bodies && !(p.optional || p.rest) {
                all = false;
                continue;
            }
            // A signature reported as an overload the method can't hold has parameters of its
            // own (`collect::sigs`). One with its default was filled before the bodies.
            let held = cx.iface(d).expect("ICE: iface").methods[slot].params.get(k);
            let Some(ty) = held.filter(|p| p.default.is_none()).map(|p| p.ty) else {
                continue;
            };
            let fname = format!("{qual}.{key}");
            let mut h = match p.optional {
                true => optional_default(cx, module, &names, e, ty),
                false => check_default(cx, module, &names, (&fname, Some(d), None), e, ty),
            };
            make_apart(cx, &mut h, names.len());
            iface_method_mut(cx, d, slot).params[k].default = Some(h);
        }
    }
    all
}

fn iface_method_mut<'a>(
    cx: &'a mut Ctx,
    d: DefId,
    slot: usize,
) -> &'a mut crate::defs::IfaceMethod {
    match &mut cx.info[d.0 as usize] {
        crate::defs::DefInfo::Iface(i) => &mut i.methods[slot],
        _ => panic!("ICE: def {d:?} is not an interface"),
    }
}

/// Copy the declaring ancestor's defaults into the inherited slots of `d`.
fn inherited_iface_defaults(cx: &mut Ctx, d: DefId) {
    let i = cx.iface(d).expect("ICE: iface");
    let own: Vec<String> = i
        .decl
        .get()
        .map(|decl| {
            decl.methods
                .iter()
                .map(|m| cx.method_key(i.module, &m.sig.name, m.is_setter))
                .collect()
        })
        .unwrap_or_default();
    let (n, parents, methods) = (
        i.generics.len() as u32,
        i.parents.clone(),
        i.methods.clone(),
    );
    for (slot, m) in methods.iter().enumerate() {
        if own.contains(&m.name) {
            continue;
        }
        let declaring = parents.iter().find_map(|a| {
            let ai = cx.iface(a.iface)?;
            let declares = ai
                .decl
                .get()?
                .methods
                .iter()
                .any(|x| cx.method_key(ai.module, &x.sig.name, x.is_setter) == m.name);
            let am = ai.methods.iter().find(|x| x.name == m.name)?;
            declares.then(|| (a.args.clone(), am.params.clone()))
        });
        let Some((mut args, params)) = declaring else {
            continue;
        };
        // `d`'s implementor and the method's own parameters, as `collect::iface_extends` numbers them.
        args.extend((0..=m.generics.len() as u32).map(|k| cx.ty.param(n + k)));
        for (k, p) in params.into_iter().enumerate() {
            let Some(mut h) = p.default else { continue };
            crate::visit::map_expr_types(&mut h, &mut |t| cx.subst(t, &args));
            iface_method_mut(cx, d, slot).params[k].default = Some(h);
        }
    }
}

/// A note for a signature that doesn't match the one it implements or overrides, when a
/// parameter explains it: one of a function in `sigs` (with its parameter types, then the
/// other signature's) whose default the function applies itself because it uses an earlier
/// parameter, `this` or a closure, or follows such a default (the parser made its type
/// `T | undefined`, `applied_in_callee`), which callers see as a `T | undefined` where the
/// other signature has something else. Adapting between the two is not supported yet.
pub(crate) fn applied_default_note(
    cx: &mut Ctx,
    sigs: [(DefId, &[TyId], &[TyId]); 2],
) -> Option<String> {
    let (def, i) = sigs.into_iter().find_map(|(d, own, other)| {
        let sig = fn_sig_ast(cx.fn_info(d).source.get()?);
        let i = (0..sig.params.len())
            .find(|&i| applied_in_callee(&sig.params[i]) && own.get(i) != other.get(i))?;
        Some((d, i))
    })?;
    let ty = cx.fn_info(def).params.get(i)?.ty;
    let inner = without_undefined(cx, ty)?;
    let f = cx.fn_info(def);
    let name = &fn_sig_ast(f.source.get()?).params[i].name.name;
    let name = if name.starts_with('#') {
        "this parameter"
    } else {
        name
    };
    let (t, inner) = (cx.display(ty), cx.display(inner));
    Some(format!(
        "`{name}` is a `{t}` to callers of `{f}`: its default uses an earlier parameter, `this` or a closure, or follows such a default, so the function applies it itself when the call starts. Velt can't match it with a `{inner}` parameter of the method it implements or overrides yet: declare that one `{name}?: {inner}` too, or take `{name}?: {inner}` and compute the default in the body",
        f = f.name
    ))
}

/// Did the parser make `p`'s type `T | undefined` because the function applies its default
/// itself? Its `undefined` is the one `optional_types::or_undefined` adds, at an empty span.
fn applied_in_callee(p: &ast::Param) -> bool {
    let ast::TypeExprKind::Union(ms) = &p.ty.kind else {
        return false;
    };
    !p.optional
        && p.default.is_some()
        && ms.last().is_some_and(|u| {
            matches!(u.kind, ast::TypeExprKind::Undefined) && u.span.lo == u.span.hi
        })
}
