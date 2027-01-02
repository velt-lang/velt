//! Own keys and type tags (object_builtins.rs): `Object.hasOwn(o, k)` and
//! `Object.prototype.hasOwnProperty.call(o, k)` (a record's entry test, or whether `Object.keys(o)`
//! lists `k`: methods and accessors are on the prototype), and
//! `Object.prototype.toString.call(v)`, the `[object Tag]` string of each type `v` may have.

mod class_dispatch;
mod class_plans;

pub(crate) use class_dispatch::never_dynamic;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, DefId, ExprKind as H, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// `Object.prototype.m` (the prelude's `Object`), as the callee of `.call`: `m`.
    pub(super) fn object_prototype_method(&mut self, e: &ast::Expr) -> Option<String> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &e.kind
        else {
            return None;
        };
        let ast::ExprKind::Member {
            object: o,
            prop: p,
            optional: false,
        } = &object.kind
        else {
            return None;
        };
        let ast::ExprKind::Ident(ns) = &o.kind else {
            return None;
        };
        (p.name == "prototype" && self.is_prelude_object(ns)).then(|| prop.name.clone())
    }

    /// `Object.prototype.m.call(args)`.
    pub(super) fn prototype_method_call(
        &mut self,
        m: &str,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        if m == "hasOwnProperty" {
            if let Some(h) = self.any_has_own(args, span) {
                return h;
            }
        }
        if m == "toString" && self.first_arg_dynamic(args) {
            return self.object_to_string_call(args, span);
        }
        match m {
            "hasOwnProperty" if self.any_key_of_record(args) => {
                self.has_own(args, "Object.prototype.hasOwnProperty.call", span)
            }
            _ if self
                .reject_dynamic_args(&format!("Object.prototype.{m}.call"), args, span)
                .is_some() =>
            {
                self.error_expr(span)
            }
            "hasOwnProperty" => self.has_own(args, "Object.prototype.hasOwnProperty.call", span),
            "toString" => self.object_to_string_call(args, span),
            _ => {
                self.cx.err(
                    format!("`Object.prototype.{m}.call` is not supported yet"),
                    span,
                );
                self.check_args_loose(args);
                self.error_expr(span)
            }
        }
    }

    /// Is the first of `args` an `any` or an `object` (not `unknown`)?
    pub(super) fn first_arg_dynamic(&mut self, args: &[ast::Expr]) -> bool {
        args.first()
            .and_then(|a| self.trial_type(a))
            .is_some_and(|t| self.spreads_dynamic(t))
    }

    /// `Object.hasOwn(o, k)` / `Object.prototype.hasOwnProperty.call(o, k)` of an `any` or
    /// `object` `o` with a `string`, `symbol` or `string | symbol` key: the prelude's
    /// `anyHasOwn(o, k)`, which asks the value held (`None`: `o` is not one of them). A function
    /// `o`, or a function with properties, is asked the same way (an error too, whose `message` and
    /// `stack` no key list has), as an `any`: its own
    /// properties are the ones a write gave it, and every function's `length` and `name`.
    pub(super) fn any_has_own(&mut self, args: &[ast::Expr], span: Span) -> Option<hir::Expr> {
        let [o, k] = args else {
            return None;
        };
        let ot = self.trial_type(o)?;
        let ot = self.cx.ty.core(ot).unwrap_or(ot);
        // A function with properties (a callable object type) too: its `length` and `name` are
        // the function's.
        let function = matches!(
            self.cx.ty.kind(ot),
            TyKind::FnPtr { .. } | TyKind::Closure(_)
        ) || self.cx.is_callable_object(ot);
        // A key typed `any` of an object, class instance or interface value too: what it names is
        // known only at run time.
        let kt = self.trial_type(k)?;
        let any_key = self.any_key_type(kt);
        let object = match self.cx.ty.kind(ot) {
            TyKind::Adt(d, _) if self.record_args(ot).is_none() => self
                .cx
                .adt(*d)
                .is_some_and(|a| !self.cx.scopes[a.module].is_std || a.kind == AdtKind::Anon),
            TyKind::Dyn(..) => self.cx.dynamic(ot).is_none(),
            _ => false,
        };
        let error = self.is_error_class(ot);
        if !self.spreads_dynamic(ot) && !function && !error && !(any_key && object) {
            return None;
        }
        // A `string | symbol` key (a proxy trap's) is checked when it arrives.
        let wk = self.cx.widened(kt);
        let keyed = wk == self.cx.ty.str_
            || self.string_or_symbol(kt)
            || matches!(self.cx.ty.kind(wk), TyKind::Symbol)
            || any_key;
        if !keyed {
            return None;
        }
        // A function's own `prototype`: Node has one on a function declaration, not on an arrow
        // function, and the value held doesn't tell them apart. A key typed as `"prototype"`
        // (a literal, a `const` holding one, or a union of literals with it) is refused too.
        if function && self.may_be_prototype(k, kt) {
            self.cx.error(
                Diagnostic::error(
                    "testing whether a function has its own `prototype` is not supported yet",
                    k.span,
                )
                .with_note(
                    "Node answers true for a function declaration and false for an arrow function",
                ),
            );
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        }
        // The keys are listed through the value's descriptor (a record's by its methods).
        self.note_dyn_members();
        if any_key {
            // Both arguments first, then the key's conversion.
            let any = self.cx.any_type()?;
            let obj = self.expr(o, None, Want::Borrow);
            let obj = self.share_if_place(obj);
            let obj = self.coerce(obj, any);
            return Some(self.with_temp("<object>", obj, o.span, span, |cx, o| {
                let key = cx.expr(k, None, Want::Borrow);
                let key = cx.any_property_key(key);
                cx.with_temp("<name>", key, k.span, span, |cx, k| {
                    let (o, k) = (ty::Any::of(o.clone()), ty::Union::of(k.clone()));
                    let call = match cx.uses_proxy() {
                        true => hooks::any_has_own_proxy(o, k),
                        false => hooks::any_has_own(o, k),
                    };
                    call.check(cx, span)
                })
            }));
        }
        // A symbol constant names the member it keys, as in `KEY in o`; a proxy's trap sees the
        // symbol itself.
        if let Some(name) = self.symbol_const_of(k).filter(|_| self.uses_proxy()) {
            let name = synth(ast::ExprKind::Lit(ast::Lit::Str(name)), k.span);
            let (o, k) = (ty::Any::of(o.clone()), ty::Symbol::of(k.clone()));
            let call = hooks::any_has_own_sym(o, ty::Str::of(name), k);
            return Some(call.check(self, span));
        }
        let (o, k) = (ty::Any::of(o.clone()), ty::Union::of(k.clone()));
        let call = match self.uses_proxy() {
            true => hooks::any_has_own_proxy(o, k),
            false => hooks::any_has_own(o, k),
        };
        Some(call.check(self, span))
    }

    /// Are `args` a `Record<string, V>` and a key typed `any`?
    pub(super) fn any_key_of_record(&mut self, args: &[ast::Expr]) -> bool {
        let [o, k] = args else {
            return false;
        };
        let str_ = self.cx.ty.str_;
        let (ot, kt) = (self.trial_type(o), self.trial_type(k));
        ot.and_then(|t| self.record_args(t))
            .is_some_and(|r| r.0 == str_)
            && kt.is_some_and(|t| self.any_key_type(t))
    }

    /// `Object.hasOwn(r, k)` of a record and a key typed `any`: both arguments, then the key's
    /// conversion (`in_any_key.rs`).
    fn any_key_own(&mut self, o: &ast::Expr, k: &ast::Expr, span: Span) -> hir::Expr {
        let obj = self.expr(o, None, Want::Borrow);
        let obj = self.unview(obj);
        let obj = self.share_if_place(obj);
        self.with_temp("<record>", obj, o.span, span, |cx, r| {
            let kh = cx.expr(k, None, Want::Borrow);
            let name = cx.any_property_key(kh);
            cx.with_temp("<name>", name, k.span, span, |cx, key| {
                let method = match cx.has_record_method(velt_common::std_key!(record_has_keyed)) {
                    true => velt_common::std_key!(record_has_keyed),
                    false => velt_common::std_key!(record_has),
                };
                let obj = cx.expr(r, None, Want::Borrow);
                cx.record_call(obj, method, std::slice::from_ref(key), span)
            })
        })
    }

    /// `Object.hasOwn(o, k)` / `Object.prototype.hasOwnProperty.call(o, k)` (`what`).
    pub(super) fn has_own(&mut self, args: &[ast::Expr], what: &str, span: Span) -> hir::Expr {
        let [o, k] = args else {
            return self.arity_error(what, 2, args, span);
        };
        self.instance_arg(o);
        if self.typed_proxy_once(o) {
            // `Object.hasOwn(f(), k)` of a typed proxy: the operand once, then as below.
            return self.operand_once(o, span, |cx, t| {
                cx.has_own(&[t.clone(), k.clone()], what, span)
            });
        }
        let Some(ot) = self.trial_type(o) else {
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        if let Some((key, _)) = self.record_args(ot) {
            if key == self.cx.ty.str_ {
                let kt = self.trial_type(k);
                if kt.is_some_and(|t| self.any_key_type(t)) {
                    return self.any_key_own(o, k, span);
                }
                // A symbol or `string | symbol` key: the symbol table too.
                let symbolic = kt.is_some_and(|t| self.symbolic_key_type(t));
                // `PropertyKey` (`string | number | symbol`): through `__propertyKey(k)`.
                let numbered = !symbolic && kt.is_some_and(|t| self.number_property_key(t));
                if numbered && self.has_record_method(velt_common::std_key!(record_has_keyed)) {
                    // The record first, then the key, as JavaScript evaluates the arguments.
                    let obj = self.expr(o, None, Want::Borrow);
                    return self.with_temp("<record>", obj, o.span, span, |cx, r| {
                        let kh = cx.expr(k, None, Want::Borrow);
                        let kh = cx.property_key_of(kh);
                        cx.with_temp("<key>", kh, k.span, span, |cx, key| {
                            let obj = cx.expr(r, None, Want::Borrow);
                            cx.record_call(
                                obj,
                                velt_common::std_key!(record_has_keyed),
                                std::slice::from_ref(key),
                                span,
                            )
                        })
                    });
                }
                let keyed = (symbolic || self.cx.defines_accessors())
                    && self.has_record_method(velt_common::std_key!(record_has_keyed));
                let method = if keyed {
                    velt_common::std_key!(record_has_keyed)
                } else {
                    velt_common::std_key!(record_has)
                };
                let obj = self.expr(o, None, Want::Borrow);
                return self.record_call(obj, method, std::slice::from_ref(k), span);
            }
        }
        let object = match self.cx.ty.kind(ot) {
            TyKind::Adt(d, _) => self
                .cx
                .adt(*d)
                .is_some_and(|a| !self.cx.scopes[a.module].is_std || a.kind == AdtKind::Anon),
            TyKind::Dyn(..) => true,
            _ => false,
        };
        if !object {
            let tn = self.cx.display(ot);
            let mut d = Diagnostic::error(
                format!("`{what}` on a `{tn}` is not supported yet: it tests the own keys of an object, a class instance or a `Record<string, V>`"),
                o.span,
            );
            if self.cx.ty.opt_payload(ot).is_some() {
                d = d.with_note("test for `null` first (Node throws a `TypeError` for `null`)");
            }
            self.cx.error(d);
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        if self
            .trial_type(k)
            .is_some_and(|t| matches!(self.cx.ty.kind(t), TyKind::Symbol))
        {
            self.cx.err(
                format!("`{what}` with a symbol key is not supported yet"),
                k.span,
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        // `Object.keys(o).includes(k)`: the built-in `Object.keys` (an empty callee span, as a
        // `for...in` loop writes it), which knows every object's own string keys.
        let empty = Span::new(span.file, span.lo, span.lo);
        let keys = synth(
            ast::ExprKind::Call {
                callee: Box::new(synth(
                    ast::ExprKind::Member {
                        object: Box::new(synth(
                            ast::ExprKind::Ident(ast::Ident {
                                name: "Object".to_string(),
                                span: empty,
                            }),
                            empty,
                        )),
                        prop: ast::Ident {
                            name: "keys".to_string(),
                            span: empty,
                        },
                        optional: false,
                    },
                    empty,
                )),
                type_args: vec![],
                args: vec![o.clone()],
                optional: false,
            },
            o.span,
        );
        let call = synth(
            ast::ExprKind::Call {
                callee: Box::new(synth(
                    ast::ExprKind::Member {
                        object: Box::new(keys),
                        prop: ast::Ident {
                            name: "includes".to_string(),
                            span,
                        },
                        optional: false,
                    },
                    span,
                )),
                type_args: vec![],
                args: vec![k.clone()],
                optional: false,
            },
            span,
        );
        if let Some(h) = self.proxy_has_own(o, k, &call, span) {
            return h;
        }
        self.expr(&call, None, Want::Move)
    }

    /// `Object.prototype.toString.call(v)` of an `any` or `object` `v`: for a proxy the tag that its
    /// `get` trap gives (std/lang/hooks/proxy_walk.velt), else [`Self::target_tag`]'s.
    fn dynamic_to_string(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        if self.cx.scopes[self.module].is_std {
            // The hooks' bodies: the dispatch itself.
            let through =
                self.in_hook(velt_common::std_hook!(any_target_tag_by_class)) && self.uses_proxy();
            let v = ast::ExprKind::Ident(ast::Ident {
                name: "v".into(),
                span,
            });
            let v = synth(v, span);
            return self.target_tag(s, through.then_some(&v), span);
        }
        let str_ = self.cx.ty.str_;
        if !self.uses_proxy() {
            return self.in_one_body(s, str_, span, |v| hooks::any_instance_tag(ty::Any::of(v)));
        }
        let any = self.any_ty().unwrap_or(s.ty);
        let s = self.share_if_place(s);
        let s = self.dynamic_operand(s, any);
        let counts = self.proxy_iterable_counts(span);
        self.with_temp("<tagged>", s, span, span, |lw, v| {
            let of = ty::Any::of(v.clone());
            let read = match counts {
                true => hooks::proxy_tag(of).check(lw, span),
                false => hooks::proxy_tag_uncaught(of).check(lw, span),
            };
            lw.with_temp("<tag>", read, span, span, |lw, tag| {
                let none = synth(ast::ExprKind::Lit(ast::Lit::Str(String::new())), span);
                let given = ast::ExprKind::Binary {
                    op: ast::BinaryOp::StrictNotEq,
                    lhs: Box::new(tag.clone()),
                    rhs: Box::new(none),
                };
                let held = lw.expr(v, None, Want::Borrow);
                let own = |v| hooks::any_target_tag(ty::Any::of(v));
                let kind = H::If {
                    cond: Box::new(lw.expr(&synth(given, span), None, Want::Move)),
                    then: Box::new(lw.expr(tag, None, Want::Move)),
                    els: Box::new(lw.in_one_body(held, str_, span, own)),
                };
                lw.mk(kind, str_, span)
            })
        })
    }

    /// The tag of the class of the `any` or `object` `s`, else the hook `anyObjectTag(v)`
    /// (primitives, arrays, objects). `through`: the same value where it may be a proxy, through
    /// which an `Error`, a `Date` and a `RegExp` are not seen, and whose trap may hide a class's own.
    fn target_tag(&mut self, s: hir::Expr, through: Option<&ast::Expr>, span: Span) -> hir::Expr {
        let str_ = self.cx.ty.str_;
        self.dynamic_class_match(
            s,
            str_,
            |v| hooks::any_object_tag(ty::Any::of(v)),
            |lw, c, read| {
                let n = lw.cx.adt(c).map_or(0, |a| a.generics.len());
                let params: Vec<TyId> = (0..n as u32).map(|i| lw.cx.ty.param(i)).collect();
                let t = lw.cx.ty.intern(TyKind::Adt(c, params));
                // A record the program may have written a tag to: std asks it (`stdUsed`), and in
                // std's own unit, which knows no program, whether one does.
                let std_unit = lw.cx.makes_unit();
                let record = lw.cx.prelude_adt("Record") == Some(c)
                    && (std_unit || lw.cx.names_string_tag());
                let tag = lw.string_tag(t).filter(|_| !record);
                let own = record || tag.is_none() && lw.own_string_tag(c);
                let hidden = matches!(tag.as_deref(), Some("Date" | "Error" | "RegExp"));
                let text = match tag {
                    _ if record => hooks::any_object_tag(ty::Any::of(read)).check(lw, span),
                    Some(tag) => lw.str_lit(&format!("[object {tag}]"), span),
                    None if own => lw.own_tag_text(read, span),
                    None => {
                        let name = lw.cx.adt(c).map_or(String::new(), |a| a.name.clone());
                        let lit = synth(ast::ExprKind::Lit(ast::Lit::Str(name)), span);
                        return hooks::any_tag_unsupported(ty::Str::of(lit)).check(lw, span);
                    }
                };
                let Some(v) = through.filter(|_| own || hidden) else {
                    return text;
                };
                let held = ty::Any::of(lw.expr(v, None, Want::Borrow));
                match own {
                    true => hooks::proxy_own_tag(held, ty::Str::of(text)).emit(lw, str_, span),
                    false => hooks::proxy_kind_tag(held, ty::Str::of(text)).emit(lw, str_, span),
                }
            },
            span,
        )
    }

    /// `Object.prototype.toString.call(v)`: `"[object Tag]"`.
    pub(super) fn object_to_string_call(&mut self, args: &[ast::Expr], span: Span) -> hir::Expr {
        let [v] = args else {
            return self.arity_error("Object.prototype.toString.call", 1, args, span);
        };
        let s = self.expr(v, None, Want::Borrow);
        if self.cx.ty.is_bottom(s.ty) {
            return self.bottom_operand(vec![], s, span);
        }
        let sty = s.ty;
        if self.spreads_dynamic(sty) && self.cx.ty.opt_payload(sty).is_none() {
            return self.dynamic_to_string(s, span);
        }
        // A class declaring its own `[Symbol.toStringTag]`, or a record or object that may have one:
        // read through `any`, as its subclasses' instances are.
        if let Some(any) = self.any_ty() {
            if self.may_have_tag(sty) {
                let s = self.share_if_place(s);
                if let Ok(a) = self.try_coerce(s, any) {
                    return self.dynamic_to_string(a, span);
                }
                return self.error_expr(span);
            }
        }
        let mut arms = vec![];
        for (pat, t) in self.member_patterns(sty, span) {
            let tag = match t {
                None => match self.cx.ty.nothing_of(sty) {
                    Some(hir::Nothing::Undefined) => Some("Undefined".to_string()),
                    _ => Some("Null".to_string()),
                },
                Some(t) => self.string_tag(t),
            };
            let Some(tag) = tag else {
                let tn = self.cx.display(t.unwrap_or(sty));
                self.cx.err(
                    format!("`Object.prototype.toString.call` of a `{tn}` is not supported yet"),
                    v.span,
                );
                return self.error_expr(span);
            };
            let body = self.str_lit(&format!("[object {tag}]"), span);
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        let str_ = self.cx.ty.str_;
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, str_, span)
    }

    /// May a value of type `t` have a `[Symbol.toStringTag]` that its text is to have: one its class
    /// declares, or one the program writes to a record or an object?
    pub(crate) fn may_have_tag(&mut self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = *self.cx.ty.kind(t) else {
            return false;
        };
        self.own_string_tag(d)
            || ((self.cx.prelude_adt("Record") == Some(d) || self.cx.is_object_type(t))
                && self.cx.names_string_tag())
    }

    /// Does class `c` or a base of it below the standard library's declare its own
    /// `[Symbol.toStringTag]` (a getter or a field), which [`Self::string_tag`] can't know?
    pub(crate) fn own_string_tag(&self, c: DefId) -> bool {
        let mut cur = Some(c);
        while let Some(d) = cur {
            let Some(a) = self.cx.adt(d) else {
                return false;
            };
            if a.kind != AdtKind::Class || self.cx.scopes[a.module].is_std {
                return false;
            }
            if a.methods.contains_key("[Symbol.toStringTag]")
                || a.methods.contains_key("get [Symbol.toStringTag]")
                || a.fields.iter().any(|f| f.name == "[Symbol.toStringTag]")
            {
                return true;
            }
            cur = a.base.and_then(|b| self.cx.class_of(b)).map(|(b, _)| b);
        }
        false
    }

    /// `Object.prototype.toString` of the instance `read` (an `any`) of a class with its own
    /// `[Symbol.toStringTag]` ([`Self::own_string_tag`]): `[object <tag>]` for a string tag, read
    /// once, else `[object Object]`, as in Node.
    fn own_tag_text(&mut self, read: ast::Expr, span: Span) -> hir::Expr {
        let prop = ast::Ident {
            name: "[Symbol.toStringTag]".into(),
            span,
        };
        let member = ast::ExprKind::Member {
            object: Box::new(read),
            prop,
            optional: false,
        };
        let tag = self.expr(&synth(member, span), None, Want::Move);
        self.with_temp("<tag>", tag, span, span, |lw, v| {
            let lit = |s: &str| synth(ast::ExprKind::Lit(ast::Lit::Str(s.into())), span);
            let bin = |op, l: ast::Expr, r: ast::Expr| {
                let kind = ast::ExprKind::Binary {
                    op,
                    lhs: Box::new(l),
                    rhs: Box::new(r),
                };
                synth(kind, span)
            };
            let type_of = ast::ExprKind::Unary {
                op: ast::UnaryOp::TypeOf,
                expr: Box::new(v.clone()),
            };
            let string = bin(ast::BinaryOp::StrictEq, synth(type_of, span), lit("string"));
            let add = |l, r| bin(ast::BinaryOp::Add, l, r);
            let text = ast::ExprKind::Cond {
                cond: Box::new(string),
                then: Box::new(add(add(lit("[object "), v.clone()), lit("]"))),
                els: Box::new(lit("[object Object]")),
            };
            lw.expr(&synth(text, span), None, Want::Move)
        })
    }

    /// The `Symbol.toStringTag` JavaScript gives values of type `t` (`None`: not known).
    pub(super) fn string_tag(&mut self, t: TyId) -> Option<String> {
        let ty = &self.cx.ty;
        let tag = match ty.kind(t) {
            TyKind::Array(_) | TyKind::Tuple(_) => "Array",
            TyKind::Str | TyKind::Literal(hir::LitValue::Str(_)) => "String",
            TyKind::Bool | TyKind::Literal(hir::LitValue::Bool(_)) => "Boolean",
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Literal(_) => "Number",
            TyKind::Closure(_) | TyKind::FnPtr { .. } => "Function",
            TyKind::Promise(..) => "Promise",
            TyKind::Adt(d, _) => {
                let d = *d;
                if self.cx.union_def(t).is_some() {
                    return None;
                }
                let a = self.cx.adt(d)?;
                if a.kind == AdtKind::Anon || self.record_args(t).is_some() {
                    return Some("Object".to_string());
                }
                // The nearest class (itself or a base) that is the standard library's.
                let mut cur = Some(d);
                while let Some(c) = cur {
                    let a = self.cx.adt(c)?;
                    if a.methods.contains_key("[Symbol.toStringTag]")
                        || a.methods.contains_key("get [Symbol.toStringTag]")
                        || a.fields.iter().any(|f| f.name == "[Symbol.toStringTag]")
                    {
                        return None;
                    }
                    if self.cx.scopes[a.module].is_std {
                        let name = a.name.clone();
                        return std_string_tag(self, c, &name).map(str::to_string);
                    }
                    cur = a.base.and_then(|b| self.cx.class_of(b)).map(|(b, _)| b);
                }
                "Object"
            }
            _ => return None,
        };
        Some(tag.to_string())
    }

    /// Can key `k` (of type `kt`) be `"prototype"`, as written or by its type: the literal (a
    /// string or a template without substitutions), a constant initialized with it
    /// (`const k = "prototype"`), or a type with it as a member (a literal type, a union of
    /// literals, optional or not)? Any other string std answers at run time, where a function
    /// asked for `"prototype"` stops the program (`anyHasOwn`).
    fn may_be_prototype(&mut self, k: &ast::Expr, kt: TyId) -> bool {
        let written = crate::body::narrow::literal_of(k).map(|l| l.lit);
        if matches!(&written, Some(ast::Lit::Str(s)) if s == "prototype")
            || self
                .literal_keys(k)
                .is_some_and(|ks| ks.iter().any(|s| s == "prototype"))
        {
            return true;
        }
        let core = match *self.cx.ty.kind(kt) {
            TyKind::Option(p, _) => p,
            _ => kt,
        };
        let members = self.cx.union_members(core).unwrap_or_else(|| vec![core]);
        members.into_iter().any(
            |m| matches!(self.cx.lit_value(m), Some(hir::LitValue::Str(s)) if s == "prototype"),
        )
    }
}

/// The `Symbol.toStringTag` of instances of standard library class `d` (`name`) or of classes
/// extending it (`None`: not known).
fn std_string_tag(s: &FnCx<'_, '_>, d: DefId, name: &str) -> Option<&'static str> {
    let is = |n: &str| s.cx.prelude_adt(n) == Some(d);
    Some(match name {
        "Map" if is("Map") => "Map",
        "WeakMap" if is("WeakMap") => "WeakMap",
        "WeakSet" if is("WeakSet") => "WeakSet",
        "Date" if is("Date") => "Date",
        "Set" => "Set",
        "MapIterator" if is("MapIterator") => "Map Iterator",
        "SetIterator" if is("SetIterator") => "Set Iterator",
        "RegExp" => "RegExp",
        _ if s
            .cx
            .prelude_adt("Error")
            .is_some_and(|e| s.cx.class_extends(d, e) || d == e) =>
        {
            "Error"
        }
        _ => return None,
    })
}
