//! JavaScript's `ToPrimitive(v, hint)` of an object held in an `any` (#924), the conversion
//! behind arithmetic, `+`, the relational operators and `==` on objects. The prelude's
//! `anyPrimitive(v, hint, at)` (std/lang/hooks/any_ops.velt) ends with
//! `anyToPrimitive(v, hint, at)`, which sema writes here as a dispatch over the
//! program's classes, as `anyString` holds the dispatch of `String(x)` (any_text.rs):
//! - a class with a `[Symbol.toPrimitive]` is what that returns for `hint`;
//! - another one tries its `valueOf()` and `toString()` (`toString()` first for `"string"`),
//!   and the first primitive result is kept as it is (a number stays a number); a method whose
//!   result type is a primitive ends the search, another one is tested at run time;
//! - without a `toString()` of its own, `Object.prototype.toString` writes it last.
//!
//! An object result of the last method is Node's `TypeError`. Every other value goes to the
//! prelude's `anyPrimitivePlain` (arrays, object literals, functions).

use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, DefId, ExprKind as H, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// `name` as an identifier expression.
fn ident(name: &str, span: Span) -> ast::Expr {
    let id = ast::Ident {
        name: name.into(),
        span,
    };
    synth(ast::ExprKind::Ident(id), span)
}

/// `recv.name()`.
fn method0(recv: ast::Expr, name: &str, span: Span) -> ast::Expr {
    let prop = ast::Ident {
        name: name.into(),
        span,
    };
    let member = ast::ExprKind::Member {
        object: Box::new(recv),
        prop,
        optional: false,
    };
    let kind = ast::ExprKind::Call {
        callee: Box::new(synth(member, span)),
        type_args: vec![],
        args: vec![],
        optional: false,
    };
    synth(kind, span)
}

/// How an instance of a class converts.
enum PrimMethod {
    /// A `Proxy`: `ToPrimitive` through its traps (std/lang/proxy/traps.velt `proxyPrimitive`).
    Proxy,
    /// Its `[Symbol.toPrimitive]`, which takes the hint when it has a parameter.
    ToPrimitive(bool),
    /// `OrdinaryToPrimitive`: its `toString()` and `valueOf()` (each with whether its result
    /// type is a primitive), and whether `toString` is its own (else `Object.prototype`'s).
    Ordinary {
        to_string: Option<bool>,
        value_of: Option<bool>,
    },
}

impl FnCx<'_, '_> {
    /// `anyToPrimitive(v, hint, at)` in the hook `anyPrimitive`: the
    /// dispatch (module docs).
    pub(super) fn primitive_dispatch(&mut self, args: &[ast::Expr], span: Span) -> hir::Expr {
        let (Some(any), [v, ..]) = (self.any_ty(), args) else {
            return self.error_expr(span);
        };
        let v = self.expr(v, None, Want::Borrow);
        let init = self.share_if_place(v);
        self.with_temp("<prim>", init, span, span, |lw, v| {
            let s = lw.expr(v, None, Want::Borrow);
            let fallback = |v| {
                let (hint, at) = (ident("hint", span), ident("at", span));
                hooks::any_primitive_plain(ty::Any::of(v), ty::Str::of(hint), ty::Str::of(at))
            };
            lw.dynamic_class_match_where(
                s,
                any,
                fallback,
                |lw, c| lw.prim_method(c).is_some(),
                |lw, c, read| match lw.prim_method(c) {
                    Some(m) if lw.extends_date(c) => {
                        let v = lw.prim_method_call(&m, read, any, span);
                        lw.noting_date_primitive(v)
                    }
                    Some(m) => lw.prim_method_call(&m, read, any, span),
                    None => lw.error_expr(span),
                },
                span,
            )
        })
    }

    /// Is class `c` the prelude's `Date` or one that extends it?
    fn extends_date(&mut self, c: DefId) -> bool {
        let date = self.cx.prelude_adt("Date");
        date.is_some_and(|d| self.cx.class_extends(c, d))
    }

    /// `v`, the conversion of a subclass of `Date` by its `[Symbol.toPrimitive]`, noting for std
    /// that the program has one: `anyPrimitive` tests for a date before this dispatch only where it
    /// has none.
    fn noting_date_primitive(&mut self, v: hir::Expr) -> hir::Expr {
        self.noting_std_use("datePrimitive", v)
    }

    /// `v`, telling std's `stdUsed(name)` that the program has one.
    pub(super) fn noting_std_use(&mut self, name: &str, v: hir::Expr) -> hir::Expr {
        let (ty, span, unit) = (v.ty, v.span, self.cx.ty.unit);
        let name = self.str_lit(name, span);
        let note = self.intrinsic(hir::Intrinsic::NoteStdUse, vec![name], unit, span);
        let note = hir::Stmt {
            kind: hir::StmtKind::Expr(note),
            span,
        };
        let block = super::accessor_rmw::block(vec![note], Some(v), span);
        self.mk(H::Block(block), ty, span)
    }

    /// The conversion of class `c`'s instances, if it has a method for it (a `Date` without a
    /// `[Symbol.toPrimitive]` of its class's is the prelude's, which calls its `valueOf()` or
    /// `toString()`).
    fn prim_method(&mut self, c: DefId) -> Option<PrimMethod> {
        if self.cx.prelude_adt("Proxy") == Some(c) {
            // Only where the program has `Proxy` (`uses_proxy`: by units, a std body that asked
            // is checked again for a program whose answer differs, as std's unit has `Proxy`).
            return self.uses_proxy().then_some(PrimMethod::Proxy);
        }
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let params: Vec<_> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let to_primitive = self.callable_method(c, &params, "[Symbol.toPrimitive]");
        if let Some((_, arity)) = to_primitive.filter(|&(_, arity)| arity <= 1) {
            return Some(PrimMethod::ToPrimitive(arity == 1));
        }
        if self.extends_date(c) {
            return None;
        }
        let mut method = |name: &str| {
            let (ret, arity) = self.callable_method(c, &params, name)?;
            (arity == 0).then(|| self.primitive_ty(ret))
        };
        let to_string = method("toString");
        let value_of = method("valueOf");
        if to_string.is_none() && value_of.is_none() {
            return None;
        }
        Some(PrimMethod::Ordinary {
            to_string,
            value_of,
        })
    }

    /// The primitive of the class instance `read` as `m` says, an `any`.
    fn prim_method_call(
        &mut self,
        m: &PrimMethod,
        read: ast::Expr,
        any: TyId,
        span: Span,
    ) -> hir::Expr {
        let at = || ident("at", span);
        let e = match m {
            PrimMethod::Proxy => {
                let hint = ty::Str::of(ident("hint", span));
                hooks::any_proxy_primitive(ty::Any::of(read), hint, ty::Str::of(at())).ast(span)
            }
            PrimMethod::ToPrimitive(takes_hint) => {
                let args = match takes_hint {
                    true => vec![ident("hint", span)],
                    false => vec![],
                };
                let prop = ast::Ident {
                    name: "[Symbol.toPrimitive]".into(),
                    span,
                };
                let member = ast::ExprKind::Member {
                    object: Box::new(read),
                    prop,
                    optional: false,
                };
                let kind = ast::ExprKind::Call {
                    callee: Box::new(synth(member, span)),
                    type_args: vec![],
                    args,
                    optional: false,
                };
                let v = ty::Any::of(synth(kind, span));
                hooks::any_prim_keep(v, ty::Str::of(at())).ast(span)
            }
            &PrimMethod::Ordinary {
                to_string,
                value_of,
            } => {
                let ts = to_string.map(|p| ("toString", p));
                let vo = value_of.map(|p| ("valueOf", p));
                let inherited = to_string.is_none();
                let string: Vec<_> = ts.into_iter().chain(vo).collect();
                let default: Vec<_> = vo.into_iter().chain(ts).collect();
                // Without a `toString` of its own, `Object.prototype.toString` writes it first
                // for `"string"`.
                let s = match inherited {
                    true => {
                        let v = ty::Any::of(read.clone());
                        let text = hooks::any_text(v, ty::Str::of(at())).ast(span);
                        self.prim_value(&text, any)
                    }
                    false => self.prim_chain(&string, false, &read, any, span),
                };
                let d = self.prim_chain(&default, inherited, &read, any, span);
                if string == default && !inherited {
                    return d;
                }
                let is_string = synth(
                    ast::ExprKind::Binary {
                        op: ast::BinaryOp::StrictEq,
                        lhs: Box::new(ident("hint", span)),
                        rhs: Box::new(synth(
                            ast::ExprKind::Lit(ast::Lit::Str("string".into())),
                            span,
                        )),
                    },
                    span,
                );
                let cond = self.expr(&is_string, None, Want::Borrow);
                let kind = H::If {
                    cond: Box::new(cond),
                    then: Box::new(s),
                    els: Box::new(d),
                };
                return self.mk(kind, any, span);
            }
        };
        self.prim_value(&e, any)
    }

    /// `e` as an `any`.
    fn prim_value(&mut self, e: &ast::Expr, any: TyId) -> hir::Expr {
        let h = self.expr(e, None, Want::Move);
        self.coerce(h, any)
    }

    /// The methods `ms` tried in turn on `read` (each with whether its result type is a
    /// primitive), then `Object.prototype.toString` when `inherited`: an `any`. All in the
    /// hook's own body, so the `TypeError` of an object result is one the hook throws.
    fn prim_chain(
        &mut self,
        ms: &[(&str, bool)],
        inherited: bool,
        read: &ast::Expr,
        any: TyId,
        span: Span,
    ) -> hir::Expr {
        let at = || ty::Str::of(ident("at", span));
        let Some((&(name, primitive), rest)) = ms.split_first() else {
            let text = hooks::any_text(ty::Any::of(read.clone()), at()).ast(span);
            return self.prim_value(&text, any);
        };
        let c = method0(read.clone(), name, span);
        if primitive {
            return self.prim_value(&c, any);
        }
        if rest.is_empty() && !inherited {
            let keep = hooks::any_prim_keep(ty::Any::of(c), at()).ast(span);
            return self.prim_value(&keep, any);
        }
        let r = self.prim_value(&c, any);
        self.with_temp("<result>", r, span, span, |lw, r| {
            let object = lw.expr(&holds_object(r), None, Want::Move);
            let next = lw.prim_chain(rest, inherited, read, any, span);
            let kept = lw.expr(r, None, Want::Move);
            let kind = H::If {
                cond: Box::new(object),
                then: Box::new(next),
                els: Box::new(kept),
            };
            lw.mk(kind, any, span)
        })
    }
}

/// `typeof r === "function" || (typeof r === "object" && r !== null)`.
fn holds_object(r: &ast::Expr) -> ast::Expr {
    let binary = |op, lhs, rhs| {
        let (lhs, rhs) = (Box::new(lhs), Box::new(rhs));
        synth(ast::ExprKind::Binary { op, lhs, rhs }, r.span)
    };
    let is = |tag: &str| {
        let of = ast::ExprKind::Unary {
            op: ast::UnaryOp::TypeOf,
            expr: Box::new(r.clone()),
        };
        let tag = ast::ExprKind::Lit(ast::Lit::Str(tag.into()));
        binary(
            ast::BinaryOp::StrictEq,
            synth(of, r.span),
            synth(tag, r.span),
        )
    };
    let null = synth(ast::ExprKind::Lit(ast::Lit::Null), r.span);
    let some = binary(ast::BinaryOp::StrictNotEq, r.clone(), null);
    let object = binary(ast::BinaryOp::And, is("object"), some);
    binary(ast::BinaryOp::Or, is("function"), object)
}
