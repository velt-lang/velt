//! A method read as a value (`xs.forEach(obj.log)`, `const f = obj.log`) and
//! `obj.method.bind(obj)` (#746): a function value bound to the receiver,
//!
//! ```text
//! { const <bound receiver> = obj;
//!   (p0, …, pn) => <bound receiver>.method(p0, …, pn) }
//! ```
//!
//! The receiver is evaluated once, where the method is read, like `bind` in JS (`this` is
//! captured as it is). JS loses `this` on an unbound read (`obj.log` called later has `this`
//! undefined, so a method that uses it throws a TypeError); Velt binds it to the object it was
//! read from in both forms, so the two only differ where JS would throw.
//!
//! The parameter types come from the function type expected there when it is known (so the
//! value converts to it like an arrow would), else from the method's signature. Where a
//! function returning nothing is expected, the method's result is dropped.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::method::Resolved;
use super::setters::synth;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, TyId, TyKind, UseMode};

const BOUND: &str = "<bound receiver>";

/// What a method value calls: its parameter types and result.
struct Sig {
    params: Vec<TyId>,
    /// Per parameter, its default when it is a literal (`"!"`, `null` for `x?: T`), which the
    /// function value takes too; the value takes no parameters from one with another default.
    defaults: Vec<Option<ast::Expr>>,
    ret: TyId,
}

impl FnCx<'_, '_> {
    /// Is `obj.name` a method (not a field or getter) of `obj`'s type?
    pub(crate) fn is_method_value(&mut self, t: TyId, name: &str) -> bool {
        if self.record_args(t).is_some() || self.field_of(t, name).is_some() {
            return false;
        }
        match self.resolve_method(t, name) {
            Some(Resolved::Builtin(_)) | None => false,
            Some(r) => !self.is_getter(&r),
        }
    }

    /// `object.method.bind(this_arg)`: the method value bound to `this_arg`, when `this_arg`
    /// is `object` (the same variable, `this` or path of fields). `None`: not this shape.
    pub(super) fn bound_method_call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object: inner,
            prop: bind,
            optional: false,
        } = &callee.kind
        else {
            return None;
        };
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &strip_parens(inner).kind
        else {
            return None;
        };
        if bind.name != "bind" {
            return None;
        }
        let t = self.peek_ty(object)?;
        if !self.is_method_value(t, &prop.name) {
            return None;
        }
        let fix = |s: &mut Self| s.arrow_fix(object, object, prop);
        match args {
            [this_arg] if same_path(object, this_arg) => {}
            [this_arg] => {
                let other = self.arrow_fix(object, this_arg, prop);
                let d = Diagnostic::error(
                    format!("`.bind` of method `{}` to another object", prop.name),
                    span,
                )
                .with_note("a method is bound to the object it is read from: `o.m.bind(o)`")
                .with_note(format!("call it on the other object instead: `{other}`"));
                self.cx.error(d);
                return Some(self.error_expr(span));
            }
            _ => {
                let d = Diagnostic::error(
                    "`.bind` of a method takes exactly the object it is read from",
                    span,
                )
                .with_note(format!(
                    "for other arguments, use an arrow function: `{}`",
                    fix(self)
                ));
                self.cx.error(d);
                return Some(self.error_expr(span));
            }
        }
        let obj = self.expr(object, None, Want::Borrow);
        self.note_bound_name(inner, span, 0);
        Some(self.method_value(obj, object, prop, exp, span))
    }

    /// The type `e` (a variable, `this` or a path of fields) has, without checking it.
    pub(crate) fn peek_ty(&mut self, e: &ast::Expr) -> Option<TyId> {
        if !is_path(e) {
            return None;
        }
        // Checked again where it is used: its errors are reported there.
        let mark = self.cx.diags.len();
        let h = self.expr(e, None, Want::Borrow);
        self.cx.diags.truncate(mark);
        (!self.cx.ty.is_bottom(h.ty)).then_some(h.ty)
    }

    /// The method `prop` of `obj` (checked from `object`) as a function value bound to it.
    pub(super) fn method_value(
        &mut self,
        mut obj: hir::Expr,
        object: &ast::Expr,
        prop: &ast::Ident,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if self.own_literal_iface(obj.ty) {
            return self.detached_literal_method(prop, span);
        }
        self.note_iface_method_read(obj.ty, prop);
        // An unsafe method is no value (a function type can't say it is unsafe), reported once
        // here rather than at the call the bound value makes.
        if let Some(Resolved::Def { def, .. } | Resolved::Virtual { def, .. }) =
            self.resolve_method(obj.ty, &prop.name)
        {
            if self.reject_unsafe_value(def, &prop.name, prop.span) {
                return self.error_expr(span);
            }
        }
        // Each call of an `Atomic` method is the instruction its ordering names (atomic.rs).
        if self.cx.atomic_value(obj.ty).is_some() {
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "`Atomic`'s method `{}` cannot be used as a function value",
                        prop.name
                    ),
                    prop.span,
                )
                .with_note(format!("call it where it is used: `.{}(…)`", prop.name)),
            );
            return self.error_expr(span);
        }
        // `this` and a `const`/`using` local name one object for as long as the value lives:
        // the arrow names it directly and captures it as an arrow would, with no block around
        // it (so a callback parameter keeps it off the heap, and a `using` value stays put).
        let direct = self.direct_receiver(object, obj.ty);
        let recv = if direct {
            strip_parens(object).clone()
        } else {
            synth(
                ast::ExprKind::Ident(ast::Ident {
                    name: BOUND.into(),
                    span: obj.span,
                }),
                obj.span,
            )
        };
        // Where a generic function type is expected, a generic closure calling the method at
        // each call's type arguments (`generic_values.rs`).
        let generic = self.hint(exp).filter(|t| self.cx.is_generic_fn(*t));
        let parts = match generic.and_then(|g| self.cx.generic_sig(g)) {
            Some(g) => {
                let arrow = bound_arrow(recv, prop, g.method.params.len(), &[], false, span);
                Some((arrow, generic.unwrap_or(self.cx.ty.error)))
            }
            None => self.bound_parts(obj.ty, recv, prop, exp, span),
        };
        let Some((arrow, fn_ty)) = parts else {
            let d = Diagnostic::error(
                format!("method `{}` cannot be used as a function value", prop.name),
                prop.span,
            )
            .with_note(
                "a generic method, or one with a rest parameter, has no single function type: use it where a generic function type (`<T>(x: T) => R`) is expected, or",
            )
            .with_note(format!(
                "wrap it in an arrow function: `{}`",
                self.arrow_fix(object, object, prop)
            ));
            self.cx.error(d);
            return self.error_expr(span);
        };
        self.note_method_value(&arrow, prop, obj.ty);
        if direct {
            return match generic {
                Some(g) => self.generic_closure(&arrow, Some(g)),
                None => {
                    let h = self.bound_closure(&arrow, fn_ty, None);
                    self.method_entry(h)
                }
            };
        }
        self.push_scope();
        set_place_mode(&mut obj, UseMode::Move);
        let (ty, at) = (obj.ty, obj.span);
        let l = self.new_local(BOUND, ty, false, at, LocalKind::Temp);
        let scope = self.f.scopes.last_mut().expect("ICE: no scope");
        scope.names.insert(BOUND.to_string(), l);
        let stmts = vec![hir::Stmt {
            kind: hir::StmtKind::Let {
                local: l,
                init: Some(obj),
            },
            span: at,
        }];
        let value = match generic {
            Some(g) => self.generic_closure(&arrow, Some(g)),
            None => {
                let h = self.bound_closure(&arrow, fn_ty, None);
                self.method_entry(h)
            }
        };
        self.pop_scope();
        let ty = value.ty;
        let block = hir::Block {
            stmts,
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// The closure of a method value's `arrow`, checked against `fn_ty`; `escaping` as for an
    /// argument (`None`: a value, which may escape). Its parameters are JS numbers, as an
    /// unannotated arrow's in a callback (`[1, 2].forEach(p.log)` with `log(x: number)`).
    pub(super) fn bound_closure(
        &mut self,
        arrow: &ast::Expr,
        fn_ty: TyId,
        escaping: Option<bool>,
    ) -> hir::Expr {
        // Every integer parameter is a JS number in the body.
        self.std_callback = match self.cx.ty.kind(fn_ty) {
            TyKind::FnPtr { params, .. } => Some(vec![true; params.len()]),
            _ => None,
        };
        let h = self.closure(arrow, Some(fn_ty), escaping.unwrap_or(true));
        self.std_callback = None;
        h
    }

    /// A method value passed where a function type is expected, read from `this` or a
    /// `const`/`using` local (`xs.forEach(o.log)`, `xs.forEach(o.log.bind(o))`): the arrow it
    /// stands for and the function type to check it against, so the argument is checked as
    /// that arrow would be (a callback parameter keeps it off the heap). `None`: not this
    /// shape, or a method with no single function type (reported where it is checked).
    pub(super) fn method_value_arg(
        &mut self,
        arg: &ast::Expr,
        exp: TyId,
    ) -> Option<(ast::Expr, TyId)> {
        if !matches!(self.cx.ty.kind(exp), TyKind::FnPtr { .. }) {
            return None;
        }
        let (object, prop) = method_value_read(arg)?;
        let t = match &strip_parens(object).kind {
            ast::ExprKind::This => self.peek_ty(object)?,
            ast::ExprKind::Ident(id) => self.peek_local_ty(&id.name)?,
            _ => return None,
        };
        if self.cx.ty.has_error(t)
            || !self.direct_receiver(object, t)
            || !self.is_method_value(t, &prop.name)
            || self.own_literal_iface(t)
        {
            return None;
        }
        self.note_iface_method_read(t, prop);
        let recv = strip_parens(object).clone();
        let parts = self.bound_parts(t, recv, prop, Some(exp), arg.span);
        // Passed to a call: the callee calls it with the arguments its parameter's type lists.
        if let Some((e, at, _, _)) = self.method_hide.take() {
            self.cx.note_hide(e, at, true);
        }
        parts
    }

    /// The closure `h` of a method value whose method takes parameters its type doesn't list
    /// (`method_hide`) with a rest entry calling the method with every argument
    /// (`hidden_entry.rs`), or noted as a plain hide when it gets none.
    fn method_entry(&mut self, mut h: hir::Expr) -> hir::Expr {
        let Some((ty, at, takes, callee)) = self.method_hide.take() else {
            return h;
        };
        let listed = match self.cx.ty.kind(ty) {
            TyKind::FnPtr { params, .. } => params.len(),
            _ => takes,
        };
        let entry = self.wrapper_entry(&callee, (takes, listed), &h, at);
        match (entry, &h.kind) {
            (Some(e), H::Closure(c)) => {
                let c = *c;
                self.mark_wraps(&mut h, hir::FnWrapped::Hidden(e));
                self.cx.note_hidden_entry(ty, at, Some(c));
            }
            _ => self.cx.note_hide(ty, at, true),
        }
        h
    }

    /// `prop` of a value of type `t`, read as a value: when it is a method of an interface (on
    /// an interface value or a bounded type parameter), recorded, so a write of that method
    /// refuses it (`crate::iface_method_checks`).
    fn note_iface_method_read(&mut self, t: TyId, prop: &ast::Ident) {
        if let Some(Resolved::Iface { iface, slot, .. }) = self.resolve_method(t, &prop.name) {
            let n = self.cx.iface(iface).map_or(0, |i| i.methods.len());
            if (slot as usize) < n {
                self.cx
                    .note_method_value_read(iface, slot as usize, prop.span);
            }
        }
    }

    /// `o.m` or `o.m.bind(o)` where `m` is a method of `o` (a path): `o.m`, for notes.
    pub(super) fn method_value_read_text(&mut self, e: &ast::Expr) -> Option<String> {
        let (object, prop) = method_value_read(e)?;
        let t = self.peek_ty(object)?;
        if !self.is_method_value(t, &prop.name) && !self.reads_filled_method(t, &prop.name) {
            return None;
        }
        Some(format!("{}.{}", path_text(object)?, prop.name))
    }

    /// Is `name` a field of interface (or bounded type parameter) `t` that some class fills with
    /// a method (`crate::collect::optional_members`)?
    fn reads_filled_method(&self, t: TyId, name: &str) -> bool {
        let filled = |d: hir::DefId| {
            let fields = self.cx.iface(d).map(|i| &i.fields);
            (fields.into_iter().flatten())
                .any(|f| f.name == name && self.cx.method_filled.contains(&f.span))
        };
        match self.cx.ty.kind(self.cx.ty.core(t).unwrap_or(t)) {
            TyKind::Dyn(d, _) => filled(*d),
            TyKind::Param(i) => {
                (self.bounds.get(*i as usize).into_iter().flatten()).any(|b| filled(b.iface))
            }
            _ => false,
        }
    }

    /// Does `object` (of type `t`) name one object for as long as a method value read from it
    /// lives: `this`, a `using` local, or a `const` local holding a class instance or an
    /// interface value (a reference, which the arrow shares)?
    fn direct_receiver(&self, object: &ast::Expr, t: TyId) -> bool {
        match &strip_parens(object).kind {
            ast::ExprKind::This => true,
            ast::ExprKind::Ident(id) => match self.peek_local_kind(&id.name) {
                Some(LocalKind::Using) => true,
                Some(LocalKind::Const) => {
                    self.cx.class_of(t).is_some() || matches!(self.cx.ty.kind(t), TyKind::Dyn(..))
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// The arrow `(p0, …) => recv.prop(p0, …)` a method value of type-`t` objects stands for,
    /// and the function type it is checked against. `None`: the method has no single function
    /// type.
    fn bound_parts(
        &mut self,
        t: TyId,
        recv: ast::Expr,
        prop: &ast::Ident,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<(ast::Expr, TyId)> {
        let sig = self.method_sig(t, prop, span)?;
        // An optional method or `F | undefined` expects the function.
        let exp = self.hint(exp);
        let expected = exp.and_then(|e| match self.cx.ty.kind(e) {
            TyKind::FnPtr { params, ret, .. } => Some((params.clone(), *ret)),
            _ => None,
        });
        let unit = self.cx.ty.unit;
        // Parameters: those of the expected function type (the value is called with these),
        // up to the method's; else the method's own, with their literal defaults.
        let (params, n, defaults, ret) = match expected {
            Some((ps, r)) if !ps.iter().any(|p| self.cx.ty.has_error(*p)) => {
                let n = ps.len().min(sig.params.len());
                // The method's parameters past the expected type's (`crate::fn_hiding`), noted
                // where the value is made (`method_entry`).
                if let Some(e) = exp.filter(|_| sig.params.len() > ps.len()) {
                    let callee = synth(
                        ast::ExprKind::Member {
                            object: Box::new(recv.clone()),
                            prop: prop.clone(),
                            optional: false,
                        },
                        span,
                    );
                    self.method_hide = Some((e, span, sig.params.len(), callee));
                }
                let ret = if r == unit { unit } else { sig.ret };
                (ps, n, vec![], ret)
            }
            other => {
                let n = sig.defaults.len();
                let ret = match &other {
                    Some((_, r)) if *r == unit => unit,
                    _ => sig.ret,
                };
                let mut params = sig.params[..n].to_vec();
                // An expected type still being inferred that passes more parameters
                // (`xs.reduce(p.add, 0)`, `reduce` passes the index too): the value takes them
                // and leaves them unused, like an arrow with fewer parameters.
                if let Some((ps, _)) = &other {
                    let extra = ps.get(n..).unwrap_or_default();
                    if n == sig.params.len() && !extra.iter().any(|p| self.cx.ty.has_error(*p)) {
                        params.extend(extra);
                    }
                }
                (params, n, sig.defaults.clone(), ret)
            }
        };
        let discard = ret == unit && sig.ret != unit;
        let error = self.cx.ty.error;
        let fn_ty = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: error,
            rest: false,
        });
        let arrow = bound_arrow(recv, prop, n, &defaults, discard, span);
        Some((arrow, fn_ty))
    }

    /// [`method_sig`](Self::method_sig)'s parameter types and result.
    pub(crate) fn method_param_tys(
        &mut self,
        t: TyId,
        prop: &ast::Ident,
        span: Span,
    ) -> Option<(Vec<TyId>, TyId)> {
        self.method_sig(t, prop, span).map(|s| (s.params, s.ret))
    }

    /// The parameter types and result of method `prop` on values of type `t`, when it has one
    /// function type (not generic, no rest parameter).
    fn method_sig(&mut self, t: TyId, prop: &ast::Ident, span: Span) -> Option<Sig> {
        let r = self.resolve_method(t, &prop.name)?;
        let fill = match &r {
            Resolved::Virtual { def, slot, .. } => self.fill_slot(t, *def, *slot, None),
            _ => None,
        };
        match r {
            Resolved::Def { def, slots, .. } | Resolved::Virtual { def, slots, .. } => {
                let slots: Option<Vec<TyId>> = slots.into_iter().collect();
                let slots = slots?;
                let c = self.fn_callable(def, format!("`{}`", prop.name), span);
                if c.rest || c.slot_names.len() > slots.len() {
                    return None;
                }
                let params = c.params.iter().map(|p| self.cx.subst(p.ty, &slots));
                let params: Vec<TyId> = params.collect();
                let ret = self.cx.subst(c.ret, &slots);
                let mut defaults = match self.cx.fn_info(def).source.get() {
                    Some(src) => literal_defaults(&crate::body::defaults::fn_sig_ast(src).params),
                    None => c.params.iter().map(|_| None).collect(),
                };
                let mut params: Vec<TyId> = params;
                if let Some(f) = fill {
                    // An override's default may run: the value takes those parameters as
                    // `T | undefined` and leaves the default to the method that runs.
                    let undefined = || synth(ast::ExprKind::Lit(ast::Lit::Undefined), span);
                    for k in 0..params.len() {
                        if !f.positions.contains(&k) {
                            if k >= defaults.len() {
                                break;
                            }
                            continue;
                        }
                        params[k] = self.cx.ty.option_of(params[k], hir::Nothing::Undefined);
                        if k < defaults.len() {
                            defaults[k] = Some(undefined());
                        } else if k == defaults.len() {
                            defaults.push(Some(undefined()));
                        } else {
                            break;
                        }
                    }
                }
                Some(Sig {
                    params,
                    defaults,
                    ret,
                })
            }
            Resolved::Iface {
                iface_args, method, ..
            } => {
                if !method.generics.names.is_empty() || method.rest {
                    return None;
                }
                let params = method
                    .params
                    .iter()
                    .map(|p| self.cx.subst(p.ty, &iface_args));
                let params: Vec<TyId> = params.collect();
                // A type parameter left after substituting the interface's arguments is one of
                // the enclosing generic definition's (`options: RendererOptions<N>` in
                // `createRenderer<N>`), in scope for the arrow too.
                let ret = self.cx.subst(method.ret, &iface_args);
                // An interface method's only defaults are the `undefined` of its optional
                // parameters (`anchor?: N | null`), which the function value takes too, as a
                // class method's (the parser gives `x?: T` the default `undefined`, #930).
                let defaults = method
                    .params
                    .iter()
                    .map(|p| {
                        p.default
                            .as_ref()
                            .map(|_| synth(ast::ExprKind::Lit(ast::Lit::Undefined), span))
                    })
                    .collect();
                Some(Sig {
                    params,
                    defaults,
                    ret,
                })
            }
            Resolved::Builtin(_) => None,
        }
    }

    /// `(x) => recv.prop(x)` with the parameter names of `object`'s method, for notes.
    fn arrow_fix(&mut self, object: &ast::Expr, recv: &ast::Expr, prop: &ast::Ident) -> String {
        // A hidden temporary (`#d1`, a destructured value) has no name the source knows.
        let recv = path_text(recv)
            .filter(|t| !t.starts_with('#'))
            .unwrap_or_else(|| "obj".into());
        let names = self.param_names(object, prop).join(", ");
        format!("({names}) => {recv}.{}({names})", prop.name)
    }

    /// The method's parameter names (`...xs` for a rest parameter).
    fn param_names(&mut self, object: &ast::Expr, prop: &ast::Ident) -> Vec<String> {
        let Some(t) = self.peek_ty(object) else {
            return vec!["x".into()];
        };
        match self.resolve_method(t, &prop.name) {
            Some(Resolved::Def { def, .. } | Resolved::Virtual { def, .. }) => {
                let f = self.cx.fn_info(def);
                match f.source.get() {
                    Some(src) => {
                        let ps = &crate::body::defaults::fn_sig_ast(src).params;
                        let dots = |rest: bool| if rest { "..." } else { "" };
                        let name = |p: &ast::Param| format!("{}{}", dots(p.rest), p.name.name);
                        ps.iter().map(name).collect()
                    }
                    None => f.params.iter().map(|p| p.name.clone()).collect(),
                }
            }
            Some(Resolved::Iface { method, .. }) => {
                let last = method.params.len().saturating_sub(1);
                let dots = |k: usize| if method.rest && k == last { "..." } else { "" };
                let ps = method.params.iter().enumerate();
                ps.map(|(k, p)| format!("{}{}", dots(k), p.name)).collect()
            }
            _ => vec!["x".into()],
        }
    }
}

/// Per parameter, its default when that is a literal; the list ends before the first
/// parameter with another default (which the function value does not take).
fn literal_defaults(params: &[ast::Param]) -> Vec<Option<ast::Expr>> {
    let mut out = vec![];
    for p in params {
        match &p.default {
            None => out.push(None),
            Some(e) if is_literal(e) => out.push(Some((**e).clone())),
            Some(_) => break,
        }
    }
    out
}

fn is_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(_) => true,
        ast::ExprKind::Paren(x) => is_literal(x),
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => matches!(expr.kind, ast::ExprKind::Lit(_)),
        _ => false,
    }
}

/// `(#m0, …) => recv.prop(#m0, …)`, its parameters taking `defaults`; with `discard`, a block
/// body that drops the result.
fn bound_arrow(
    recv: ast::Expr,
    prop: &ast::Ident,
    n: usize,
    defaults: &[Option<ast::Expr>],
    discard: bool,
    span: Span,
) -> ast::Expr {
    let name = |k: usize| ast::Ident {
        name: format!("#m{k}"),
        span,
    };
    let params = (0..n)
        .map(|k| ast::ArrowParam {
            name: name(k),
            pattern: None,
            ty: None,
            default: defaults.get(k).cloned().flatten().map(Box::new),
            optional: false,
            rest: false,
        })
        .collect();
    let callee = synth(
        ast::ExprKind::Member {
            object: Box::new(recv),
            prop: prop.clone(),
            optional: false,
        },
        span,
    );
    let call = synth(
        ast::ExprKind::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args: (0..n)
                .map(|k| synth(ast::ExprKind::Ident(name(k)), span))
                .collect(),
            optional: false,
        },
        span,
    );
    let body = if discard {
        ast::ArrowBody::Block(Box::new(ast::Block {
            stmts: vec![ast::Stmt {
                kind: ast::StmtKind::Expr(call),
                span,
            }],
            span,
        }))
    } else {
        ast::ArrowBody::Expr(Box::new(call))
    };
    synth(
        ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params,
            ret: None,
            throws: None,
            body,
            is_async: false,
        },
        span,
    )
}

/// `(#m0, …, #mn) => recv.prop(#m0, …, #mn)` of `n` parameters, the last one a rest parameter
/// with `rest`.
pub(crate) fn passing_arrow(
    recv: ast::Expr,
    prop: &ast::Ident,
    (n, rest): (usize, bool),
    span: Span,
) -> ast::Expr {
    let mut arrow = bound_arrow(recv, prop, n, &[], false, span);
    if let (true, ast::ExprKind::Arrow { params, body, .. }) = (rest, &mut arrow.kind) {
        if let Some(p) = params.last_mut() {
            p.rest = true;
        }
        if let ast::ArrowBody::Expr(call) = body {
            if let ast::ExprKind::Call { args, .. } = &mut call.kind {
                if let Some(last) = args.pop() {
                    args.push(synth(ast::ExprKind::Spread(Box::new(last)), span));
                }
            }
        }
    }
    arrow
}

pub(super) fn strip_parens(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(x) => strip_parens(x),
        _ => e,
    }
}

/// `o.m` or `o.m.bind(o)`: the object and the method.
fn method_value_read(e: &ast::Expr) -> Option<(&ast::Expr, &ast::Ident)> {
    match &strip_parens(e).kind {
        ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } => Some((object, prop)),
        ast::ExprKind::Call {
            callee,
            type_args,
            args,
            optional: false,
        } if type_args.is_empty() => {
            let ast::ExprKind::Member {
                object: inner,
                prop: bind,
                optional: false,
            } = &callee.kind
            else {
                return None;
            };
            let ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } = &strip_parens(inner).kind
            else {
                return None;
            };
            match args.as_slice() {
                [this_arg] if bind.name == "bind" && same_path(object, this_arg) => {
                    Some((object, prop))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// A variable, `this`, or a path of fields of one.
pub(super) fn is_path(e: &ast::Expr) -> bool {
    match &strip_parens(e).kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => is_path(object),
        _ => false,
    }
}

/// `a.b.c` for a path (`None` for other expressions).
pub(super) fn path_text(e: &ast::Expr) -> Option<String> {
    match &strip_parens(e).kind {
        ast::ExprKind::Ident(x) => Some(x.name.clone()),
        ast::ExprKind::This => Some("this".into()),
        ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } => Some(format!("{}.{}", path_text(object)?, prop.name)),
        _ => None,
    }
}

/// Do `a` and `b` name the same variable, `this` or path of fields?
fn same_path(a: &ast::Expr, b: &ast::Expr) -> bool {
    match (&strip_parens(a).kind, &strip_parens(b).kind) {
        (ast::ExprKind::Ident(x), ast::ExprKind::Ident(y)) => x.name == y.name,
        (ast::ExprKind::This, ast::ExprKind::This) => true,
        (
            ast::ExprKind::Member {
                object: x,
                prop: p,
                optional: false,
            },
            ast::ExprKind::Member {
                object: y,
                prop: q,
                optional: false,
            },
        ) => p.name == q.name && same_path(x, y),
        _ => false,
    }
}
