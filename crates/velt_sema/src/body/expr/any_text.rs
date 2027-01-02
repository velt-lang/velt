//! `String(x)`, template literals and string `+` of an `any`, `unknown` or `object` `x`
//! (issues #924, #1435): the text of the value held, as JavaScript's `ToString(ToPrimitive(x))`
//! writes it. Each site is one call of a prelude function, `anyString` (`String(x)` and
//! templates: hint `"string"`) or `anyConcatText` (`+`: hint `"default"`), which keep one
//! instance each (velt_vir `track_caller.rs`); sema writes the dispatch over the program's
//! classes into their bodies, once per program:
//! - hint `"string"`: a class's `[Symbol.toPrimitive]("string")`, else its `toString()`, else
//!   (that returned an object) its `valueOf()`;
//! - hint `"default"`: `[Symbol.toPrimitive]("default")`, else its `valueOf()`, else (none, or
//!   it returned an object) its `toString()` (`Object.prototype.toString` without one).
//!
//! A result that is an object goes on to the next method, tested at run time unless its type is
//! a primitive; the last one's is Node's `TypeError`, and so is a symbol (`ToString` of it).
//! The helpers take the user's call site as their last argument (`at`, `"path:line:col"`), which
//! their stops report (velt_vir `track_caller.rs`).
//!
//! Every other value goes to the hook `anyText` (`anyConcatPlain` for `+`), which
//! writes an array as `Array.prototype.join` does, an object literal by its own `toString` /
//! `valueOf`, and another object as `Object.prototype.toString` does (`[object Object]`).

use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::defs::{BodyState, RetSource};
use crate::hir::{self, AdtKind, Callee, DefId, ExprKind as H, Intrinsic, TyId, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, Arg, Call, Form, HookTy};

#[path = "any_join.rs"]
mod join;

/// `at`: a text helper's own parameter, the user's call site its stops report.
fn site_param(span: Span) -> ast::Expr {
    let at = ast::Ident {
        name: "at".into(),
        span,
    };
    synth(ast::ExprKind::Ident(at), span)
}

/// The call-site argument of a text helper's call, filled by [`FnCx::text_helper_call`]: an
/// empty string until then.
pub(super) fn text_site_arg(span: Span) -> Arg<ty::Str, ast::Expr> {
    ty::Str::of(synth(
        ast::ExprKind::Lit(ast::Lit::Str(String::new())),
        span,
    ))
}

/// `callee(args)`.
fn call_expr(callee: ast::Expr, args: Vec<ast::Expr>, span: Span) -> ast::Expr {
    let kind = ast::ExprKind::Call {
        callee: Box::new(callee),
        type_args: vec![],
        args,
        optional: false,
    };
    synth(kind, span)
}

/// `recv.<name>(args)` (`name` may be a symbol member's, `[Symbol.toPrimitive]`).
pub(super) fn method_call(
    recv: ast::Expr,
    name: &str,
    args: Vec<ast::Expr>,
    span: Span,
) -> ast::Expr {
    let prop = ast::Ident {
        name: name.into(),
        span,
    };
    let member = ast::ExprKind::Member {
        object: Box::new(recv),
        prop,
        optional: false,
    };
    call_expr(synth(member, span), args, span)
}

/// The hint of a `ToPrimitive` (JavaScript's `OrdinaryToPrimitive` order).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hint {
    /// `String(x)` and template literals.
    String,
    /// `+` and `+=`.
    Default,
}

/// The `any` written and the call site, the arguments of a text hook.
type TextArgs<E> = (Arg<ty::Any, E>, Arg<ty::Str, E>);

impl Hint {
    /// The name of the prelude function writing a value with this hint, whose body holds the
    /// dispatch.
    fn helper_name(self) -> &'static str {
        match self {
            Hint::String => velt_common::std_hook!(any_string),
            Hint::Default => velt_common::std_hook!(any_concat_text),
        }
    }

    /// The call of the prelude function writing a value with this hint ([`Self::helper_name`]).
    fn helper<E: Form>(self, (v, at): TextArgs<E>) -> Call<ty::Str, E> {
        match self {
            Hint::String => hooks::any_string(v, at),
            Hint::Default => hooks::any_concat_text(v, at),
        }
    }

    /// The call of the prelude function for values that are no class instances with such a
    /// method.
    fn fallback<E: Form>(self, (v, at): TextArgs<E>) -> Call<ty::Str, E> {
        match self {
            Hint::String => hooks::any_text(v, at),
            Hint::Default => hooks::any_concat_plain(v, at),
        }
    }

    /// The call of the prelude function writing a record with this hint, which stops for one
    /// without a prototype.
    fn record<E: Form>(self, (v, at): TextArgs<E>) -> Call<ty::Str, E> {
        match self {
            Hint::String => hooks::any_record_text(v, at),
            Hint::Default => hooks::any_record_concat(v, at),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Hint::String => "string",
            Hint::Default => "default",
        }
    }
}

/// The prelude functions whose `String(x)` of an `any` is the dynamic text (std code otherwise
/// writes an `any` as `console.log` prints it).
pub(crate) const TEXT_FNS: [&str; 6] = [
    velt_common::std_hook!(any_text),
    velt_common::std_hook!(any_string),
    velt_common::std_hook!(any_concat_text),
    velt_common::std_hook!(any_concat_plain),
    velt_common::std_hook!(any_prim_text),
    velt_common::std_hook!(any_join_seen),
];

/// How a class instance is written.
pub(super) enum TextMethod {
    /// A `Proxy`: `ToPrimitive` with the hint through its traps (std/lang/proxy/traps.velt
    /// `proxyText`).
    Proxy(Hint),
    /// A record, in a program that calls `Object.create(null)`: the prelude function (hint's,
    /// [`Hint::record`]) that stops with Node's `TypeError` for one without a prototype, else
    /// writes it as an object.
    Record(Hint),
    /// Its `[Symbol.toPrimitive]`, with the hint when it takes one.
    ToPrimitive(Option<&'static str>),
    /// `OrdinaryToPrimitive`: the methods tried in order, each with whether its result type is
    /// a primitive (the methods after it are never reached); `inherited`: when they all return
    /// objects, `Object.prototype.toString` writes the value (it has no `toString` of its own).
    Ordinary {
        methods: Vec<(&'static str, bool)>,
        inherited: bool,
    },
}

impl FnCx<'_, '_> {
    /// Does this function write an `any` by the value it holds (user code, the text helpers)?
    pub(crate) fn writes_dynamic_text(&self) -> bool {
        !self.cx.scopes[self.module].is_std || TEXT_FNS.iter().any(|f| self.fn_name.ends_with(f))
    }

    /// A class instance of type `t` that user code puts in an `any`: std may write it as
    /// `String(x)` does (`s.concat(x)`), calling its `toString()` through `any`, so the classes'
    /// methods are callable through `any` where user code calls `concat` too
    /// ([`Self::note_concat`]; as user code's `String(x)` of an `any` makes them).
    pub(crate) fn note_held_text(&mut self, t: TyId) {
        let TyKind::Adt(c, _) = *self.cx.ty.kind(t) else {
            return;
        };
        if self
            .cx
            .adt(c)
            .is_some_and(|a| a.kind == hir::AdtKind::Class)
            && self.text_method(c, Hint::String).is_some()
        {
            self.cx.note_text_use(true);
        }
    }

    /// A `concat` call on a receiver of type `t`: one on a string or an `any` in user code may
    /// write a class instance held in an `any` ([`Self::note_held_text`]).
    pub(crate) fn note_concat(&mut self, t: TyId) {
        if !self.cx.scopes[self.module].is_std
            && (self.cx.widened(t) == self.cx.ty.str_ || self.cx.dynamic(t).is_some())
        {
            self.cx.note_text_use(false);
        }
    }

    /// `s.concat(a, b)` of a string `s` (`object`) and values that are strings, numbers or
    /// booleans: checked as `s + a + b`, which writes each as `concat` does, without putting it
    /// in an `any` first. `None` for any other call. A chain of them (`s.concat(a).concat(b)`) is
    /// one sum: with the object of each call tried and then checked, a link doubled the work
    /// (#7226).
    pub(crate) fn concat_as_plus(
        &mut self,
        object: &ast::Expr,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let text = |s: &mut Self, e: &ast::Expr| s.called_object_type(e).map(|t| s.cx.widened(t));
        if args.is_empty() {
            return None;
        }
        let mut first = object;
        let mut calls = vec![(args, span)];
        while let Some((object, args)) = concat_call(first) {
            calls.push((args, first.span));
            first = object;
        }
        if text(self, first)? != self.cx.ty.str_ {
            return None;
        }
        // The calls up to one with an argument of another type make no sum: that one is a string's
        // own `concat`, and it is the first operand of the calls after it.
        let mut links = calls.len();
        for (i, (args, _)) in calls.iter().enumerate().rev() {
            let sums = args.iter().all(|a| {
                !matches!(a.kind, ast::ExprKind::Spread(_))
                    && text(self, a).is_some_and(|t| {
                        t == self.cx.ty.str_ || t == self.cx.ty.bool_ || self.cx.ty.is_numeric(t)
                    })
            });
            if !sums {
                links = i;
            }
        }
        if links == 0 {
            return None;
        }
        if links < calls.len() {
            first = object;
            for _ in 1..links {
                first = concat_call(first)?.0;
            }
        }
        // Only the type is asked in the trial of an object.
        if self.in_object_trial()
            && calls[..links]
                .iter()
                .all(|(args, _)| args.iter().all(super::any_key_write::assigns_nothing))
            && super::any_key_write::assigns_nothing(first)
        {
            let mut h = self.error_expr(span);
            h.ty = self.cx.ty.str_;
            return Some(h);
        }
        let mut e = first.clone();
        for (args, span) in calls[..links].iter().rev() {
            for a in *args {
                let kind = ast::ExprKind::Binary {
                    op: ast::BinaryOp::Add,
                    lhs: Box::new(e),
                    rhs: Box::new(a.clone()),
                };
                e = synth(kind, *span);
            }
        }
        Some(self.expr(&e, exp, Want::Move))
    }

    /// The text of the dynamic value `h` (an `any`) as `String(h)` writes it.
    pub(crate) fn dynamic_text(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        self.dynamic_text_as(h, span, Hint::String)
    }

    /// Is this function one of the text helpers, which pass on their own `at` (the user's call
    /// site) to the helpers they call?
    fn in_text_helper(&self) -> bool {
        self.cx.scopes[self.module].is_std && TEXT_FNS.iter().any(|f| self.fn_name.ends_with(f))
    }

    /// The call site a text helper's stops report: the helper's own `at` inside one, else the
    /// location of `span` (`Intrinsic::SourceLocation`, a string constant).
    pub(crate) fn text_site(&mut self, span: Span) -> hir::Expr {
        if self.in_text_helper() {
            return self.expr(&site_param(span), None, Want::Borrow);
        }
        let site = H::Call {
            callee: Callee::Intrinsic(Intrinsic::SourceLocation),
            args: vec![],
        };
        let str_ = self.cx.ty.str_;
        self.mk(site, str_, span)
    }

    /// The call `f` of a text helper, its last argument [`text_site_arg`]: the call site its
    /// stops report ([`Self::text_site`]), checked as a call with an empty string in its place.
    pub(crate) fn text_helper_call<R>(
        &mut self,
        mut f: Call<R, ast::Expr>,
        span: Span,
    ) -> hir::Expr {
        if self.in_text_helper() {
            *f.site_mut() = site_param(span);
            return f.check(self, span);
        }
        let mut call = f.check(self, span);
        if let H::Call { args, .. } = &mut call.kind {
            if let Some(last) = args.last_mut() {
                if matches!(last.kind, H::Lit(_)) {
                    *last = self.text_site(span);
                }
            }
        }
        call
    }

    /// The text of the dynamic value `h` (an `any`) with `hint`: a call of the hint's prelude
    /// function (in that function's body, the dispatch itself).
    pub(crate) fn dynamic_text_as(&mut self, h: hir::Expr, span: Span, hint: Hint) -> hir::Expr {
        if self.cx.scopes[self.module].is_std {
            for own in [Hint::String, Hint::Default] {
                if self.fn_name.ends_with(own.helper_name()) {
                    return self.text_dispatch(h, span, own);
                }
            }
        }
        // The helpers read an array's elements and an object's keys through `any` (their own
        // uses don't count: they run only where a program's code calls them).
        self.note_dyn_members();
        if let H::Local(..) = h.kind {
            // A variable is borrowed by the call (an element or a field is shared first: what
            // the call runs may replace it).
            let mut h = h;
            set_place_mode(&mut h, UseMode::Borrow);
            let str_ = self.cx.ty.str_;
            let site = self.text_site(span);
            let call = hint.helper((ty::Any::of(h), ty::Str::of(site)));
            return call.emit(self, str_, span);
        }
        let h = self.share_if_place(h);
        self.with_temp("<text>", h, span, span, |lw, v| {
            let call = hint.helper((ty::Any::of(v.clone()), text_site_arg(span)));
            lw.text_helper_call(call, span)
        })
    }

    /// Is `h` (a part of a template literal) a fresh string: a call of a text helper, or a
    /// block or match all of whose values are one?
    pub(crate) fn fresh_dynamic_text(&mut self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Call {
                callee: Callee::Def(d, _),
                ..
            } => TEXT_FNS
                .iter()
                .chain(&[velt_common::std_hook!(any_join)])
                .any(|f| self.cx.prelude_fn(f) == Some(*d)),
            H::Block(b) => b.value.as_ref().is_some_and(|v| self.fresh_dynamic_text(v)),
            H::Match { arms, .. } => arms.iter().all(|a| self.fresh_dynamic_text(&a.body)),
            _ => false,
        }
    }

    /// `match (h) { InstanceOf(C) => <C's text method>, ..., _ => <fallback>(h) }` over the
    /// classes with a method for `hint`.
    fn text_dispatch(&mut self, h: hir::Expr, span: Span, hint: Hint) -> hir::Expr {
        let init = self.share_if_place(h);
        self.with_temp("<text>", init, span, span, |lw, v| {
            let s = lw.expr(v, None, Want::Borrow);
            let str_ = lw.cx.ty.str_;
            lw.dynamic_class_match_where(
                s,
                str_,
                |v| hint.fallback((ty::Any::of(v), ty::Str::of(site_param(span)))),
                |lw, c| lw.text_method(c, hint).is_some(),
                |lw, c, read| match lw.text_method(c, hint) {
                    Some(m) => lw.text_method_call(&m, read, &site_param(span)),
                    None => lw.error_expr(span),
                },
                span,
            )
        })
    }

    /// The text of the class instance `read` (inside a text helper, whose `at` its stops
    /// report; elsewhere a variable holding the call site) as `m` says:
    /// `read[Symbol.toPrimitive](hint)`, or its `OrdinaryToPrimitive` methods in turn (`anyPrimTry(read.valueOf(), at) ?? anyPrimText(read.toString(), at)`),
    /// the result written with `ToString`.
    pub(super) fn text_method_call(
        &mut self,
        m: &TextMethod,
        read: ast::Expr,
        at: &ast::Expr,
    ) -> hir::Expr {
        let span = at.span;
        let at = || ty::Str::of(at.clone());
        let text = match m {
            &TextMethod::Proxy(hint) => {
                let lit = synth(ast::ExprKind::Lit(ast::Lit::Str(hint.name().into())), span);
                hooks::any_proxy_text(ty::Any::of(read), ty::Str::of(lit), at()).ast(span)
            }
            &TextMethod::Record(hint) => hint.record((ty::Any::of(read), at())).ast(span),
            TextMethod::ToPrimitive(hint) => {
                let args = hint
                    .map(|h| synth(ast::ExprKind::Lit(ast::Lit::Str(h.into())), span))
                    .into_iter()
                    .collect();
                let call = method_call(read, "[Symbol.toPrimitive]", args, span);
                hooks::any_prim_text(ty::Any::of(call), at()).ast(span)
            }
            TextMethod::Ordinary { methods, inherited } => {
                let mut parts = vec![];
                let mut ended = false;
                for (i, &(name, primitive)) in methods.iter().enumerate() {
                    let call = method_call(read.clone(), name, vec![], span);
                    if primitive || (i + 1 == methods.len() && !inherited) {
                        parts.push(hooks::any_prim_text(ty::Any::of(call), at()).ast(span));
                        ended = true;
                        break;
                    }
                    parts.push(hooks::any_prim_try(ty::Any::of(call), at()).ast(span));
                }
                if !ended {
                    parts.push(hooks::any_text(ty::Any::of(read), at()).ast(span));
                }
                let mut parts = parts.into_iter().rev();
                let Some(mut text) = parts.next() else {
                    return self.error_expr(span);
                };
                for p in parts {
                    let kind = ast::ExprKind::Binary {
                        op: ast::BinaryOp::Nullish,
                        lhs: Box::new(p),
                        rhs: Box::new(text),
                    };
                    text = synth(kind, span);
                }
                text
            }
        };
        self.expr(&text, None, Want::Move)
    }

    /// The method an instance of class `c` (its own or a base class's) is written by with
    /// `hint`, if any.
    pub(super) fn text_method(&mut self, c: DefId, hint: Hint) -> Option<TextMethod> {
        if self.cx.prelude_adt("Proxy") == Some(c) {
            // Only where the program has `Proxy` (`uses_proxy`: by units, a std body that asked
            // is checked again for a program whose answer differs, as std's unit has `Proxy`).
            return self.uses_proxy().then_some(TextMethod::Proxy(hint));
        }
        // Only a record can have no prototype, and only where `Object.create(null)` is called:
        // other values never pay for the test.
        if self.cx.has_null_prototypes() && self.cx.prelude_adt("Record") == Some(c) {
            return Some(TextMethod::Record(hint));
        }
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let params: Vec<_> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let to_primitive = self.callable_method(c, &params, "[Symbol.toPrimitive]");
        if let Some((_, arity)) = to_primitive.filter(|&(_, arity)| arity <= 1) {
            return Some(TextMethod::ToPrimitive((arity == 1).then(|| hint.name())));
        }
        let method = |lw: &mut Self, name: &'static str| {
            let found = lw.callable_method(c, &params, name);
            let (ret, arity) = found.or_else(|| Some((lw.text_field(c, name)?, 0)))?;
            (arity == 0).then(|| (name, lw.primitive_ty(ret)))
        };
        let to_string = method(self, "toString");
        // A `Date`'s `[Symbol.toPrimitive]` writes it as a string for the `"default"` hint too.
        let date = self
            .cx
            .prelude_adt("Date")
            .is_some_and(|d| self.cx.class_extends(c, d));
        let value_of = match date {
            true => None,
            false => method(self, "valueOf"),
        };
        let (methods, inherited) = match hint {
            // Without a `toString` of its own, `Object.prototype.toString` writes it.
            Hint::String => (std::iter::once(to_string?).chain(value_of).collect(), false),
            Hint::Default => {
                let methods: Vec<_> = value_of.into_iter().chain(to_string).collect();
                if methods.is_empty() {
                    return None;
                }
                (methods, to_string.is_none())
            }
        };
        Some(TextMethod::Ordinary { methods, inherited })
    }

    /// The result type of class `c`'s instance method `name` (its own or inherited) and how
    /// many arguments it takes: 0 when every parameter has a default, else its parameter count.
    pub(super) fn callable_method(
        &mut self,
        c: DefId,
        params: &[TyId],
        name: &str,
    ) -> Option<(TyId, usize)> {
        let Some(crate::collect::Found::Class { m, .. }) =
            crate::collect::lookup_method(self.cx, c, params, name)
        else {
            return None;
        };
        if m.is_static {
            return None;
        }
        crate::body::param_defaults(self.cx, m.def);
        let f = self.cx.fn_info(m.def);
        if f.is_async || f.is_generator || f.is_async_gen {
            return None;
        }
        let arity = match f.params.iter().all(|p| p.default.is_some()) {
            true => 0,
            false => f.params.len(),
        };
        // Written without a return type, it is what the body returns: checked now, unless this
        // is that body (`valueOf() { return "" + this.next; }`), whose result is not known yet.
        let (known, at) = (matches!(f.ret_source, RetSource::Known), f.name_span);
        let ret = match known || f.state == BodyState::InProgress {
            true => f.ret,
            false => crate::body::returns::ret_of(self.cx, m.def, at),
        };
        Some((ret, arity))
    }

    /// `String(x)` of an `x` whose type is a type parameter `T` (issue #1462):
    /// `HoldsDynamic(<T>) ? <x's text as an any's> : ToString(x)`, a condition fixed per
    /// instantiation, so `T = any` (`unknown`, `object`) writes the value held as `String(x)`
    /// of an `any` does (`[object Object]`, its own `toString()`), and the other instantiations
    /// lower only `ToString(x)`, the code they had without the test. Each branch evaluates `x`
    /// (one runs); the test's probe is `NullAs` (never evaluated). `Err` gives `h` back for
    /// other types.
    ///
    /// `implicit`: a template part or a `+` operand, where the dynamic branch writes the value
    /// as such a part of an `any` (a symbol throws); with `Hint::Default` (`+`), a class
    /// instance takes that branch too, which asks for its `valueOf()` first; so does one with
    /// `Hint::String` in a program with a `[Symbol.toPrimitive]` ([`Self::program_to_primitive`]).
    pub(crate) fn param_text(
        &mut self,
        h: hir::Expr,
        what: &str,
        hint: Hint,
        implicit: bool,
    ) -> Result<hir::Expr, hir::Expr> {
        if !matches!(self.cx.ty.kind(h.ty), TyKind::Param(_)) || !self.writes_dynamic_text() {
            return Err(h);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let (span, bool_, str_) = (h.span, self.cx.ty.bool_, self.cx.ty.str_);
        let probe = self.intrinsic(Intrinsic::NullAs, vec![], h.ty, span);
        // A class instance with the hint `"string"` too where a class may have a
        // `[Symbol.toPrimitive]` (#5385).
        let test = match hint {
            Hint::String if !self.program_to_primitive() => Intrinsic::HoldsDynamic,
            _ => Intrinsic::HoldsDynamicOrClass,
        };
        let cond = self.intrinsic(test, vec![probe], bool_, span);
        let value = self.share_if_place(h.clone());
        let value = self.coerce(value, any);
        let then = match implicit {
            true => self.implicit_any_text(value, what, hint),
            false => self.dynamic_text_as(value, span, hint),
        };
        let els = self.js_text_static(h, what);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        Ok(self.mk(kind, str_, span))
    }

    /// A class instance `h` as the operand of a string `+`, whose hint (`"default"`) asks for
    /// its `valueOf()` before its `toString()`: the text of what its own (or a base class's)
    /// `valueOf()` returns when that is a primitive (`"" + celsius` is `"21"`), as in JS. A
    /// `Date` is written by its `toString()` (its `[Symbol.toPrimitive]` takes `"default"` as
    /// `"string"`). `Err` gives `h` back otherwise.
    pub(crate) fn concat_value_of(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        if !self.concat_value_of_class(h.ty) {
            return Err(h);
        }
        let span = h.span;
        let Some(call) = self.method_call_hir(h.clone(), "valueOf", span) else {
            return Err(h);
        };
        if call.ty == self.cx.ty.str_ {
            return Ok(call);
        }
        let str_ = self.cx.ty.str_;
        Ok(self.intrinsic(Intrinsic::ToString, vec![call], str_, span))
    }

    /// Is `t` a class (no `Date`) whose `valueOf()`, callable without arguments, returns a
    /// primitive, and that has no `[Symbol.toPrimitive]` ([`Self::concat_value_of`])?
    pub(crate) fn concat_value_of_class(&mut self, t: TyId) -> bool {
        (self.value_of_result(t)).is_some_and(|(_, ret)| self.primitive_ty(ret))
    }

    /// The class (no `Date`) or object literal's type `t` is and what its `valueOf()`, callable without arguments,
    /// returns for the type arguments of `t`; `None` without one, or with a
    /// `[Symbol.toPrimitive]`, which `+` asks instead.
    pub(super) fn value_of_result(&mut self, t: TyId) -> Option<(DefId, TyId)> {
        let (c, args) = self.adt_of(t)?;
        let date = self.cx.prelude_adt("Date");
        let object = matches!(self.cx.adt(c)?.kind, AdtKind::Class | AdtKind::Anon);
        if !object || date.is_some_and(|d| self.cx.class_extends(c, d)) {
            return None;
        }
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let params: Vec<_> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let to_primitive = self.callable_method(c, &params, "[Symbol.toPrimitive]");
        let value_of = self.callable_method(c, &params, "valueOf");
        let value_of = value_of.or_else(|| Some((self.text_field(c, "valueOf")?, 0)));
        match value_of {
            Some((ret, 0)) if to_primitive.is_none() => Some((c, self.cx.subst(ret, &args))),
            _ => None,
        }
    }

    /// What the function without parameters in a field `name` (`valueOf`, `toString`) of `c`
    /// returns, in the class's own terms: `valueOf = () => 12`, and an object literal's
    /// `valueOf() { … }`. A class's `toString` field is written by its own rules.
    pub(super) fn text_field(&self, c: DefId, name: &str) -> Option<TyId> {
        let adt = self.cx.adt(c)?;
        if name == "toString" && adt.kind != AdtKind::Anon {
            return None;
        }
        let field = adt.fields.iter().find(|f| f.name == name)?;
        match self.cx.ty.kind(field.ty) {
            TyKind::FnPtr { params, ret, .. } if params.is_empty() => Some(*ret),
            _ => None,
        }
    }

    /// Is `t` a `string`, number or boolean (a `valueOf()` result `ToPrimitive` keeps)?
    pub(super) fn primitive_ty(&mut self, t: TyId) -> bool {
        let w = self.cx.widened(t);
        let ty = &self.cx.ty;
        w == ty.str_ || w == ty.bool_ || ty.is_numeric(w)
    }

    /// Is `xs.join(sep)` of an `xs` of type `t` [`Self::dynamic_list_join`]'s?
    pub(crate) fn joins_dynamic(&mut self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Array(_))
            && self.writes_dynamic_text()
            && (self.holds_dynamic_elems(t) || self.iface_text(t))
    }

    /// `xs.join(sep)` of an array holding `any`, `unknown` or `object` values or interface values
    /// (whose class writes them: `iface_text`), as `joins_dynamic` says:
    /// the hook `anyJoin(xs, sep)`, which writes each element as `String(x)` writes it.
    pub(crate) fn dynamic_list_join(
        &mut self,
        recv: hir::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return self.error_expr(span);
        };
        self.note_dyn_members();
        let init = self.share_if_place(recv);
        let init = self.coerce(init, any);
        self.with_temp("<list>", init, span, span, |lw, v| {
            let comma = || synth(ast::ExprKind::Lit(ast::Lit::Str(",".into())), span);
            let sep = args.first().cloned().unwrap_or_else(comma);
            let call = hooks::any_join(
                ty::Any::of(v.clone()),
                ty::Str::of(sep),
                text_site_arg(span),
            );
            lw.text_helper_call(call, span)
        })
    }

    /// Does `t` hold `any`, `unknown` or `object` values in its arrays or tuples (`any[]`,
    /// `object[][]`, `[any, number]`, also `any[] | null`)? Such a list is written as
    /// JavaScript's `join` writes it (`anyJoin`), each element as `String(x)` writes it, not
    /// as `console.log` prints it. So is one of a union with such a list in it (`(number |
    /// any[])[]`), and of a class whose `toString()` may give an object (`toString(): any`,
    /// #1465).
    pub(crate) fn holds_dynamic_elems(&mut self, t: TyId) -> bool {
        self.holds_dynamic_depth(t, 0)
    }

    /// Is `t` a class whose `toString()`, called without arguments, gives a value that may be an
    /// object, and can an instance of it be held in an `any` (none with a lock can)?
    fn loose_to_string(&mut self, t: TyId) -> bool {
        let Some((c, _)) = self.cx.class_of(t) else {
            return false;
        };
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let params: Vec<_> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let Some((ret, 0)) = self.callable_method(c, &params, "toString") else {
            return false;
        };
        self.may_be_object(ret) && !self.may_hold_lock(t, &mut vec![])
    }

    /// May an element of type `t` have a tag that its text is to have (`may_have_tag`), and can it be
    /// held in an `any`?
    fn tagged_elem(&mut self, t: TyId) -> bool {
        self.may_have_tag(t) && !self.may_hold_lock(t, &mut vec![])
    }

    /// May a value of type `t`, what a `valueOf()` or `toString()` gives, be an object or a
    /// primitive? Not told of nothing (`void`), which is no value to look at, nor of a type
    /// parameter's, which an instance's is.
    pub(super) fn may_be_object(&mut self, t: TyId) -> bool {
        let ty = &self.cx.ty;
        let known = t == ty.unit || t == ty.never || t == ty.error;
        !known && !self.primitive_ty(t) && !self.cx.has_type_params(t)
    }

    fn holds_dynamic_depth(&mut self, t: TyId, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        let elems = match self.cx.ty.kind(t) {
            // `any[] | null`: written as the array or `null`.
            TyKind::Option(inner, _) => return self.holds_dynamic_depth(*inner, depth + 1),
            TyKind::Array(e) => vec![*e],
            TyKind::Tuple(es) => es.clone(),
            _ => return false,
        };
        // An element of a dynamic type, or that or a nothing (`(object | null)[]`, #2144).
        let dynamic = |s: &Self, e: TyId| {
            let core = s.cx.ty.opt_payload(e).unwrap_or(e);
            s.cx.dynamic(core).is_some()
        };
        elems.into_iter().any(|e| {
            let core = self.without_nothing(e);
            let members = self.cx.union_members(core).unwrap_or_default();
            dynamic(self, e)
                || self.loose_to_string(core)
                || self.tagged_elem(core)
                || self.holds_dynamic_depth(e, depth + 1)
                || (members.into_iter()).any(|m| self.holds_dynamic_depth(m, depth + 1))
        })
    }
}

/// The object and the arguments of `e` when it is a call `o.concat(a, …)` with nothing optional.
fn concat_call(e: &ast::Expr) -> Option<(&ast::Expr, &[ast::Expr])> {
    let ast::ExprKind::Call {
        callee,
        type_args,
        args,
        optional: false,
    } = &super::method_value::strip_parens(e).kind
    else {
        return None;
    };
    match &callee.kind {
        ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } if prop.name == "concat" && type_args.is_empty() && !args.is_empty() => {
            Some((object, args))
        }
        _ => None,
    }
}
