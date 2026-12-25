//! Member reads and calls on an `any` (phase 1b of #924; hir_encodings.md "any and
//! unknown"): `x.f`, `x[k]`, `x.m(args)` and `x(args)` become `Intrinsic::AnyGet`,
//! `AnyIndex`, `AnyCall` and `AnyApply`, which lowering sends through the descriptor of the
//! value held. Arguments are boxed; results are `any`. On an `unknown` they are errors until
//! it is narrowed, as in TypeScript.

use super::setters::synth;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;
use velt_syntax::js_number;

use crate::any::Dynamic;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Intrinsic, Lit, Nothing, TyId, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// A member of an `any` is read, called or written here: lowering adds the member slots
    /// (`Program::dyn_members`). Std code counts as a program's own does: its bodies are checked
    /// once they are live (`lazy_std`), and a std function that reads a member of a value it
    /// holds as `any` needs the slots as much (#2578). The modules lowering calls into by name
    /// (`lazy_std::called_by_name`: the `any` hooks, `Proxy` and `Reflect`, the prelude, ...)
    /// don't count, but their test files do: their dynamic operations run for an operation of
    /// the program's own code on an `any`, which counts there (`proxy.rs`, `any_text.rs`).
    /// Nor does the module whose reads only a program with an own `toJSON` runs, which counts when
    /// that is found (`lazy_std::OWN_JSON_MODULE`).
    pub(crate) fn note_dyn_members(&mut self) {
        let m = &self.cx.modules[self.module];
        if m.path == crate::body::lazy_std::OWN_JSON_MODULE {
            return;
        }
        let by_name = crate::body::lazy_std::called_by_name(&m.path) && !m.path.ends_with(".test");
        if !m.is_std || !by_name {
            self.cx.note_dyn_members(self.body_def);
        }
    }

    /// The receiver `obj` of a dynamic member access (`member`: the member read or called,
    /// `Some(None)` for a computed key, `None` for a call of `obj` itself): `Ok(any type)` for an `any` (and a `Function`
    /// called), `Err(obj)` for anything else. An `unknown`, an `object` and a member of a
    /// `Function` report their error and give `Ok(None)`.
    pub(super) fn dynamic_receiver(
        &mut self,
        obj: hir::Expr,
        member: Option<Option<&str>>,
    ) -> Result<(hir::Expr, Option<TyId>), hir::Expr> {
        let d = match self.cx.dynamic(obj.ty) {
            None => return Err(obj),
            Some(d) => d,
        };
        // Every function has these two: the `any` read answers them (fn_shapes.rs).
        let fn_own = d == Dynamic::Function && matches!(member, Some(Some("name" | "length")));
        match (d, member) {
            (Dynamic::Unknown, _) => {
                self.unknown_use_error(obj.span);
                Ok((obj, None))
            }
            (Dynamic::Object | Dynamic::Function, Some(m)) if !fn_own => {
                self.narrow_dynamic_error(d, m, obj.span);
                Ok((obj, None))
            }
            (Dynamic::Object, _) => {
                self.cx.error(
                    Diagnostic::error("an `object` value is not callable", obj.span)
                        .with_note("narrow it with `typeof x === \"function\"` or convert it with `as Function` first"),
                );
                Ok((obj, None))
            }
            (Dynamic::Any | Dynamic::Function, _) => {
                let mut obj = obj;
                set_place_mode(&mut obj, UseMode::Borrow);
                let any = match d {
                    Dynamic::Function => self.any_ty(),
                    _ => Some(self.cx.ty.without_fallbacks(obj.ty, false)),
                };
                self.note_dyn_members();
                Ok((obj, any))
            }
        }
    }

    /// A member `m` of an `object` / `Function` value: TypeScript allows only the members of
    /// `Object.prototype` (and `Function.prototype`), which Velt does not have yet.
    pub(crate) fn narrow_dynamic_error(&mut self, d: Dynamic, m: Option<&str>, span: Span) {
        const OBJECT: &[&str] = &[
            "constructor",
            "hasOwnProperty",
            "isPrototypeOf",
            "propertyIsEnumerable",
            "toLocaleString",
            "toString",
            "valueOf",
        ];
        const FUNCTION: &[&str] = &["apply", "bind", "call", "length", "name"];
        let n = d.name();
        let Some(m) = m else {
            self.cx.error(
                Diagnostic::error(format!("the members of {} `{n}` value are unknown", d.article()), span)
                    .with_note("narrow it with `typeof` or `instanceof` first, or convert it with `as T` (checked at run time)"),
            );
            return;
        };
        let known = OBJECT.contains(&m) || (d == Dynamic::Function && FUNCTION.contains(&m));
        let diag = if known {
            Diagnostic::error(
                format!(
                    "`{m}` of {} `{n}` value is not supported yet (#926)",
                    d.article()
                ),
                span,
            )
            .with_note("convert the value to a typed one first (`x as T`, checked at run time)")
        } else {
            Diagnostic::error(format!("property `{m}` does not exist on type `{n}`"), span)
                .with_note("narrow it with `typeof` or `instanceof` first, or convert it with `as T` (checked at run time)")
        };
        self.cx.error(diag);
    }

    /// Is `t` a symbol (also a `unique symbol`) or `string | symbol`, a key that may name a
    /// record's symbol table (std/lang/record/symbols.velt)?
    pub(crate) fn symbolic_key_type(&mut self, t: TyId) -> bool {
        let w = self.cx.widened(t);
        matches!(self.cx.ty.kind(w), TyKind::Symbol) || self.string_or_symbol(t)
    }

    /// Is `t` a union of strings, numbers and symbols with a number and a string or symbol
    /// member (`PropertyKey`, `"a" | 1 | symbol`)? A record takes such a key as a
    /// `string | symbol`, a number as its string ([`Self::property_key_of`]).
    pub(crate) fn number_property_key(&mut self, t: TyId) -> bool {
        let Some(members) = self.cx.union_members(t) else {
            return false;
        };
        let (str_, f64_) = (self.cx.ty.str_, self.cx.ty.f64);
        let (mut num, mut other) = (false, false);
        for m in members {
            let w = self.cx.widened(m);
            if w == f64_ || self.cx.ty.is_numeric(w) {
                num = true;
            } else if w == str_ || matches!(self.cx.ty.kind(w), TyKind::Symbol) {
                other = true;
            } else {
                return false;
            }
        }
        num && other
    }

    /// The checked key `h` (a [`Self::number_property_key`]) as a `string | symbol`, as
    /// JavaScript's `ToPropertyKey` makes it: `typeof k === "symbol" ? k : String(k)`, so a
    /// number is its string (`rec[1]` is `rec["1"]`).
    pub(crate) fn property_key_of(&mut self, h: hir::Expr) -> hir::Expr {
        let span = h.span;
        let members = self.cx.union_members(h.ty).unwrap_or_default();
        let symbol = members.iter().any(|&m| {
            let w = self.cx.widened(m);
            matches!(self.cx.ty.kind(w), TyKind::Symbol)
        });
        self.with_temp("<key>", h, span, span, |cx, k| {
            let syn = |kind| synth(kind, span);
            let text = syn(ast::ExprKind::Call {
                callee: Box::new(syn(ast::ExprKind::Ident(ast::Ident {
                    name: "String".into(),
                    span,
                }))),
                type_args: vec![],
                args: vec![k.clone()],
                optional: false,
            });
            if !symbol {
                return cx.expr(&text, None, Want::Move);
            }
            let test = syn(ast::ExprKind::Binary {
                op: ast::BinaryOp::StrictEq,
                lhs: Box::new(syn(ast::ExprKind::Unary {
                    op: ast::UnaryOp::TypeOf,
                    expr: Box::new(k.clone()),
                })),
                rhs: Box::new(syn(ast::ExprKind::Lit(ast::Lit::Str("symbol".into())))),
            });
            let cond = syn(ast::ExprKind::Cond {
                cond: Box::new(test),
                then: Box::new(k.clone()),
                els: Box::new(text),
            });
            cx.expr(&cond, None, Want::Move)
        })
    }

    /// Is `t` a union of strings and symbols (`string | symbol`, a proxy trap's key)? Such a
    /// key goes through `any`: a string names a member, and a symbol known only at run time
    /// stops the program with a `TypeError` (not supported yet), never a wrong member.
    pub(crate) fn string_or_symbol(&mut self, t: TyId) -> bool {
        let Some(members) = self.cx.union_members(t) else {
            return false;
        };
        let str_ = self.cx.ty.str_;
        let mut symbol = false;
        for m in members {
            let w = self.cx.widened(m);
            if matches!(self.cx.ty.kind(w), TyKind::Symbol) {
                symbol = true;
            } else if w != str_ {
                return false;
            }
        }
        symbol
    }

    /// The key `name` as a string literal.
    pub(super) fn key_lit(&mut self, name: &str, span: Span) -> hir::Expr {
        let ty = self.cx.ty.str_;
        self.mk(H::Lit(Lit::Str(name.to_string())), ty, span)
    }

    /// `obj.name` / `obj["name"]` on an `any`: `Err(obj)` when `obj` is not dynamic.
    pub(super) fn dynamic_get_plain(
        &mut self,
        obj: hir::Expr,
        name: &str,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // `x.constructor`: the object of the class `x` holds (`ctor_objects.rs`).
        let obj = match name == "constructor" && want != Want::BorrowMut {
            true => match self.dynamic_constructor(obj, span) {
                Ok(h) => return Ok(h),
                Err(obj) => obj,
            },
            false => obj,
        };
        let promise_member = self.promise_member_named(name, &obj);
        let (obj, any) = self.dynamic_receiver(obj, Some(Some(name)))?;
        let Some(any) = any else {
            return Ok(self.error_expr(span));
        };
        if want == Want::BorrowMut {
            self.dynamic_write_error(span);
            return Ok(self.error_expr(span));
        }
        let key = self.key_lit(name, span);
        if promise_member {
            let get = |s: &mut Self, held| s.any_op(Intrinsic::AnyGet, vec![held, key], any, span);
            return Ok(self.promise_member_get(obj, name, any, span, get));
        }
        Ok(self.any_op(Intrinsic::AnyGet, vec![obj, key], any, span))
    }

    /// `obj[index]` on an `any`: a string key reads the member it names, a number key the
    /// element, an `any` key either by its `typeof` at run time.
    pub(super) fn dynamic_index_plain(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // `o[p as keyof T]` reads the key `p` holds: the assertion converts nothing, and an
        // `any` takes any key.
        let index = match &index.kind {
            ast::ExprKind::Cast { expr, ty }
                if matches!(ty.kind, ast::TypeExprKind::KeyOf(_))
                    && self.cx.dynamic(obj.ty).is_some() =>
            {
                &**expr
            }
            _ => index,
        };
        self.note_index_forward(&obj, index, span);
        let key = match &index.kind {
            ast::ExprKind::Lit(ast::Lit::Str(k)) => Some(k.as_str()),
            _ => None,
        };
        let (obj, any) = self.dynamic_receiver(obj, Some(key))?;
        // A symbol constant (`o[KEY]`, `o[Symbol.iterator]`) names the member it keys.
        if let Some(name) = self.symbol_key_of(index) {
            let Some(any) = any else {
                return Ok(self.error_expr(span));
            };
            if want == Want::BorrowMut {
                self.dynamic_write_error(span);
                return Ok(self.error_expr(span));
            }
            let key = self.key_lit(&name, index.span);
            let own = super::dynamic_write::own_symbol_key(&name);
            if !self.uses_proxy() && !own {
                return Ok(self.any_op(Intrinsic::AnyGet, vec![obj, key], any, span));
            }
            // A proxy's `get` trap sees the symbol itself (`anyGetSym`), and so does a record's
            // table of symbol keys (`anyGetSymPlain`, #5353).
            let sym = self.expr(index, None, Want::Borrow);
            return Ok(self.any_symbol_get((obj, key, sym), any, span));
        }
        let k = self.expr(index, None, Want::Borrow);
        let Some(any) = any else {
            return Ok(self.error_expr(span));
        };
        if want == Want::BorrowMut {
            self.dynamic_write_error(span);
            return Ok(self.error_expr(span));
        }
        if self.cx.ty.is_bottom(k.ty) {
            return Ok(self.bottom_operand(vec![obj], k, span));
        }
        let str_ = self.cx.ty.str_;
        let f64_ = self.cx.ty.f64;
        let kt = self.cx.widened(k.ty);
        if self.cx.dynamic(k.ty) == Some(Dynamic::Any) || kt == str_ {
            let k = if kt == str_ { self.coerce(k, str_) } else { k };
            return Ok(self.any_op(Intrinsic::AnyGet, vec![obj, k], any, span));
        }
        if self.cx.ty.is_numeric(kt) {
            let k = self.coerce_number(k, f64_);
            return Ok(self.any_op(Intrinsic::AnyIndex, vec![obj, k], any, span));
        }
        // A plain `symbol` key needs `Proxy`'s helpers (velt/lang/hooks/proxy), which a program
        // loads with `Proxy` or `Reflect`.
        if self.string_or_symbol(k.ty) || (self.uses_proxy() && self.symbolic_key_type(k.ty)) {
            let k = self.coerce(k, any);
            if self.uses_proxy() {
                // A proxy's `get` trap and a record's symbol table see the symbol.
                self.note_computed_read(span);
                let call = hooks::any_get_key(ty::Any::of(obj), ty::Any::of(k));
                return Ok(call.emit(self, any, span));
            }
            return Ok(self.any_op(Intrinsic::AnyGet, vec![obj, k], any, span));
        }
        // A key of a type parameter's keys (`K extends keyof T`): its string.
        let k = match self.generic_key_string(k, str_) {
            Ok(s) => return Ok(self.any_op(Intrinsic::AnyGet, vec![obj, s], any, span)),
            Err(k) => k,
        };
        let tn = self.cx.display(k.ty);
        self.cx.error(
            Diagnostic::error(
                format!("indexing an `any` with a `{tn}` key is not supported yet (#924)"),
                index.span,
            )
            .with_note("use a `string` or `number` key"),
        );
        Ok(self.error_expr(span))
    }

    /// `recv.name(args)` on an `any`: `Err(recv)` when `recv` is not dynamic.
    pub(super) fn dynamic_method_call_plain(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.cx.dynamic(recv.ty) == Some(Dynamic::Function) {
            if let Some(h) = self.function_call_apply(&recv, prop, args, span) {
                return Ok(h);
            }
        }
        // A string's `replace` with a pattern of type `any` (`any_pattern_call`): its function's
        // parameters need no types either.
        let text = matches!(&recv.kind, H::ToDyn { expr, .. } if expr.ty == self.cx.ty.str_);
        let overloaded = self.is_overload_any(&recv, span);
        let proxy = matches!(&recv.kind, H::Local(l, _) if self.f.proxy_consts.contains(l));
        let typed_callbacks = (text || overloaded || proxy)
            || self.narrowed_dynamic_instance(&recv)
            || self.read_from_any_caught(&recv);
        let promise_member = self.promise_member_named(&prop.name, &recv);
        let (recv, any) = self.dynamic_receiver(recv, Some(Some(&prop.name)))?;
        let Some(any) = any else {
            self.check_args_loose(args);
            return Ok(self.error_expr(span));
        };
        // `xs.join(sep)`: an array held is joined as `Array.prototype.join` does (issue #1462).
        if prop.name == "join" && args.len() <= 1 && !self.cx.scopes[self.module].is_std {
            self.note_dyn_members();
            let recv = self.share_if_place(recv);
            return Ok(self.with_temp("<list>", recv, span, span, |lw, v| {
                let site = super::any_text::text_site_arg(span);
                let call = match args.first() {
                    Some(sep) => {
                        let sep = ty::Any::of(sep.clone());
                        hooks::any_join_method(ty::Any::of(v.clone()), sep, site)
                    }
                    // None written is not `undefined`: another value's own `join` gets none (#3812).
                    None => hooks::any_join_none(ty::Any::of(v.clone()), site),
                };
                lw.text_helper_call(call, span)
            }));
        }
        let user = !self.cx.scopes[self.module].is_std;
        if user {
            let names = &mut self.cx.method_facts.call_names;
            names.insert(prop.name.clone());
        }
        let key = self.key_lit(&prop.name, prop.span);
        let text = format!("{}.{}", self.callee_text(&recv), prop.name);
        let text = self.key_lit(&text, span);
        if user && prop.name == "apply" && self.apply_reads_list(args) {
            return Ok(self.any_apply_method(recv, key, text, args, any, span));
        }
        let (outer, was) = (self.any_callback, self.overload_any.callbacks);
        self.overload_any.callbacks = overloaded;
        let boxed = self.dynamic_args(args, any, typed_callbacks);
        (self.any_callback, self.overload_any.callbacks) = (outer, was);
        let Some(boxed) = boxed else {
            return Ok(self.error_expr(span));
        };
        let (recv, boxed, stmts) = self.range_checked(recv, (&prop.name, args), boxed, span);
        self.note_any_call();
        let call = move |s: &mut Self, recv, boxed: Vec<hir::Expr>| {
            let mut all = vec![recv, key, text];
            all.extend(boxed);
            s.any_call_op(Intrinsic::AnyCall, all, any, span)
        };
        if promise_member {
            return Ok(self.promise_member_call(recv, &prop.name, boxed, any, span, call));
        }
        let h = call(self, recv, boxed);
        Ok(self.with_temps_value(stmts, h))
    }

    /// Is `recv` read out of a `catch` variable that calls through `any` may have made an `any`
    /// (`Frame::any_caught`)? `e.items.map((i) => …)` compiles where the variable has the type of
    /// what the `try` throws itself, so the arrow takes `any` parameters here.
    fn read_from_any_caught(&self, recv: &hir::Expr) -> bool {
        let mut inner = recv;
        while !self.f.any_caught.is_empty() {
            inner = match &inner.kind {
                H::Local(l, _) => return self.f.any_caught.contains(l),
                H::Downcast(x) => x.as_ref(),
                H::Call {
                    callee:
                        hir::Callee::Intrinsic(
                            Intrinsic::AnyGet
                            | Intrinsic::AnyIndex
                            | Intrinsic::AnyCall
                            | Intrinsic::AnyTo
                            | Intrinsic::Share,
                        ),
                    args,
                } if !args.is_empty() => &args[0],
                H::Block(hir::Block { value: Some(v), .. }) => v.as_ref(),
                _ => return false,
            };
        }
        false
    }

    /// Is `recv` a variable declared `object` or `unknown` that a test narrowed to an instance
    /// of a generic class or to an array (`x instanceof Map`, `Array.isArray(x)`), which it is
    /// read as an `any` for? TypeScript types it `Map<any, any>` / `any[]`, so an arrow passed
    /// to its method takes `any` parameters there (`raw.forEach((v, k) => …)`), where on an
    /// `any` it needs them written.
    fn narrowed_dynamic_instance(&self, recv: &hir::Expr) -> bool {
        // The read of a narrowed `object` / `unknown` is the value it holds, checked (`AnyTo`)
        // of a share of the variable (`downcast_narrowed`). The result of an array method that
        // returns an array (`u.filter(…)` in `u.filter(…).map(…)`) is TypeScript's `any[]`
        // again when its receiver is one.
        let mut inner = recv;
        for _ in 0..16 {
            inner = match &inner.kind {
                H::Downcast(x) => x.as_ref(),
                H::Call {
                    callee: hir::Callee::Intrinsic(Intrinsic::AnyTo | Intrinsic::Share),
                    args,
                } if args.len() == 1 => &args[0],
                H::Block(b) => match &b.value {
                    Some(v) => v.as_ref(),
                    None => return false,
                },
                H::Call {
                    callee: hir::Callee::Intrinsic(Intrinsic::AnyCall),
                    args,
                } => match args.get(1).map(|k| &k.kind) {
                    Some(H::Lit(Lit::Str(name))) if ARRAY_RESULTS.contains(&name.as_str()) => {
                        &args[0]
                    }
                    _ => return false,
                },
                _ => break,
            };
        }
        let H::Local(l, _) = &inner.kind else {
            return false;
        };
        let declared = self.cx.dynamic(self.local_ty(*l));
        matches!(declared, Some(Dynamic::Object | Dynamic::Unknown))
            && (self.narrowed_class(*l)).is_some_and(|t| self.cx.dynamic(t) == Some(Dynamic::Any))
    }

    /// `f.call(thisArg, ...args)` and `f.apply(thisArg, list)` of a `Function` `f`: the call
    /// `f(...args)` when `thisArg` is `null` or `undefined` (or left out). A Velt function value
    /// has no `this` of its own to set (an arrow ignores it in JavaScript too), so another
    /// `thisArg` stops with a `TypeError` naming #926 rather than calling the function without
    /// it. `f` and `thisArg` are evaluated once, in order, before the arguments. `f.bind(thisArg)`
    /// without arguments to fix is a new function forwarding to `f`, under the same rule. `None`
    /// for other members.
    fn function_call_apply(
        &mut self,
        f: &hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        if !matches!(prop.name.as_str(), "call" | "apply" | "bind") {
            return None;
        }
        let bind = prop.name == "bind";
        // `f.bind(thisArg, ...args)` in a program with function expressions taking `this`:
        // the member call through `any`, which such a function answers (std/lang/this_fn/index.velt).
        if bind && args.len() > 1 && self.cx.loads_adt(velt_common::std_hook!(this_fn)) {
            let any = self.any_ty()?;
            let key = self.key_lit(&prop.name, prop.span);
            let text = format!("{}.{}", self.callee_text(f), prop.name);
            let text = self.key_lit(&text, span);
            let mut all = vec![f.clone(), key, text];
            all.extend(self.dynamic_args(args, any, false)?);
            return Some(self.any_call_op(Intrinsic::AnyCall, all, any, span));
        }
        let (this, rest) = match args.split_first() {
            Some((this, _)) if matches!(this.kind, ast::ExprKind::Spread(_)) => return None,
            Some((this, rest)) => (Some(this), rest),
            None => (None, args),
        };
        // `f.apply(thisArg, null)` / `undefined`: no arguments, as in JavaScript.
        let no_list = |l: &ast::Expr| {
            matches!(
                l.kind,
                ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined)
            )
        };
        let rest = match (prop.name.as_str(), rest) {
            ("apply", [l]) if no_list(l) => &[],
            _ => rest,
        };
        let given = rest;
        let rest = match (prop.name.as_str(), rest) {
            ("call", _) => rest.to_vec(),
            ("apply" | "bind", []) => vec![],
            ("apply", [list]) => {
                let spread = ast::ExprKind::Spread(Box::new(list.clone()));
                vec![super::setters::synth(spread, list.span)]
            }
            _ => return None,
        };
        let any = self.any_ty()?;
        // `f.bind(thisArg)` without arguments to fix: a new function forwarding to `f`, an
        // `any` (`fn_bind.rs`).
        let bound = |s: &mut Self, f: hir::Expr| s.bound_dynamic(f, any, span);
        let Some(this) = this else {
            // `f.call()` / `f.apply()` / `f.bind()`: `this` is `undefined`.
            return match bind {
                true => Some(bound(self, f.clone())),
                false => self.dynamic_apply(f.clone(), &rest, span).ok(),
            };
        };
        let mut stmts = vec![];
        let f = self.hoist_dynamic(f.clone(), &mut stmts);
        let held = f.clone();
        let t = self.expr(this, Some(any), Want::Borrow);
        if self.cx.ty.is_bottom(t.ty) && t.ty != self.cx.ty.never {
            return Some(t);
        }
        let t = self.share_if_place(t);
        let t = self.coerce(t, any);
        let t = self.hoist_dynamic(t, &mut stmts);
        let call = match bind {
            true => bound(self, f),
            false => self.dynamic_apply(f, &rest, span).ok()?,
        };
        let null = self.dynamic_nothing(Nothing::Null, any, span);
        let b = self.cx.ty.bool_;
        let nullish = self.intrinsic(Intrinsic::AnyLooseEq, vec![t.clone(), null], b, span);
        let msg = format!(
            "TypeError: `{}` with a `this` other than `null` or `undefined` is not supported yet (#926): a function value has no `this`",
            prop.name
        );
        let msg = self.key_lit(&msg, span);
        let never = self.cx.ty.never;
        let stop = match self.cx.loads_adt(velt_common::std_hook!(this_fn)) {
            // A program with function expressions taking `this` (std/lang/this_fn/index.velt): the member
            // call `f.call(thisArg, ...)` through `any`, which such a function answers.
            true => {
                let key = self.key_lit(&prop.name, prop.span);
                let text =
                    self.key_lit(&format!("{}.{}", self.callee_text(&held), prop.name), span);
                let boxed = self.dynamic_args(given, any, false)?;
                let mut all = vec![held, key, text, t.clone()];
                all.extend(boxed);
                self.any_call_op(Intrinsic::AnyCall, all, any, span)
            }
            false => self.intrinsic(Intrinsic::Panic, vec![msg], never, span),
        };
        let kind = H::If {
            cond: Box::new(nullish),
            then: Box::new(call),
            els: Box::new(stop),
        };
        let pick = self.mk(kind, any, span);
        Some(self.with_temps_value(stmts, pick))
    }

    /// `f(args)` where `f` is an `any`: `Err(f)` when it is not dynamic.
    pub(crate) fn dynamic_apply(
        &mut self,
        f: hir::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let (f, any) = self.dynamic_receiver(f, None)?;
        let Some(any) = any else {
            self.check_args_loose(args);
            return Ok(self.error_expr(span));
        };
        let text = self.callee_text(&f);
        let text = self.key_lit(&text, span);
        let mut all = vec![f, text];
        let Some(boxed) = self.dynamic_args(args, any, false) else {
            return Ok(self.error_expr(span));
        };
        all.extend(boxed);
        self.note_any_call();
        Ok(self.any_call_op(Intrinsic::AnyApply, all, any, span))
    }

    /// The arguments of a dynamic call, each boxed as an `any` (moved into the call). With a
    /// spread (`f(a, ...xs)`), the arguments are one `any[]` built as the array literal
    /// `[a, ...xs]`, whose elements the call takes (hir_encodings.md "any and unknown").
    pub(super) fn dynamic_args(
        &mut self,
        args: &[ast::Expr],
        any: TyId,
        typed_callbacks: bool,
    ) -> Option<Vec<hir::Expr>> {
        if args
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
        {
            let span = args[0].span.to(args[args.len() - 1].span);
            let list = super::setters::synth(ast::ExprKind::Array(args.to_vec()), span);
            let arr = self.cx.ty.array(any);
            let h = self.expr(&list, Some(arr), Want::Move);
            if self.cx.ty.is_bottom(h.ty) {
                return None;
            }
            return Some(vec![self.coerce(h, arr)]);
        }
        let mut out = vec![];
        for a in args {
            if typed_callbacks && matches!(a.kind, ast::ExprKind::Arrow { .. }) {
                self.any_callback = Some(a.span);
            }
            let h = self.expr(a, Some(any), Want::Move);
            // In a `try` with a `catch`, a variable passed is shared, not moved: a `try` body that
            // moves one keeps its `catch` from taking the call's `TypeError` (catch_any.rs).
            let h = match self.f.catch_depth > 0 {
                true => self.share_if_place(h),
                false => h,
            };
            out.push(self.coerce(h, any));
        }
        Some(out)
    }

    /// How a `TypeError` names the callee `h` (`f`, `o.f`, `a[0]`, `o[k]`), as Node does.
    pub(crate) fn callee_text(&self, h: &hir::Expr) -> String {
        self.value_text(h)
            .unwrap_or_else(|| "the value".to_string())
    }

    /// [`callee_text`](Self::callee_text) of a variable, a literal or a member of one (`None`
    /// for anything else, which Node prints as source text).
    fn value_text(&self, h: &hir::Expr) -> Option<String> {
        match &h.kind {
            H::Local(l, _) => match self.f.chain_texts.iter().find(|(c, _)| c == l) {
                Some((_, text)) => Some(text.clone()),
                // A temporary (`<chain@…>`) has no name in the source.
                None => {
                    Some(self.f.locals[l.0 as usize].name.clone()).filter(|n| !n.starts_with('<'))
                }
            },
            H::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(crate::defs::DefInfo::Global(g)) => Some(g.name.clone()),
                _ => None,
            },
            H::Lit(Lit::Int(n)) => Some(n.to_string()),
            H::Lit(Lit::Float(f)) => Some(js_number(*f)),
            H::Lit(Lit::Bool(b)) => Some(b.to_string()),
            H::Unary {
                op: hir::UnOp::Neg,
                expr,
            } => match self.value_text(expr)? {
                zero if zero == "0" => Some(zero),
                t => Some(format!("-{t}")),
            },
            H::Cast(x) => self.value_text(x),
            // An element of a typed array or tuple (`arr[0]`).
            H::Index { base, index, .. } => Some(format!(
                "{}[{}]",
                self.value_text(base)?,
                self.value_text(index)?
            )),
            H::Call {
                callee: hir::Callee::Intrinsic(i @ (Intrinsic::AnyGet | Intrinsic::AnyIndex)),
                args,
            } => {
                let [o, k] = args.as_slice() else {
                    return None;
                };
                // A string key reads as a member, as Node prints it (`o["a"]`: `o.a`).
                match &k.kind {
                    H::Lit(Lit::Str(k)) if *i == Intrinsic::AnyGet => {
                        Some(format!("{}.{k}", self.callee_text(o)))
                    }
                    _ => Some(format!("{}[{}]", self.value_text(o)?, self.value_text(k)?)),
                }
            }
            _ => None,
        }
    }

    /// `s?.<rest>` on an `any` `s` bound to `l` (`mode`), the rest `r` checked on it: the whole
    /// chain is `undefined` when `s` holds `null` or `undefined`, as in JavaScript.
    pub(crate) fn dynamic_chain_match(
        &mut self,
        s: hir::Expr,
        l: hir::LocalId,
        mode: UseMode,
        r: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return self.error_expr(span);
        };
        if self.cx.ty.is_bottom(r.ty) {
            return r;
        }
        let r = self.coerce(r, any);
        let held = self.mk(H::Local(l, UseMode::Borrow), s.ty, span);
        let null = self.dynamic_nothing(Nothing::Null, any, span);
        let b = self.cx.ty.bool_;
        let nullish = self.intrinsic(Intrinsic::AnyLooseEq, vec![held, null], b, span);
        let undefined = self.dynamic_nothing(Nothing::Undefined, any, span);
        let body = self.mk(
            H::If {
                cond: Box::new(nullish),
                then: Box::new(undefined),
                els: Box::new(r),
            },
            any,
            span,
        );
        let pat = self.pat(hir::PatKind::Binding(l, mode), s.ty, span);
        let arms = vec![hir::Arm {
            pat,
            guard: None,
            body,
        }];
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, any, span)
    }

    /// The number value `h` of a numeric type as an `f64` (a key of `AnyIndex`).
    pub(super) fn coerce_number(&mut self, h: hir::Expr, f64_: TyId) -> hir::Expr {
        if h.ty == f64_ {
            return h;
        }
        let span = h.span;
        if let H::Lit(Lit::Int(n)) = h.kind {
            return self.mk(H::Lit(Lit::Float(n as f64)), f64_, span);
        }
        let base = self.cx.widened(h.ty);
        let h = self.coerce(h, base);
        if h.ty == f64_ {
            return h;
        }
        self.mk(hir::ExprKind::Cast(Box::new(h)), f64_, span)
    }
}

/// The array methods whose result is an array of the same kind (`any[]` on an `any[]`).
const ARRAY_RESULTS: &[&str] = &[
    "concat",
    "copyWithin",
    "fill",
    "filter",
    "flat",
    "flatMap",
    "map",
    "reverse",
    "slice",
    "sort",
    "splice",
    "toReversed",
    "toSorted",
    "toSpliced",
    "with",
];
