//! A class instance whose class declares (or inherits) a `[Symbol.toPrimitive]`, written as
//! text by a template literal, `String(x)` (hint `"string"`) or a string `+` / `+=` (hint
//! `"default"`), as JavaScript's `ToString(ToPrimitive(x, hint))` writes it (#5385): the
//! method's result (called with the hint when it takes a parameter) written with `ToString`
//! by the prelude's `anyPrimText`, which stops with Node's `TypeError` for an object or a
//! symbol. Before, only a value held in an `any` called it (`any_text.rs`), and a typed one was
//! written by its `toString()` or as `[object Object]`. Where only a subclass declares one, the
//! class of the value held decides: the value is written as an `any` holding it is.
//!
//! A value of such a class inside `null` / `undefined` (`X | null`, `X | undefined`,
//! `X | null | undefined`) is tested first, its nothing written as `null` or `undefined`; so is
//! one whose class has a `valueOf()` under `+` (`concat_value_of`, which took only the class
//! itself). An instance in a list or a union, which lowering writes, is written by the text hooks
//! ([`FnCx::note_primitive_elements`]). A `Date` is written by its own rules (`concat_value_of`, `own_to_string`).

use velt_common::std_hooks::hook_index;
use velt_syntax::ast;

use super::any_text::{method_call, text_site_arg, Hint};
use super::setters::synth;
use crate::body::FnCx;
use crate::defs::DefInfo;
use crate::hir::{self, AdtKind, DefId, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// How a class instance is written by a `[Symbol.toPrimitive]`.
enum PrimWay {
    /// Its class's own (or inherited), which takes this many arguments (0 or 1).
    Call(usize),
    /// A subclass's: the value is written as an `any` holding it (`any_text.rs`).
    Dynamic,
}

impl FnCx<'_, '_> {
    /// `t` without its `null` / `undefined` (each level of an option).
    pub(crate) fn without_nothing(&self, mut t: TyId) -> TyId {
        while let Some(p) = self.cx.ty.opt_payload(t) {
            t = p;
        }
        t
    }

    /// How an instance of class type `t` (no `Date`) is written by a `[Symbol.toPrimitive]`:
    /// its class's, callable with 0 or 1 arguments, or one a subclass declares.
    fn primitive_way(&mut self, t: TyId) -> Option<PrimWay> {
        let (c, _) = self.adt_of(t)?;
        self.cx.class_of(t)?;
        let date = self.cx.prelude_adt("Date");
        if date.is_some_and(|d| self.cx.class_extends(c, d)) {
            return None;
        }
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let params: Vec<_> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        if let Some((_, arity)) = self.callable_method(c, &params, "[Symbol.toPrimitive]") {
            return (arity <= 1).then_some(PrimWay::Call(arity));
        }
        let classes = self.primitive_classes();
        let below = classes
            .into_iter()
            .any(|d| d != c && self.cx.class_extends(d, c));
        below.then_some(PrimWay::Dynamic)
    }

    /// The text of `h` with `hint` by its class's `[Symbol.toPrimitive]` (module docs), also
    /// inside `null` / `undefined`. `Err` gives `h` back for other values, and in std code that
    /// writes values as `console.log` does.
    pub(crate) fn primitive_text(
        &mut self,
        h: hir::Expr,
        hint: Hint,
    ) -> Result<hir::Expr, hir::Expr> {
        let inner = self.without_nothing(h.ty);
        if !self.writes_dynamic_text() {
            return Err(h);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let Some(way) = self.primitive_way(inner) else {
            return Err(h);
        };
        if let Some(payload) = self.cx.ty.opt_payload(h.ty) {
            return Ok(self.nothing_or_text(h, payload, |s, v| {
                s.primitive_text(v, hint)
                    .unwrap_or_else(|v| s.error_expr(v.span))
            }));
        }
        let span = h.span;
        let h = self.share_if_place(h);
        let PrimWay::Call(arity) = way else {
            // A subclass's: the class of the value held decides, as for an `any`.
            let h = self.coerce(h, any);
            return Ok(self.dynamic_text_as(h, span, hint));
        };
        Ok(self.with_temp("<prim>", h, span, span, |lw, v| {
            let args = (arity == 1)
                .then(|| synth(ast::ExprKind::Lit(ast::Lit::Str(hint.name().into())), span))
                .into_iter()
                .collect();
            let call = method_call(v.clone(), "[Symbol.toPrimitive]", args, span);
            let text = hooks::any_prim_text(ty::Any::of(call), text_site_arg(span));
            lw.text_helper_call(text, span)
        }))
    }

    /// Does a class of the program declare a `[Symbol.toPrimitive]`? Then a template literal or
    /// `String(x)` of a type parameter's value writes a class instance as `String(x)` of an
    /// `any` does (`param_text`), which calls it with the hint `"string"`; other programs keep
    /// the instance's static `ToString` (its `toString()`).
    pub(crate) fn program_to_primitive(&mut self) -> bool {
        !self.primitive_classes().is_empty()
    }

    /// A value of type `t` that lowering writes as text itself: a list, a union or a type built
    /// from type parameters, in a program with a class of its own that declares a
    /// `[Symbol.toPrimitive]` (or, for a type parameter, with an interface of its own). An
    /// instance in it is written through the text hooks (velt_vir
    /// `push_by_primitive`, #5402), which are demanded here. Whether it is such a value.
    pub(crate) fn note_primitive_elements(&mut self, t: TyId) -> bool {
        let t = self.without_nothing(t);
        let held = matches!(self.cx.ty.kind(t), TyKind::Array(_) | TyKind::Tuple(_))
            || self.cx.union_members(t).is_some()
            || self.cx.mentions_params(t);
        if !held || !self.writes_dynamic_text() {
            return false;
        }
        let own = (self.primitive_classes().into_iter())
            .any(|d| (self.cx.adt(d)).is_some_and(|a| !self.cx.scopes[a.module].is_std));
        // A type parameter's list may be one of interface values, which its class writes.
        let iface = !own
            && self.cx.mentions_params(t)
            && self.cx.info.iter().any(|d| match d {
                DefInfo::Iface(i) => !self.cx.scopes[i.module].is_std,
                _ => false,
            });
        if own || iface {
            // Lowering puts the instance in an `any`, which the program may not use itself.
            self.cx.any_impl();
            self.note_dyn_members();
            // What `[Symbol.toPrimitive]` gives may be Node's `TypeError`, thrown to a `catch` here.
            self.note_any_call();
            for hook in [hook_index::any_string, hook_index::any_concat_text] {
                crate::body::lazy_std::mark_hook(self.cx, hook);
            }
        }
        own
    }

    /// The classes of the program that declare a `[Symbol.toPrimitive]`, found again when
    /// definitions were added since (`Ctx::to_primitive_classes`).
    fn primitive_classes(&mut self) -> Vec<DefId> {
        let n = self.cx.info.len();
        if self.cx.to_primitive_classes.0 != n {
            let found = (0..n as u32)
                .map(DefId)
                .filter(|&d| {
                    self.cx.adt(d).is_some_and(|a| {
                        a.kind == AdtKind::Class && a.methods.contains_key("[Symbol.toPrimitive]")
                    })
                })
                .collect();
            self.cx.to_primitive_classes = (n, found);
        }
        self.cx.to_primitive_classes.1.clone()
    }

    /// A string `+` operand `h` holding, inside `null` / `undefined`, an instance of a class
    /// written by its `valueOf()` (`concat_value_of`): `null`, `undefined`, or that text. `Err`
    /// gives `h` back for other values.
    pub(crate) fn concat_option_value_of(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        let Some(payload) = self.cx.ty.opt_payload(h.ty) else {
            return Err(h);
        };
        let inner = self.without_nothing(h.ty);
        if !self.concat_value_of_class(inner) {
            return Err(h);
        }
        Ok(self.nothing_or_text(h, payload, |s, v| s.concat_operand(v)))
    }
}
