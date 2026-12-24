//! A key typed `any` of a `Record<string, V>` (`k in r`, `r[k]`, `r[k] = v`, `delete r[k]`,
//! `Object.hasOwn(r, k)`, `{ [k]: v }`): the key is what the `any` holds, converted as
//! JavaScript's `ToPropertyKey` converts it.

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as E, UnaryOp as U};

use super::setters::synth;
use crate::body::places::{quiet_place, set_place_mode};
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// `Intrinsic::AnyTag` of a string (velt_vir any.rs `TAG_STRING`).
const TAG_STRING: u128 = 4;

impl FnCx<'_, '_> {
    /// `k in r` (`lhs`, `rhs`) with a key typed `any`. JavaScript evaluates the key, then the
    /// record, and only then converts the key, once: a `toString()` of the key runs last, and
    /// neither it nor the record's expression changes which key and record are tested.
    pub(super) fn any_key_in(&mut self, lhs: &ast::Expr, rhs: &ast::Expr, span: Span) -> hir::Expr {
        let k = self.expr(lhs, None, Want::Borrow);
        let k = self.share_if_place(k);
        self.with_temp("<key>", k, lhs.span, span, |cx, k| {
            let r = cx.expr(rhs, None, Want::Borrow);
            let r = cx.unview(r);
            let r = cx.share_if_place(r);
            cx.with_temp("<record>", r, rhs.span, span, |cx, r| {
                let symbols = cx.has_record_method(velt_common::std_key!(record_in_keyed));
                let name = cx.any_key_named(k, true);
                cx.with_temp("<name>", name, k.span, span, |cx, key| {
                    if symbols {
                        return cx.keyed_in(r, key, span);
                    }
                    let test = cx.record_in_call(key.clone(), r, span);
                    cx.expr(&test, None, Want::Move)
                })
            })
        })
    }

    /// `"key" in r` of the variable `r`, a record that may be one of a proxy: the proxy's `has`
    /// trap answers for it (the method `whole`), and a plain record tests its entry (`entry`) as
    /// in a program without `Proxy`.
    pub(super) fn maybe_proxy_entry(
        &mut self,
        r: hir::Expr,
        (whole, entry): (&str, &str),
        key: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let (bool_, key) = (self.cx.ty.bool_, std::slice::from_ref(key));
        let test = self.intrinsic(Intrinsic::RecordViewIs, vec![r.clone()], bool_, span);
        let then = self.record_call(r.clone(), whole, key, span);
        let els = self.record_call(r, entry, key, span);
        self.pick(test, then, els)
    }

    /// Is `t` an `any`, which as a key names what it holds (`unknown` is not a key type)?
    pub(super) fn any_key_type(&self, t: TyId) -> bool {
        self.cx.dynamic(t) == Some(crate::any::Dynamic::Any)
    }

    /// The `any` `h`, the key of a read, write or delete, as the property key JavaScript's
    /// `ToPropertyKey` makes of what it holds: a `string`, or in a program whose records take
    /// symbols a `string | symbol`.
    pub(super) fn any_property_key(&mut self, h: hir::Expr) -> hir::Expr {
        self.any_key_of(h, true)
    }

    /// [`any_property_key`](Self::any_property_key) of the `any` `h` as a string: a computed key
    /// of an object literal, which no symbol known only at run time can be (a `TypeError`).
    pub(super) fn any_string_key(&mut self, h: hir::Expr) -> hir::Expr {
        self.any_key_of(h, false)
    }

    fn any_key_of(&mut self, h: hir::Expr, symbols: bool) -> hir::Expr {
        if !quiet_place(&h) {
            let span = h.span;
            return self.with_temp("<any key>", h, span, span, |cx, k| {
                cx.any_key_named(k, symbols)
            });
        }
        // The common key, a string, is read out of its place as it is.
        let test = self.holds_string(&h);
        let str_ = self.cx.ty.str_;
        let text = self.coerce(h.clone(), str_);
        let other = self.any_converted_key(h, symbols);
        let text = self.coerce(text, other.ty);
        self.pick(test, text, other)
    }

    /// [`any_property_key`](Self::any_property_key) of the `any` at the place `h`, which holds no
    /// string (`symbols`: a symbol as it is).
    pub(super) fn any_converted_key(&mut self, h: hir::Expr, symbols: bool) -> hir::Expr {
        let h = self.share_if_place(h);
        let span = h.span;
        self.with_temp("<any key>", h, span, span, |cx, k| {
            cx.any_other_key(k, symbols)
        })
    }

    /// Does the `any` at the place `h` (which running again has no effect) hold a string?
    pub(super) fn holds_string(&mut self, h: &hir::Expr) -> hir::Expr {
        let mut h = h.clone();
        set_place_mode(&mut h, UseMode::Borrow);
        let (span, i64_, bool_) = (h.span, self.cx.ty.i64, self.cx.ty.bool_);
        let tag = self.intrinsic(Intrinsic::AnyTag, vec![h], i64_, span);
        let string = self.mk(H::Lit(hir::Lit::Int(TAG_STRING)), i64_, span);
        let kind = H::Binary {
            op: hir::BinOp::Eq,
            lhs: Box::new(tag),
            rhs: Box::new(string),
        };
        self.mk(kind, bool_, span)
    }

    /// The property key the `any` variable `k` names (`symbols`: a symbol as it is, else it
    /// stops): the string it holds, the common key, first.
    pub(super) fn any_key_named(&mut self, k: &ast::Expr, symbols: bool) -> hir::Expr {
        let held = self.expr(k, None, Want::Borrow);
        let test = self.holds_string(&held);
        let str_ = self.cx.ty.str_;
        let text = self.any_variable_as(k, str_);
        let other = self.any_other_key(k, symbols);
        let text = self.coerce(text, other.ty);
        self.pick(test, text, other)
    }

    /// [`any_key_named`](Self::any_key_named) of a `k` that holds no string: an object's
    /// primitive first, which a `[Symbol.toPrimitive]` may give as a symbol, then a symbol, and
    /// any other value as its string.
    fn any_other_key(&mut self, k: &ast::Expr, symbols: bool) -> hir::Expr {
        // A program that has symbols loads the methods taking one (std/lang/record/symbols.velt).
        if !self.has_record_method(velt_common::std_key!(record_in_keyed)) {
            return self.string_call(std::slice::from_ref(k), k.span);
        }
        let at = k.span;
        self.any_key_primitive(k, |cx, p| {
            let test = cx.expr(&type_is(p, "symbol"), None, Want::Move);
            let str_ = cx.cx.ty.str_;
            let text = cx.any_key_text(p);
            if !symbols {
                let stop = cx.any_variable_as(p, str_);
                return cx.pick(test, stop, text);
            }
            let symbol = cx.cx.ty.intern(TyKind::Symbol);
            let key = cx.cx.union_of(&[str_, symbol], false, at);
            let held = cx.any_variable_as(p, symbol);
            let (held, text) = (cx.coerce(held, key), cx.coerce(text, key));
            cx.pick(test, held, text)
        })
    }

    /// `body` with a variable for the primitive the `any` variable `k` holds, or its object's.
    fn any_key_primitive(
        &mut self,
        k: &ast::Expr,
        body: impl FnOnce(&mut Self, &ast::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let at = k.span;
        let object = binary(
            B::And,
            type_is(k, "object"),
            binary(B::StrictNotEq, k.clone(), synth(E::Lit(ast::Lit::Null), at)),
        );
        let test = self.expr(&object, None, Want::Move);
        let hint = synth(E::Lit(ast::Lit::Str("string".into())), at);
        let call = hooks::any_primitive(
            ty::Any::of(k.clone()),
            ty::Str::of(hint),
            super::any_text::text_site_arg(at),
        );
        let then = self.text_helper_call(call, at);
        let els = self.expr(k, None, Want::Borrow);
        let els = self.share_if_place(els);
        let prim = self.pick(test, then, els);
        self.with_temp("<primitive>", prim, at, at, body)
    }

    /// `r[RECORD_IN_KEYED](key)` of the variables `r` and `key`.
    fn keyed_in(&mut self, r: &ast::Expr, key: &ast::Expr, span: Span) -> hir::Expr {
        let obj = self.expr(r, None, Want::Borrow);
        let method = velt_common::std_key!(record_in_keyed);
        self.record_call(obj, method, std::slice::from_ref(key), span)
    }

    /// The string of the `any` variable `k`: the string it holds (the common key), else
    /// `String(k)`.
    fn any_key_text(&mut self, k: &ast::Expr) -> hir::Expr {
        let test = self.expr(&type_is(k, "string"), None, Want::Move);
        let held = self.any_variable_as(k, self.cx.ty.str_);
        let text = self.string_call(std::slice::from_ref(k), k.span);
        self.pick(test, held, text)
    }

    /// The `any` variable `k`, which holds a `t`, as one. Its type is `t` itself, so nothing
    /// that uses it converts it again.
    fn any_variable_as(&mut self, k: &ast::Expr, t: TyId) -> hir::Expr {
        let h = self.expr(k, None, Want::Borrow);
        self.coerce(h, t)
    }

    /// `test ? then : els`, of one type.
    pub(super) fn pick(&mut self, test: hir::Expr, then: hir::Expr, els: hir::Expr) -> hir::Expr {
        let (t, span) = (then.ty, then.span);
        let kind = hir::ExprKind::If {
            cond: Box::new(test),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, t, span)
    }
}

/// `typeof k === "<tag>"`.
fn type_is(k: &ast::Expr, tag: &str) -> ast::Expr {
    let of = E::Unary {
        op: U::TypeOf,
        expr: Box::new(k.clone()),
    };
    let tag = E::Lit(ast::Lit::Str(tag.into()));
    binary(B::StrictEq, synth(of, k.span), synth(tag, k.span))
}

fn binary(op: B, lhs: ast::Expr, rhs: ast::Expr) -> ast::Expr {
    let span = lhs.span;
    let (lhs, rhs) = (Box::new(lhs), Box::new(rhs));
    synth(E::Binary { op, lhs, rhs }, span)
}
