//! Object literals with no expected type whose methods use `this`, or that have getters or
//! setters (https://veltlang.com/docs/reference/types/ "`this` in object-literal methods"). TypeScript types
//! `this` in such a literal as the literal's own type; Velt makes that type an interface no
//! source names, with the literal's members, which the literal then implements as one written
//! where an interface is expected does (`iface_object.rs`):
//!
//! - a value `k: v` (or `{ k }`, or a method that doesn't use `this`) is a field of `v`'s type;
//! - a method using `this` is a method, with the parameter types written on it;
//! - so is a `[Symbol.dispose]()` or `[Symbol.asyncDispose]()` (`using x = { … }`);
//! - `get k()` is a getter method and `set k(v)` a setter method (`v` of the getter's type when
//!   not written).
//!
//! The result types of methods and getters come from their bodies: each is checked on trial
//! with `this` typed by the interface, in rounds, until those reading other members through
//! `this` know their types; a result that depends on itself must be written.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::iface_object::{written, Written};
use super::literal_this::takes_this;
use crate::body::{FnCx, Want};
use crate::collect::{ASYNC_DISPOSE, DISPOSE};
use crate::defs::{DefInfo, FieldInfo, Generics, IfaceInfo, IfaceMethod, ParamSig};
use crate::hir::{self, DefId, PassMode, TyId, TyKind};

/// A member of the literal's interface, before the result types are known.
struct Member<'e> {
    name: String,
    span: Span,
    /// The method, getter or setter (`None`: a field).
    value: Option<&'e ast::Expr>,
    is_getter: bool,
    is_setter: bool,
    /// A setter `Object.defineProperty` gives a getter-only property (`Ctx::defined_setters`).
    defined: bool,
}

impl FnCx<'_, '_> {
    /// Should an object literal with `props` and no expected type implement its own interface
    /// (module docs)?
    fn wants_own_iface(&self, props: &[ast::ObjectProp]) -> bool {
        props.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(k, v) => {
                super::literal_this::prop_takes_this(v)
                    || is_dispose(k, v)
                    || !matches!(written(Some(v)), Written::Value(_))
            }
            _ => false,
        })
    }

    /// Is nothing known about the type expected where `exp` is (none, or one still being
    /// inferred)?
    fn no_expected_type(&self, exp: Option<TyId>) -> bool {
        match self.hint(exp) {
            None => true,
            Some(t) => t == self.cx.ty.error,
        }
    }

    /// A literal with `props` where `exp` is expected (no interface) that has getters, setters
    /// or methods using `this`: with no expected type, the value of its own interface; else
    /// accessors are reported (`this` is, where the methods are checked). `None` otherwise.
    pub(super) fn accessor_literal(
        &mut self,
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        if let Some(h) = self.run_time_accessor_literal(props, exp, span) {
            return Some(h);
        }
        if self.no_expected_type(exp) && self.wants_own_iface(props) {
            return Some(self.own_iface_object(props, &[], span));
        }
        if let Some(h) = self.accessor_literal_as(props, exp, span) {
            return Some(h);
        }
        let at = props.iter().find_map(super::iface_object::is_accessor)?;
        if self
            .hint(exp)
            .is_some_and(|t| self.data_object(t) && self.cx.class_of(t).is_none())
        {
            // A view of its own object, in the round after this one, whose program counts as one
            // that makes proxies (`Views::literals`). Then this error is gone.
            self.cx.object_impls.views.literals = true;
        }
        let method = props.iter().find(|p| is_this_method(p));
        if let Some(ast::ObjectProp::KeyValue(k, _)) = method {
            let name = self.cx.shown_name(&k.name).to_string();
            self.cx.error(
                Diagnostic::error(
                    format!("the method `{name}` uses `this`, which an object literal of an object type can't have yet"),
                    k.span,
                )
                .with_note("its getters and setters may use `this`; in the method use the object's variable instead (`o.n++`), or declare the expected type as an interface with the method (`interface T { m(): R }`)"),
            );
            return Some(self.error_expr(span));
        }
        self.cx.error(
            Diagnostic::error(
                "getters and setters in object literals are not supported yet where no interface with methods is expected",
                at,
            )
            .with_note("they are where an object type or an interface is expected, not a class, a `Record` or a union: annotate the literal with such a type, or declare a class with the accessor"),
        );
        Some(self.error_expr(span))
    }

    /// A literal with getters or setters where `exp` is expected, typed as TypeScript types it
    /// (#941): as its own interface where `exp` is a type parameter being inferred, converted
    /// to an `any`, `unknown` or `object` expected there, and as a view of it where `exp` is a
    /// fields-only object type (`toSignal`'s `{ value: T[K] }`, `Partial<Ctx>`:
    /// `object_view_cast`), whose optional members it may lack. That needs a program that makes
    /// proxies, or counts as one for such literals (`Views::literals`). `None` otherwise.
    fn accessor_literal_as(
        &mut self,
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.hint(exp)?;
        let param = matches!(self.cx.ty.kind(t), TyKind::Param(_));
        let dynamic = self.cx.dynamic(t).is_some();
        if !self.wants_own_iface(props)
            || !(param
                || dynamic
                || self.constructs_proxies()
                    && self.may_be_typed_proxy(t)
                    && self.cx.class_of(t).is_none())
        {
            return None;
        }
        // A method using `this` called through a view would not get the object: the error where
        // the method is checked stays. Through `any` the slot method passes it (#3773). Where
        // `unknown` or `object` is expected, TypeScript types `this` as `{}` (TS2339 on its
        // members): refused too.
        let any = matches!(self.cx.dynamic(t), Some(crate::any::Dynamic::Any));
        if !param && !any && props.iter().any(is_this_method) {
            return None;
        }
        let wanted = match param || dynamic {
            true => vec![],
            false => self.object_fields(t).map_or(vec![], |f| f.1),
        };
        if !param && !dynamic && self.members_misfit(props, &wanted, t, span) {
            return Some(self.error_expr(span));
        }
        let h = self.own_iface_object(props, &wanted, span);
        if param || self.cx.ty.has_error(h.ty) {
            return Some(h);
        }
        if dynamic {
            return Some(self.coerce(h, t));
        }
        self.object_view_cast(h, t, span).ok()
    }

    /// Reports the members among `props` that object type `t` (of fields `wanted`) doesn't have,
    /// and those it needs that aren't there, as for a literal without accessors.
    fn members_misfit(
        &mut self,
        props: &[ast::ObjectProp],
        wanted: &[(String, TyId)],
        t: TyId,
        span: Span,
    ) -> bool {
        let shown = self.cx.display(t);
        let mut names = vec![];
        let mut wrong = false;
        for p in props {
            let key = match p {
                ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => k.clone(),
                // Refused where the literal's own type is made.
                _ => return false,
            };
            let key = self.literal_key_name(key);
            if !wanted.iter().any(|(n, _)| *n == key.name) {
                let name = self.cx.shown_name(&key.name);
                self.cx
                    .err(format!("no field `{name}` on type `{shown}`"), key.span);
                wrong = true;
            }
            names.push(key.name);
        }
        for (name, ty) in wanted {
            if self.cx.ty.opt_payload(*ty).is_none() && !names.contains(name) {
                let name = self.cx.shown_name(name);
                self.cx
                    .err(format!("missing field `{name}` in `{shown}`"), span);
                wrong = true;
            }
        }
        wrong
    }

    /// Is `t` the own interface of a literal with accessors or methods using `this`?
    fn is_literal_iface(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Dyn(id, _) if self.cx.literal_ifaces.contains(id))
    }

    /// Does a value of `t` hold a value of a literal's own interface (`t` itself, or an element,
    /// field or payload of it)?
    pub(super) fn holds_literal_iface(&mut self, t: TyId, depth: u32) -> bool {
        if self.is_literal_iface(t) {
            return true;
        }
        if depth > 8 {
            return false;
        }
        let parts: Vec<TyId> = match self.cx.ty.kind(t).clone() {
            TyKind::Adt(d, args) => match &self.cx.info[d.0 as usize] {
                DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                _ => vec![],
            }
            .into_iter()
            .map(|f| self.cx.subst(f, &args))
            .collect(),
            TyKind::Dyn(..) | TyKind::FnPtr { .. } | TyKind::Closure(_) => vec![],
            k => crate::types::contents(&k),
        };
        parts
            .into_iter()
            .any(|p| self.holds_literal_iface(p, depth + 1))
    }

    /// `h`, a value that holds one of a literal's own interface (a literal with getters, or an
    /// array or object of them), as an `any`: printed and written as JSON by the glue of the
    /// values it holds, as Node does (`[Getter]`, the getters' results, a setter alone left
    /// out). Any other `h` as it is.
    pub(crate) fn literal_iface_as_any(&mut self, h: hir::Expr) -> hir::Expr {
        if !self.holds_literal_iface(h.ty, 0) {
            return h;
        }
        let Some(any) = self.any_ty() else {
            return h;
        };
        self.try_coerce(h, any).unwrap_or_else(|h| h)
    }

    /// `JSON.stringify(x, …)` of a value `x` holding one of a literal's own interface: of `x as any`
    /// (`literal_iface_as_any`). `None` for other calls.
    ///
    /// `x` is tried first, and that trial's answer is remembered (`trial_memo.rs`): tried anew
    /// before each check of the call, an argument nested `n` calls deep was checked 2^n times
    /// (#4528). Inside a remembered trial, where only types are read, `JSON.stringify(x)` is a
    /// `string` once `x`'s answer is known, without `x` being checked again for the call, so each
    /// level is tried once and checked once.
    pub(super) fn json_literal_iface(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return None;
        };
        let ast::ExprKind::Ident(o) = &object.kind else {
            return None;
        };
        if prop.name != "stringify"
            || crate::global_this::global_spelling(&o.name) != "JSON"
            || !type_args.is_empty()
        {
            return None;
        }
        let first = args.first()?;
        if matches!(first.kind, ast::ExprKind::Cast { .. }) || self.is_local_name(&o.name) {
            return None;
        }
        let t = self.remembered_type(first)?;
        if self.memo_trials > 0 && args.len() == 1 && self.is_prelude_json(o) {
            let mut h = self.error_expr(span);
            h.ty = self.cx.ty.str_;
            return Some(h);
        }
        if !self.holds_literal_iface(t, 0) {
            return None;
        }
        let mut args = args.to_vec();
        args[0] = as_any(first);
        Some(self.call(callee, type_args, &args, false, exp, span))
    }

    /// The literal with `props` as the value of its own interface, its members of the types
    /// `wanted` gives them by name (none with no expected type).
    fn own_iface_object(
        &mut self,
        props: &[ast::ObjectProp],
        wanted: &[(String, TyId)],
        span: Span,
    ) -> hir::Expr {
        match self.own_iface(props, wanted, span) {
            Some(target) => self.iface_object(props, target, span),
            None => self.error_expr(span),
        }
    }

    /// The interface of a literal with `props` (module docs), as `iface_object`'s target.
    fn own_iface(
        &mut self,
        props: &[ast::ObjectProp],
        wanted: &[(String, TyId)],
        span: Span,
    ) -> Option<(DefId, Vec<TyId>, TyId)> {
        let expected = |name: &str| wanted.iter().find(|(n, _)| n == name).map(|w| w.1);
        let mut members = vec![];
        let mut fields = vec![];
        for p in props {
            let (key, value) = match p {
                ast::ObjectProp::KeyValue(k, v) => (k.clone(), Some(v)),
                ast::ObjectProp::Shorthand(k) => (k.clone(), None),
                ast::ObjectProp::Spread(e) => {
                    self.cx.error(
                        Diagnostic::error(
                            "object spread (`...x`) in an object literal with getters, setters or methods using `this` is not supported yet",
                            e.span,
                        )
                        .with_note("write the members out, or annotate the literal with an interface"),
                    );
                    return None;
                }
                ast::ObjectProp::Method(f) => {
                    self.cx.err(
                        "this method cannot be part of an object literal with getters, setters or methods using `this`",
                        f.sig.name.span,
                    );
                    return None;
                }
            };
            let dispose = value.is_some_and(|v| is_dispose(&key, v));
            let key = self.literal_key_name(key);
            let (value, is_getter, is_setter) = match written(value) {
                Written::Get(a) => (Some(a), true, false),
                Written::Set(a) => (Some(a), false, true),
                Written::Value(Some(v)) if dispose => (Some(v), false, false),
                Written::Value(Some(v)) if takes_this(v) => (Some(v), false, false),
                Written::Value(v) => {
                    // A field: its value's type, on a remembered trial (the literal checks it
                    // again; tried anew per check of a literal around it, a field nested `n`
                    // literals deep was tried 2^n times, #4528).
                    let h = match v {
                        _ if expected(&key.name).is_some() => expected(&key.name),
                        Some(v) => self.remembered_type(v),
                        None => {
                            let e =
                                super::setters::synth(ast::ExprKind::Ident(key.clone()), key.span);
                            self.remembered_type(&e)
                        }
                    };
                    let Some(ty) = h else {
                        // Reported where the literal checks it.
                        self.prop_value(&key, v, None, false);
                        return None;
                    };
                    fields.push(field(&key, ty));
                    continue;
                }
            };
            let defined = is_setter && value.is_some_and(added_setter);
            members.push(Member {
                name: key.name.clone(),
                span: key.span,
                value,
                is_getter,
                is_setter,
                defined,
            });
        }
        let n = self.bounds.len();
        let names: Vec<String> = members.iter().map(slot_name).collect();
        let place = (self.module, n, span);
        let d = match self.cx.own_iface_again(&fields, &names, place) {
            Some(d) => d,
            None => self.new_own_iface(fields, n, span),
        };
        let args: Vec<TyId> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let dyn_ty = self.cx.ty.intern(TyKind::Dyn(d, args.clone()));
        // Signatures with what is written, results unknown (`error`) until inferred.
        let error = self.cx.ty.error;
        let mut known = vec![];
        for m in &members {
            let e = m.value.expect("ICE: a method member has a value");
            let (mut params, ret) = self.written_sig(e, m)?;
            // An accessor's type is the one expected of its property, where it writes none.
            let given = expected(&m.name).filter(|_| m.is_getter || m.is_setter);
            let ret = ret.or(given.filter(|_| m.is_getter));
            if let (true, Some(t), Some(p)) = (m.is_setter, given, params.first_mut()) {
                if p.ty == error {
                    (p.ty, p.mode) = (t, self.param_mode(t));
                }
            }
            let name = slot_name(m);
            known.push(ret.is_some() || m.is_setter);
            if m.defined {
                self.cx.defined_setters.insert((d, name.clone()));
            }
            let unit = self.cx.ty.unit;
            iface_mut(self.cx, d).methods.push(IfaceMethod {
                name,
                span: m.span,
                params,
                ret: ret.unwrap_or(if m.is_setter { unit } else { error }),
                mut_this: false,
                default: None,
                is_getter: m.is_getter,
                generics: Generics::default(),
                throws: None,
                rest: written_rest(e),
            });
        }
        // Named with what is known for the diagnostics of the trials, again once it is all known.
        self.name_own_iface(d);
        // Rounds of trials until no result type is learned.
        loop {
            let mut learned = false;
            for (k, m) in members.iter().enumerate() {
                if known[k] {
                    continue;
                }
                let e = m.value.expect("ICE: a method member has a value");
                if let Some(ret) = self.trial_result(e, d, k, dyn_ty) {
                    iface_mut(self.cx, d).methods[k].ret = ret;
                    known[k] = true;
                    learned = true;
                }
            }
            if !learned {
                break;
            }
        }
        if let Some(k) = known.iter().position(|k| !k) {
            // Checked for real, to report what keeps it from being known.
            let diags = self.cx.diags.len();
            let e = members[k].value.expect("ICE: a method member has a value");
            let exp = self.member_fn_type(d, k, dyn_ty, takes_this(e));
            let saved = self.method_this.replace((e.span, dyn_ty));
            self.expr(e, Some(exp), Want::Move);
            self.method_this = saved;
            if self.cx.diags.len() == diags {
                let what = if members[k].is_getter {
                    "getter"
                } else {
                    "method"
                };
                self.cx.error(
                    Diagnostic::error(
                        format!("the result type of {what} `{}` cannot be inferred: it depends on its own result through `this`", members[k].name),
                        members[k].span,
                    )
                    .with_note(format!("write it: `{}(): T`", members[k].name)),
                );
            }
            return None;
        }
        // A setter without a written type takes its getter's.
        for (k, m) in members.iter().enumerate() {
            if !m.is_setter || !self.cx.ty.has_error(iface_param(self.cx, d, k)) {
                continue;
            }
            let getter = members.iter().position(|g| g.is_getter && g.name == m.name);
            let Some(g) = getter else {
                self.cx.err(
                    format!(
                        "the parameter of setter `{}` needs a type: the literal has no getter `{}`",
                        m.name, m.name
                    ),
                    m.span,
                );
                return None;
            };
            let t = self.cx.iface(d).map_or(error, |i| i.methods[g].ret);
            let mode = self.param_mode(t);
            let p = &mut iface_mut(self.cx, d).methods[k].params[0];
            p.ty = t;
            p.mode = mode;
        }
        self.name_own_iface(d);
        self.cx.own_iface_made(d);
        Some((d, args, dyn_ty))
    }

    /// The written parameter types of method `e` (member `m`) and its written result, if any.
    #[allow(clippy::type_complexity)] // the parameters and the result
    fn written_sig(&mut self, e: &ast::Expr, m: &Member) -> Option<(Vec<ParamSig>, Option<TyId>)> {
        let mut params = vec![];
        let error = self.cx.ty.error;
        type Written<'p> = (
            &'p ast::Ident,
            Option<&'p ast::TypeExpr>,
            Option<(&'p ast::Expr, bool)>,
            bool,
        );
        let (ps, ret, is_async): (Vec<Written>, _, _) = match &e.kind {
            ast::ExprKind::Arrow {
                params,
                ret,
                is_async,
                ..
            } => (
                params
                    .iter()
                    .map(|p| {
                        (
                            &p.name,
                            p.ty.as_deref(),
                            p.default.as_deref().map(|d| (d, p.optional)),
                            p.rest,
                        )
                    })
                    .collect(),
                ret.as_deref(),
                *is_async,
            ),
            ast::ExprKind::Function(f) => (
                f.sig
                    .params
                    .iter()
                    .map(|p| {
                        (
                            &p.name,
                            Some(&p.ty),
                            p.default.as_deref().map(|d| (d, p.optional)),
                            p.rest,
                        )
                    })
                    .collect(),
                f.sig.ret.as_ref(),
                false,
            ),
            _ => (vec![], None, false),
        };
        for (name, ty, default, rest) in ps {
            if ast::is_method_this(name) {
                continue;
            }
            let t = match ty {
                Some(t) => self.resolve(t),
                // A setter's parameter may take its getter's type (after inference).
                None if m.is_setter => error,
                None => {
                    self.cx.error(
                        Diagnostic::error(
                            format!("parameter `{}` of method `{}` needs a type: the object literal has no expected type", name.name, m.name),
                            name.span,
                        )
                        .with_note("write its type, or annotate the literal with an interface that declares the method"),
                    );
                    return None;
                }
            };
            let mode = self.param_mode(t);
            // An arrow's rest parameter (a function's has it from the parser): no arguments
            // left over are an empty array.
            let empty;
            let default = match default {
                None if rest => {
                    let at = Span::new(name.span.file, name.span.hi, name.span.hi);
                    empty = ast::Expr {
                        id: ast::NodeId(u32::MAX),
                        kind: ast::ExprKind::Array(vec![]),
                        span: at,
                    };
                    Some((&empty, false))
                }
                d => d,
            };
            // Calls through the interface pass every argument, so they take the defaults.
            let default = default.map(|d| {
                let fname = format!("{{}}.{}", m.name);
                crate::body::defaults::literal_method_default(self.cx, self.module, d, t, &fname)
            });
            params.push(ParamSig {
                name: name.name.clone(),
                span: name.span,
                ty: t,
                mode,
                default,
            });
        }
        let ret = ret.map(|t| {
            let r = self.resolve(t);
            match (is_async, self.cx.ty.promise_payload(r)) {
                (true, None) => self.closure_ret_annotation(t, true),
                _ => r,
            }
        });
        Some((params, ret))
    }

    /// How an interface method takes a parameter of type `t`.
    fn param_mode(&mut self, t: TyId) -> PassMode {
        match self.cx.is_copy(t) {
            true => PassMode::Copy,
            false => PassMode::Borrow,
        }
    }

    /// The function type member `k` of interface `d` is checked against, its result unknown
    /// unless inferred, after a `this` parameter (`dyn_ty`) when it uses `this`.
    fn member_fn_type(&mut self, d: DefId, k: usize, dyn_ty: TyId, this: bool) -> TyId {
        let m = self.cx.iface(d).map(|i| i.methods[k].clone());
        let Some(m) = m else {
            return self.cx.ty.error;
        };
        let params = this
            .then_some(dyn_ty)
            .into_iter()
            .chain(m.params.iter().map(|p| p.ty))
            .collect();
        let throws = self.cx.ty.error;
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret: m.ret,
            throws,
            rest: m.rest,
        })
    }

    /// The result type of member `k` (method `e`) of interface `d`, checked on trial; `None`
    /// while it is not known (it reads a member whose type is not known yet, or has errors).
    fn trial_result(&mut self, e: &ast::Expr, d: DefId, k: usize, dyn_ty: TyId) -> Option<TyId> {
        let exp = self.member_fn_type(d, k, dyn_ty, takes_this(e));
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let temps = self.call_temps.len();
        let saved = self.method_this.replace((e.span, dyn_ty));
        self.cx.rec.keeping_tries += 1;
        let h = self.expr(e, Some(exp), Want::Move);
        self.cx.rec.keeping_tries -= 1;
        self.method_this = saved;
        let failed = mark.own_failed(self.cx);
        mark.rollback_keeping_bodies(self.cx);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        let ret = match self.cx.ty.kind(h.ty) {
            TyKind::FnPtr { ret, .. } => *ret,
            _ => return None,
        };
        (!failed && !self.cx.ty.has_error(ret)).then_some(ret)
    }

    /// A fresh interface with `fields` over the `n` generic params in scope.
    fn new_own_iface(&mut self, fields: Vec<FieldInfo>, n: usize, span: Span) -> DefId {
        let mut generics = Generics::default();
        for i in 0..n {
            generics.push(&format!("T{i}"));
        }
        let info = IfaceInfo {
            name: "{}".into(),
            qual_name: "{}".into(),
            module: self.module,
            span,
            generics,
            fields,
            methods: vec![],
            parents: vec![],
            decl: Default::default(),
        };
        let d = self.cx.alloc_def(span, DefInfo::Iface(Box::new(info)));
        self.cx.literal_ifaces.insert(d);
        d
    }

    /// Is `t` the interface of an object literal with no expected type?
    pub(super) fn own_literal_iface(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Dyn(d, _) if self.cx.literal_ifaces.contains(d))
    }

    /// `o.m` read as a value, where `m` is a method of an object literal using `this`: reported.
    pub(super) fn detached_literal_method(&mut self, prop: &ast::Ident, span: Span) -> hir::Expr {
        self.cx.error(
            Diagnostic::error(
                format!("the method `{}` uses `this`, so it cannot be read as a value", prop.name),
                span,
            )
            .with_note("TypeScript allows this, but `this` is then the object the function is called on, if any (`undefined` for a plain call, which throws a TypeError in strict mode)")
            .with_note(format!("call the method on its object, or wrap the call in an arrow function: `(...) => o.{}(...)`", prop.name)),
        );
        self.error_expr(span)
    }

    /// Names interface `d` (over the generic parameters in scope) as TypeScript shows the
    /// literal's type, with the members known so far (`Ctx::display_literal_iface`).
    fn name_own_iface(&mut self, d: DefId) {
        let args: Vec<TyId> = (0..self.bounds.len() as u32)
            .map(|i| self.cx.ty.param(i))
            .collect();
        let t = self.cx.ty.intern(TyKind::Dyn(d, args));
        let name = self.cx.display(t);
        let i = iface_mut(self.cx, d);
        i.name.clone_from(&name);
        i.qual_name = name;
    }
}

/// The name of the interface's method for member `m`.
fn slot_name(m: &Member) -> String {
    match m.is_setter {
        true => format!("set {}", m.name),
        false => m.name.clone(),
    }
}

/// Is `e` the setter `crate::defined_accessors` adds to a getter-only property?
fn added_setter(e: &ast::Expr) -> bool {
    matches!(&e.kind, ast::ExprKind::Arrow { params, .. }
        if params.first().is_some_and(|p| p.name.name == crate::defined_accessors::ADDED_SETTER_PARAM))
}

/// Does method `e` end in a rest parameter (`...xs: T[]`)?
fn written_rest(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Arrow { params, .. } => params.last().is_some_and(|p| p.rest),
        ast::ExprKind::Function(f) => f.sig.params.last().is_some_and(|p| p.rest),
        _ => false,
    }
}

/// Field `key` of type `ty`, as a literal's value gives it.
fn field(key: &ast::Ident, ty: TyId) -> FieldInfo {
    FieldInfo {
        name: key.name.clone(),
        ty,
        declared: ty,
        span: key.span,
        readonly: false,
        optional: false,
        has_default: false,
        default: None,
        default_throws: vec![],
        private_to: None,
        weak: false,
        declared_only: false,
    }
}

/// The parameter type of setter `k` of interface `d`.
fn iface_param(cx: &crate::ctx::Ctx, d: DefId, k: usize) -> TyId {
    cx.iface(d)
        .and_then(|i| i.methods[k].params.first())
        .map_or(cx.ty.error, |p| p.ty)
}

fn iface_mut<'c, 'm>(cx: &'c mut crate::ctx::Ctx<'m>, d: DefId) -> &'c mut IfaceInfo<'m> {
    match &mut cx.info[d.0 as usize] {
        DefInfo::Iface(i) => i,
        _ => panic!("ICE: def {d:?} is not an interface"),
    }
}

/// `e as any`.
fn as_any(e: &ast::Expr) -> ast::Expr {
    let any = ast::Ident {
        name: "any".to_string(),
        span: e.span,
    };
    let ty = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![any],
            args: vec![],
        },
        span: e.span,
    };
    let expr = Box::new(e.clone());
    super::setters::synth(
        ast::ExprKind::Cast {
            expr,
            ty: Box::new(ty),
        },
        e.span,
    )
}

/// Is `p` a method (not an accessor) that uses `this`?
/// Is `k: v` a `[Symbol.dispose]()` or `[Symbol.asyncDispose]()` method? It is a method of the
/// literal's interface also without `this`: no object type has a field of such a name.
fn is_dispose(k: &ast::Ident, v: &ast::Expr) -> bool {
    matches!(v.kind, ast::ExprKind::Arrow { .. })
        && [DISPOSE, ASYNC_DISPOSE].contains(&k.name.as_str())
}

fn is_this_method(p: &ast::ObjectProp) -> bool {
    matches!(p, ast::ObjectProp::KeyValue(_, v) if matches!(written(Some(v)), Written::Value(Some(v)) if takes_this(v)))
}
