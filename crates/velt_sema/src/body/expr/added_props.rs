//! `Object.defineProperty(x, key, { value, … })` of a value held as `object` or `any` (#2554;
//! sigx's `Object.defineProperty(result as object, "dispose", { value, enumerable: false })`):
//! JavaScript adds the property to the object, whose Velt type may not declare it. The call is
//! std's `addedDefine(x, key, value, getter, enumerable, writable, configurable, given)`
//! (std/lang/hooks/added_props.velt, rt_abi.md "Added properties"), with `x` as its result. A
//! field the object's type declares gets the value; another key is kept in std's table of added
//! properties, which the `any` slots of object types read (velt_vir `any_added_props.rs`), so
//! `x.key`, `x.key = v`, `key in x` and a conversion to a type with a field `key` find it.
//!
//! A function value (of a function type, or held as `object` or `any`) keeps its properties in
//! std's table of function properties (rt_abi.md "Function properties"), with Node's attributes:
//! there a property may also be enumerable, and an accessor with a getter (`get: () => v`; sigx's
//! `Object.defineProperties(dispose, { __sigxDisposed: { get: () => disposed } })`).
//! `Object.defineProperties(x, { k: descriptor, … })` defines each property in turn.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;
use velt_syntax::ast;

use super::in_keys::InKey;
use super::object_builtins::strip_parens;
use super::object_define::Descriptor;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Nothing, TyId, TyKind};

/// `addedDefine`'s `given` bits for `value` and `get` (std/lang/hooks/fn_props_define.velt).
const GIVEN_VALUE: u128 = 8;
const GIVEN_GET: u128 = 16;
/// `addedDefine`'s answer for a new property of a frozen object (added_props.velt).
const DEFINE_NOT_EXTENSIBLE: u128 = 4;

impl FnCx<'_, '_> {
    /// `Object.defineProperty(x, key, descriptor)` with `x` of a dynamic or function type
    /// (module docs), or `None` for another `x`.
    pub(super) fn any_define_property(
        &mut self,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let [o, key, desc] = args else {
            return None;
        };
        let fun = self.define_target(o)?;
        let any = self.any_ty()?;
        let Some(d) = self.descriptor_with_get(desc, fun) else {
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        };
        // A key written as a string literal: one a field of that name may stand for.
        let ast::ExprKind::Lit(ast::Lit::Str(k)) = &strip_parens(key).kind else {
            let what = match fun {
                true => "a function value",
                false => "an `object` or `any` value",
            };
            self.cx.err(
                format!("`Object.defineProperty` of {what} with a key known only at run time is not supported yet: write the key as a string literal"),
                key.span,
            );
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        };
        let k = k.clone();
        if !self.added_attrs_ok(&d, &k, fun, desc.span) {
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        }
        // In JavaScript's order: the object, the key, then the descriptor's value.
        let mut lets = vec![];
        let x = self.expr(o, None, Want::Borrow);
        let x = self.temp("<define>", x, &mut lets);
        let str_ = self.cx.ty.str_;
        let ke = self.expr(key, Some(str_), Want::Borrow);
        let ke = self.coerce(ke, str_);
        let ke = self.temp("<define key>", ke, &mut lets);
        self.added_define_call((x.clone(), ke, &k), &d, any, (desc.span, span), &mut lets)?;
        Some(self.with_lets(lets, x))
    }

    /// `Object.defineProperties(x, { k: descriptor, … })` with `x` of a dynamic or function type,
    /// or `None` for another `x`: each property defined as `any_define_property` does, in order.
    pub(super) fn any_define_properties(
        &mut self,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let [o, props] = args else {
            return None;
        };
        let fun = self.define_target(o)?;
        let any = self.any_ty()?;
        let ast::ExprKind::Object(entries) = &strip_parens(props).kind else {
            self.cx.err(
                "`Object.defineProperties` with descriptors that are not an object literal is not supported yet",
                props.span,
            );
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        };
        let mut defs = vec![];
        let mut ok = true;
        for p in entries {
            let ast::ObjectProp::KeyValue(name, desc) = p else {
                self.cx.err(
                    "`Object.defineProperties` takes `key: { … }` entries here (no spreads, shorthands or methods)",
                    props.span,
                );
                ok = false;
                continue;
            };
            let Some(d) = self.descriptor_with_get(desc, fun) else {
                ok = false;
                continue;
            };
            ok &= self.added_attrs_ok(&d, &name.name, fun, desc.span);
            defs.push((name, d, desc.span));
        }
        if !ok {
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        }
        let mut lets = vec![];
        let x = self.expr(o, None, Want::Borrow);
        let x = self.temp("<define>", x, &mut lets);
        for (name, d, at) in defs {
            let ke = self.str_lit(&name.name, name.span);
            self.added_define_call((x.clone(), ke, &name.name), &d, any, (at, span), &mut lets)?;
        }
        Some(self.with_lets(lets, x))
    }

    /// Whether `addedDefine` defines properties on `o`: `Some(true)` for a value of a function
    /// type, `Some(false)` for one of a dynamic type (`object`, `any`, ...), `None` for another
    /// (or `globalThis`, whose properties are its variables: `crate::global_this`).
    fn define_target(&mut self, o: &ast::Expr) -> Option<bool> {
        if matches!(&strip_parens(o).kind, ast::ExprKind::Ident(i) if i.name == "globalThis") {
            return None;
        }
        let ot = self.trial_type(o)?;
        if matches!(
            self.cx.ty.kind(ot),
            TyKind::FnPtr { .. } | TyKind::Closure(_)
        ) {
            return Some(true);
        }
        self.cx.dynamic(ot)?;
        Some(false)
    }

    /// Whether descriptor `d` of property `key` is one Velt defines on a function value (`fun`)
    /// or another dynamic value, else reported at `at`.
    fn added_attrs_ok(&mut self, d: &Descriptor, key: &str, fun: bool, at: Span) -> bool {
        if d.value.is_none() && d.get.is_none() {
            let msg = match fun {
                true => "`Object.defineProperty` of a function value without a `value` or a `get` is not supported yet",
                false => "`Object.defineProperty` of an `object` or `any` value without a `value` is not supported yet",
            };
            self.cx.err(msg, at);
            return false;
        }
        if d.value.is_some() && d.get.is_some() {
            // Node: "Invalid property descriptor. Cannot both specify accessors and a value or
            // writable attribute".
            self.cx.err(
                "a property descriptor can't have both a `get` and a `value`",
                at,
            );
            return false;
        }
        if d.get.is_some() && d.writable.is_some() {
            self.cx.err(
                "a property descriptor can't have both a `get` and `writable`",
                at,
            );
            return false;
        }
        if fun {
            return true;
        }
        // Node lists an enumerable property in `Object.keys`, printing and JSON, which read an
        // object's fixed shape in Velt.
        if d.enumerable == Some(true) {
            self.not_yet(
                "`Object.defineProperty` of an enumerable property on an `object` or `any` value is not supported yet",
                at,
                "Velt keeps a property its type doesn't declare apart from the object's fields, where `Object.keys`, printing and `JSON.stringify` don't see it: leave `enumerable` out (it is `false` by default)",
            );
            return false;
        }
        // Not enumerable: a field of that name, which Velt lists, may stand for it
        // (`object_copies::added_hidden` refuses where that would show).
        if !self.cx.added_hidden.iter().any(|h| h == key) {
            self.cx.added_hidden.push(key.to_string());
        }
        true
    }

    /// The call `addedDefine(x, key, value, getter, enumerable, writable, configurable, given)`
    /// of descriptor `d` (its value evaluated here, after `x` and `key` named `name`), then
    /// Node's `TypeError: Cannot redefine property` when it answers that the property refused
    /// it, thrown here, where the program's `catch` takes it: both appended to `lets`. `None`
    /// without the hook (reported).
    fn added_define_call(
        &mut self,
        (x, key, name): (hir::Expr, hir::Expr, &str),
        d: &Descriptor,
        any: TyId,
        (at, span): (Span, Span),
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<()> {
        let f = self.cx.hook_fn(&HOOKS[ix::added_define], span)?;
        self.cx.added_props = true;
        let v = match d.value {
            Some(e) => {
                let v = self.expr(e, Some(any), Want::Move);
                self.coerce(v, any)
            }
            None => self.dynamic_nothing(Nothing::Undefined, any, at),
        };
        // A getter is called where a read through `any` finds it, which has no route for its
        // error: one that may throw is refused, as a function stored where no error is allowed.
        let g = match d.get {
            Some(e) => {
                let ft = self.cx.ty.fn_ptr(vec![], any);
                let g = self.expr(e, Some(ft), Want::Move);
                let g = self.coerce(g, ft);
                self.coerce(g, any)
            }
            None => self.dynamic_nothing(Nothing::Undefined, any, at),
        };
        let held = self.share_if_place(x);
        let held = self.coerce(held, any);
        let attrs = [d.enumerable, d.writable, d.configurable];
        // Which attributes the descriptor names (the hook's `given`): one defined again keeps
        // those it leaves out, and Node compares only those it names.
        let mut given = attrs
            .iter()
            .enumerate()
            .filter(|(_, b)| b.is_some())
            .fold(0u128, |m, (i, _)| m | (1 << i));
        given |= d.value.map_or(0, |_| GIVEN_VALUE) | d.get.map_or(0, |_| GIVEN_GET);
        let flags = attrs.map(|b| self.bool_lit_at(b.unwrap_or(false), at));
        let mut call_args = vec![held, key, v, g];
        call_args.extend(flags);
        let i64_ = self.cx.ty.i64;
        call_args.push(self.mk(
            H::Lit(hir::Lit::Int(velt_common::U128::new(given))),
            i64_,
            at,
        ));
        let call = H::Call {
            callee: hir::Callee::Def(f, vec![]),
            args: call_args,
        };
        let call = self.mk(call, i64_, span);
        let status = format!("<define@{}:{}:status>", span.lo, at.lo);
        self.named_temp(&status, call, lets);
        // `if (status !== 0) throw new TypeError("Cannot redefine property: <name>")`, in a program
        // that freezes objects `status === 4 ? "Cannot define property …" : "Cannot redefine …"`.
        let id = |n: &str| {
            synth(
                ast::ExprKind::Ident(ast::Ident {
                    name: n.to_string(),
                    span,
                }),
                span,
            )
        };
        let is = |op: ast::BinaryOp, value: u128| {
            let answer = ast::Lit::Int {
                value: velt_common::U128::new(value),
                suffix: None,
            };
            let kind = ast::ExprKind::Binary {
                op,
                lhs: Box::new(id(&status)),
                rhs: Box::new(synth(ast::ExprKind::Lit(answer), span)),
            };
            synth(kind, span)
        };
        let cond = is(ast::BinaryOp::StrictNotEq, 0);
        let text = |s: String| synth(ast::ExprKind::Lit(ast::Lit::Str(s)), span);
        let mut msg = text(format!("Cannot redefine property: {name}"));
        if !self.cx.objects.frozen_keys.is_empty() {
            let add = format!("Cannot define property {name}, object is not extensible");
            let kind = ast::ExprKind::Cond {
                cond: Box::new(is(ast::BinaryOp::StrictEq, DEFINE_NOT_EXTENSIBLE)),
                then: Box::new(text(add)),
                els: Box::new(msg),
            };
            msg = synth(kind, span);
        }
        let error = synth(
            ast::ExprKind::New {
                class: Box::new(ast::TypeExpr {
                    kind: ast::TypeExprKind::Named {
                        path: vec![ast::Ident {
                            name: "TypeError".to_string(),
                            span,
                        }],
                        args: vec![],
                    },
                    span,
                }),
                args: vec![msg],
            },
            span,
        );
        let stmt = ast::Stmt {
            kind: ast::StmtKind::If {
                cond: Box::new(cond),
                then: ast::Block {
                    stmts: vec![ast::Stmt {
                        kind: ast::StmtKind::Throw(error),
                        span,
                    }],
                    span,
                },
                els: None,
            },
            span,
        };
        self.stmt(&stmt, lets);
        Some(())
    }

    /// `true`, after `if (m !== "") throw new TypeError(m)` of the message `m` (a `string`) `h`
    /// answers: a refused `delete` of an `any` (`proxy.rs` `dynamic_delete`).
    pub(super) fn throw_message(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        let mut lets = vec![];
        let name = format!("<refused@{}>", span.lo);
        self.named_temp(&name, h, &mut lets);
        let id = synth(
            ast::ExprKind::Ident(ast::Ident {
                name: name.clone(),
                span,
            }),
            span,
        );
        let cond = synth(
            ast::ExprKind::Binary {
                op: ast::BinaryOp::StrictNotEq,
                lhs: Box::new(id.clone()),
                rhs: Box::new(synth(
                    ast::ExprKind::Lit(ast::Lit::Str(String::new())),
                    span,
                )),
            },
            span,
        );
        let error = synth(
            ast::ExprKind::New {
                class: Box::new(ast::TypeExpr {
                    kind: ast::TypeExprKind::Named {
                        path: vec![ast::Ident {
                            name: "TypeError".to_string(),
                            span,
                        }],
                        args: vec![],
                    },
                    span,
                }),
                args: vec![id],
            },
            span,
        );
        let stmt = ast::Stmt {
            kind: ast::StmtKind::If {
                cond: Box::new(cond),
                then: ast::Block {
                    stmts: vec![ast::Stmt {
                        kind: ast::StmtKind::Throw(error),
                        span,
                    }],
                    span,
                },
                els: None,
            },
            span,
        };
        self.stmt(&stmt, &mut lets);
        let yes = self.bool_lit_at(true, span);
        self.with_lets(lets, yes)
    }

    /// May a value of the program's object type or class `t` have the property `key` added
    /// while the program runs: does the program give `Object.defineProperty` that key?
    pub(super) fn may_be_added(&mut self, t: hir::TyId, key: &InKey) -> bool {
        let InKey::Str(k) = key else {
            return false;
        };
        if !self.cx.adds_prop(k) {
            return false;
        }
        match self.cx.ty.kind(t) {
            hir::TyKind::Adt(d, _) => {
                (self.cx.adt(*d)).is_some_and(|a| !self.cx.scopes[a.module].is_std)
            }
            _ => false,
        }
    }

    /// `key in obj` of a property the object's type doesn't declare and `defineProperty` may
    /// add: asked of the object held as `any` (`Intrinsic::AnyHas`, whose slot reads std's
    /// table of added properties).
    pub(super) fn added_in(&mut self, obj: hir::Expr, key: &str, span: Span) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return self.bool_lit_at(false, span);
        };
        let held = self.share_if_place(obj);
        let held = self.coerce(held, any);
        let k = self.str_lit(key, span);
        self.any_has(held, k, span, span)
    }
}
