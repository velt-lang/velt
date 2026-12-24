//! `JSON.stringify(value, replacer, space)`: one call of a prelude walk (`json_spaced_call`)
//! with the value, the replacer and `space`, evaluated in that order before the value is written,
//! as JS reads its arguments first: `JSON.stringify(value)` (generated for the value's type), the
//! same written while a replacer array's property list applies (strings or numbers; one only
//! known at run time, an `any`, as Node reads it), or with a replacer function the walk of the
//! value as JavaScript walks it; each laid out again with the property list and `space`'s gap (a
//! number or a string). `JSON.stringify(value)` alone never comes here.

use velt_common::std_hooks::{hook_index as ix, Hook, HOOKS};
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::any::Dynamic;
use crate::body::{FnCx, Want};
use crate::ctx::{Ctx, Item};
use crate::hir::{self, Callee, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `JSON.stringify(value, replacer, space?)` on the prelude's `JSON`, or the error for
    /// `JSON.parse(text, reviver)` (`json_parse_reviver`); `None` for any other call.
    pub(super) fn json_stringify_layout(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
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
        // `JSON.stringify` of a literal with accessors: of it as an `any` (literal_iface.rs).
        if let Some(h) = self.json_literal_iface(callee, type_args, args, None, span) {
            return Some(h);
        }
        if !matches!(prop.name.as_str(), "stringify" | "parse")
            || args.len() < 2
            || crate::global_this::global_spelling(&o.name) != "JSON"
        {
            return None;
        }
        if self.is_local_name(&o.name) || !self.is_prelude_json(o) {
            return None;
        }
        if prop.name == "parse" {
            return self.json_parse_reviver(&args[1], span);
        }
        if args.len() > 3 {
            self.arg_count_error("`JSON.stringify`", 1, 3, args.len(), span);
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        }
        let text = self.call(callee, type_args, &args[..1], false, None, span);
        let text = self.json_tried_call(text, &args[0], span);
        let replacer = self.json_replacer_fn(&args[1]);
        let space = match args.get(2) {
            Some(a) => self.json_space(a),
            None => self.json_no_space(span),
        };
        // The value, the replacer and `space` are evaluated before the value is written, as JS
        // reads its arguments first: one prelude call takes them all and writes the value.
        let (walk, extra) = match replacer {
            Ok(Replacer::Walk(f)) => (ix::json_stringify_replaced_spaced, Some(f)),
            Ok(Replacer::WalkAny(f)) => (ix::json_stringify_replaced_any_spaced, Some(f)),
            Ok(Replacer::This(f)) => (ix::json_stringify_this_spaced, Some(f)),
            Err((keys, true)) => (ix::json_stringify_listed, Some(keys)),
            Err((_, false)) => (ix::json_stringify_spaced, None),
        };
        let replaced = walk == ix::json_stringify_replaced_spaced
            || walk == ix::json_stringify_replaced_any_spaced
            || walk == ix::json_stringify_this_spaced;
        let walk = (&HOOKS[walk], replaced);
        Some(self.json_spaced_call(text, walk, extra, space, span))
    }

    /// `JSON.stringify(x)`, checked as `call`, as `json_spaced_call` takes it. Inside a remembered
    /// trial it is a placeholder of its type (`json_literal_iface`): a call of a placeholder of
    /// `x`'s type then, which the trial drops, so that what the walk throws is still noted (#6149).
    fn json_tried_call(&mut self, call: hir::Expr, x: &ast::Expr, span: Span) -> hir::Expr {
        if self.memo_trials == 0 || matches!(call.kind, H::Call { .. }) {
            return call;
        }
        let Some(d) = self.cx.hook_fn(&HOOKS[ix::json_stringify_spaced], span) else {
            return self.error_expr(span);
        };
        let Some(t) = self.remembered_type(x) else {
            return self.error_expr(span);
        };
        let mut value = self.error_expr(x.span);
        value.ty = t;
        let kind = H::Call {
            callee: Callee::Def(d, vec![t]),
            args: vec![value],
        };
        self.mk(kind, call.ty, span)
    }

    /// The parts of a literal that a call only writes: the value of `JSON.stringify({ v })`, the
    /// elements of `[a, b].join()` (`mark_shown`).
    pub(super) fn mark_written_parts(&mut self, callee: &ast::Expr, args: &[ast::Expr]) {
        let ast::ExprKind::Member { object, prop, .. } = &callee.kind else {
            return;
        };
        let written = match (&object.kind, prop.name.as_str()) {
            (ast::ExprKind::Array(_), "join") => Some(&**object),
            (ast::ExprKind::Ident(o), "stringify") if o.name == "JSON" => {
                args.first().filter(|_| self.is_prelude_json(o))
            }
            _ => None,
        };
        let literal = |e: &&ast::Expr| {
            matches!(
                super::object_builtins::strip_parens(e).kind,
                ast::ExprKind::Array(_) | ast::ExprKind::Object(_)
            )
        };
        if let Some(e) = written.filter(literal) {
            if self.has_breakable_narrowing() {
                self.mark_shown(e);
            }
        }
    }

    /// Whether `o` (written `JSON` or `globalThis.JSON`'s spelling) names the prelude's `JSON` here.
    pub(super) fn is_prelude_json(&mut self, o: &ast::Ident) -> bool {
        let Some(json) = self.cx.prelude_adt("JSON") else {
            return false;
        };
        matches!(self.cx.lookup_item_at(self.module, "JSON", o.span), Some(Item::Def(d)) if d == json)
    }

    /// The prelude's `JsonReplacer`, the replacer parameter of `jsonStringifyReplaced` (its module
    /// demanded): asked only for a replacer that is a function.
    fn replacer_type(&mut self, span: Span) -> Option<TyId> {
        let d = self.cx.hook_fn(&HOOKS[ix::json_stringify_replaced], span)?;
        self.cx.try_fn(d)?.params.get(1).map(|p| p.ty)
    }

    /// The replacer, checked once: a function (an arrow or function expression, or a function
    /// value) is checked as the prelude's `JsonReplacer`,
    /// `(key: string, value: JsonValue) => JsonValue | undefined`, and is returned as `Ok`; an
    /// array of keys or `null` gives `Err` with what `json_replacer` makes of it.
    fn json_replacer_fn(&mut self, a: &ast::Expr) -> Result<Replacer, (hir::Expr, bool)> {
        // An arrow or function expression must write its value parameter `JsonValue`
        // (`json_callbacks`); its other parameters take their types from `JsonReplacer`. One
        // written `any` or `unknown` is checked below, as a function value is.
        match self.json_callback_typed(a, "`JSON.stringify`", true) {
            Some(false) => return Ok(Replacer::Walk(self.error_expr(a.span))),
            Some(true) => {
                if let Some(pty) = self.replacer_type(a.span) {
                    let h = self.json_replacer_arg(a, pty);
                    return Ok(Replacer::Walk(self.coerce(h, pty)));
                }
            }
            None => {
                if let Some(h) = self.json_any_arrow(a) {
                    return Ok(Replacer::WalkAny(h));
                }
            }
        }
        if is_null(a) {
            return Err((self.str_lit("", a.span), false));
        }
        let h = self.expr(a, None, Want::Borrow);
        let is_fn = matches!(
            self.cx.ty.kind(h.ty),
            TyKind::FnPtr { .. } | TyKind::Closure(_)
        );
        if let Some(pty) = is_fn.then(|| self.replacer_type(a.span)).flatten() {
            // One that returns `any`: what it returns is converted as Node writes it.
            let h = match self.json_replacer_of_any(h) {
                Ok(w) => return Ok(Replacer::WalkAny(w)),
                Err(h) => h,
            };
            // Any other function is a `JsonReplacer` as a whole, or the error below.
            match self.try_coerce(h, pty) {
                Ok(h) => return Ok(Replacer::Walk(h)),
                Err(h) => return Err(self.json_replacer(h, a.span)),
            }
        }
        // A `function (this: any, key, value)`, held as a `Function`: called with Node's holder.
        if self.json_replacer_this(&h) {
            return Ok(Replacer::This(h));
        }
        Err(self.json_replacer(h, a.span))
    }

    /// An arrow written in place whose value parameter is `any` or `unknown` and whose result is
    /// `any`, `unknown` or not written (`(k: string, v: any) => …`), checked as the parameter of
    /// `jsonStringifyReplacedAnySpaced` it is passed to, as a call of a function taking it
    /// would check it: it is lent to the walk, and what it captures is only borrowed, so it may
    /// read the variable being written (#3943). `None` for any other replacer.
    fn json_any_arrow(&mut self, a: &ast::Expr) -> Option<hir::Expr> {
        let ast::ExprKind::Arrow {
            type_params,
            ret,
            is_async: false,
            ..
        } = &a.kind
        else {
            return None;
        };
        if !type_params.is_empty() || ret.as_ref().is_some_and(|t| !self.names_dynamic(t)) {
            return None;
        }
        let d = self
            .cx
            .hook_fn(&HOOKS[ix::json_stringify_replaced_any_spaced], a.span)?;
        let pty = self.cx.try_fn(d)?.params.get(1)?.ty;
        let h = self.json_replacer_arg(a, pty);
        Some(self.coerce(h, pty))
    }

    /// The replacer `a` checked as the argument of type `pty` the walk takes: an arrow written
    /// in place is passed directly, so it does not escape (as a call's arrow argument,
    /// `args::arrow_arg`), and it borrows what it captures: the walk only lends it (`@lent`).
    fn json_replacer_arg(&mut self, a: &ast::Expr, pty: TyId) -> hir::Expr {
        match a.kind {
            ast::ExprKind::Arrow { .. } => self.closure(a, Some(pty), false),
            _ => self.expr(a, Some(pty), Want::Borrow),
        }
    }

    /// Is the replacer `h` of type `Function` (`function rep(this: any, k: string, v: any)`)? Its
    /// walk is the prelude's `jsonStringifyThisSpaced(value, h, space)`, which calls it with the
    /// object holding the member as `this`, as Node does (#3943).
    fn json_replacer_this(&self, h: &hir::Expr) -> bool {
        matches!(self.cx.dynamic(h.ty), Some(Dynamic::Function))
    }

    /// The replacer function `h` when it returns `any` or `unknown` (`(k: string, v: any): any`),
    /// as the prelude's `jsonStringifyReplacedAnySpaced` takes it: its walk converts what `h`
    /// returns as Node writes it, where a plain conversion would take only a `JsonValue` (#3871).
    /// `h` is only lent to the walk, so an arrow capturing the value being written is not made
    /// to own it (#3943). `Err(h)` for any other function, or one that does not fit
    /// `(key: string, value: any) => any`.
    fn json_replacer_of_any(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        let ret = match self.cx.ty.kind(h.ty).clone() {
            TyKind::FnPtr { ret, .. } => ret,
            TyKind::Closure(d) => match self.cx.try_fn(d) {
                Some(f) => f.ret,
                None => return Err(h),
            },
            _ => return Err(h),
        };
        if !matches!(self.cx.dynamic(ret), Some(Dynamic::Any | Dynamic::Unknown)) {
            return Err(h);
        }
        let Some(d) = self
            .cx
            .hook_fn(&HOOKS[ix::json_stringify_replaced_any_spaced], h.span)
        else {
            return Err(h);
        };
        let Some(pty) = self.cx.try_fn(d).map(|f| f.params[1].ty) else {
            return Err(h);
        };
        self.try_coerce(h, pty)
    }

    /// `JSON.stringify(value)` (`call`, checked) with the replacer and `space` (checked): the
    /// prelude's `walk(value, extra, space)` (`extra`, when the walk takes one: the replacer
    /// function, or the replacer array's JSON text). `jsonStringifySpaced<T>` writes the value
    /// as `JSON.stringify<T>`; `jsonStringifyListed<T>` while the array applies, so that a member
    /// it leaves out is not read, neither its getter nor its `toJSON` called (#3767);
    /// `jsonStringifyReplacedSpaced<T>` walks it as JavaScript does, its `toJSON(key)` and the
    /// replacer per key (#3774); `jsonStringifyThisSpaced(value, f)` does that for a replacer of
    /// type `Function` ([`Replacer::This`]), over the value as an `any`. Each lays the text out
    /// with `space` after. `replaced`: the walk runs a replacer, which `jsonChecked` ends. A call
    /// already in error stays one.
    fn json_spaced_call(
        &mut self,
        call: hir::Expr,
        (walk, replaced): (&'static Hook, bool),
        extra: Option<hir::Expr>,
        space: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let str_ = self.cx.ty.str_;
        if call.ty == self.cx.ty.error {
            return self.error_expr(span);
        }
        let H::Call {
            callee: Callee::Def(_, targs),
            mut args,
        } = call.kind
        else {
            panic!("ICE: `JSON.stringify(value)` checked to something other than a direct call");
        };
        let (Some(value), true) = (args.pop(), args.is_empty()) else {
            panic!("ICE: `JSON.stringify(value)` checked to a call without one argument");
        };
        let Some(d) = self.cx.hook_fn(walk, span) else {
            if self.cx.loads.is_none() {
                self.cx.err(
                    "`JSON.stringify` with a replacer or `space` needs the prelude (std/prelude)",
                    span,
                );
            }
            return self.error_expr(span);
        };
        // `jsonStringifyThisSpaced` walks the value as an `any`.
        let (value, targs) = match self.cx.fn_info(d).generics.names.is_empty() {
            true => {
                let pty = self.cx.fn_info(d).params[0].ty;
                (self.coerce(value, pty), vec![])
            }
            false => (value, targs),
        };
        // A walk throws a `TypeError` for a root replaced by `undefined`, and what the replacer
        // throws.
        self.call_throws(d, &targs, str_, span);
        let mut args = vec![value];
        args.extend(extra);
        args.push(space);
        let kind = H::Call {
            callee: Callee::Def(d, targs),
            args,
        };
        let text = self.mk(kind, str_, span);
        if !replaced {
            return text;
        }
        // What the value's getters and `toJSON`s threw.
        let Some(d) = self.cx.hook_fn(&HOOKS[ix::json_checked], span) else {
            return self.error_expr(span);
        };
        self.call_throws(d, &[], str_, span);
        let kind = H::Call {
            callee: Callee::Def(d, vec![]),
            args: vec![text],
        };
        self.mk(kind, str_, span)
    }

    /// The replacer `h` (checked; not a function, not `null`): its keys' JSON text and whether
    /// it filters.
    fn json_replacer(&mut self, h: hir::Expr, span: Span) -> (hir::Expr, bool) {
        let str_ = self.cx.ty.str_;
        let elem = self.cx.ty.array_elem(h.ty).map(|e| self.cx.widened(e));
        let helper = match elem {
            Some(e) if e == str_ => Some(ix::json_keys),
            Some(e) if self.cx.ty.is_float(e) => Some(ix::json_number_keys),
            _ => None,
        };
        // `[]` (a `never[]`): no key is written.
        if elem.is_some_and(|e| self.cx.ty.is_bottom(e)) {
            return (self.str_lit("[]", span), true);
        }
        if let Some(f) = helper {
            return (self.json_helper_call(f, vec![h], str_, span), true);
        }
        // Keys of mixed or other number types, or a replacer only known at run time: read as
        // Node reads them, from the value as an `any` (`jsonAnyKeys`).
        let dynamic = matches!(self.cx.dynamic(h.ty), Some(Dynamic::Any | Dynamic::Unknown));
        if dynamic || elem.is_some_and(|e| self.json_key_type(e)) {
            if let Some(any) = self.cx.any_type() {
                let h = self.coerce(h, any);
                return (
                    self.json_helper_call(ix::json_any_keys, vec![h], str_, span),
                    true,
                );
            }
        }
        if h.ty != self.cx.ty.error {
            let note = match self.cx.ty.kind(h.ty) {
                TyKind::FnPtr { .. } | TyKind::Closure(_) => {
                    "a replacer function takes `(key: string, value: JsonValue)` and returns `JsonValue | undefined`"
                }
                _ => "pass an array of the keys to write (strings or numbers), or `null`",
            };
            let found = self.cx.display(h.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("the replacer of `JSON.stringify` cannot be a `{found}`"),
                    span,
                )
                .with_note(note),
            );
        }
        (self.error_expr(span), true)
    }

    /// Can an element of type `e` be a key of a replacer array: a string or a number of any type,
    /// or a union of those (literal members widened)?
    fn json_key_type(&mut self, e: TyId) -> bool {
        let one = |cx: &mut Ctx, t: TyId| {
            let t = cx.widened(t);
            t == cx.ty.str_ || cx.ty.is_numeric(t)
        };
        match self.cx.union_members(e) {
            Some(members) => !members.is_empty() && members.into_iter().all(|m| one(self.cx, m)),
            None => one(self.cx, e),
        }
    }

    /// `space` as the layout reads it (the prelude's `[gap, breaks]`): `jsonSpaceOfString` of a
    /// string, `jsonSpaceOfNumber` of a number, none for `null`.
    fn json_space(&mut self, a: &ast::Expr) -> hir::Expr {
        let span = a.span;
        if is_null(a) {
            return self.json_no_space(span);
        }
        let f64 = self.cx.ty.f64;
        let h = self.expr(a, Some(f64), Want::Borrow);
        let h = self.unbrand(h);
        let t = self.cx.widened(h.ty);
        let str_ = self.cx.ty.str_;
        if t == str_ {
            let h = self.coerce(h, str_);
            return self.json_space_call(ix::json_space_of_string, h, span);
        }
        if self.cx.ty.is_numeric(t) {
            let h = match self.try_coerce(h, f64) {
                Ok(h) => h,
                Err(h) => self.mk(H::Cast(Box::new(h)), f64, span),
            };
            return self.json_space_call(ix::json_space_of_number, h, span);
        }
        if t != self.cx.ty.error && !self.cx.ty.is_bottom(t) {
            let found = self.cx.display(h.ty);
            self.cx.err(
                format!("the `space` of `JSON.stringify` is a number or a string, not a `{found}`"),
                span,
            );
        }
        self.error_expr(span)
    }

    /// No `space` (`jsonSpaceOfString("")`).
    fn json_no_space(&mut self, span: Span) -> hir::Expr {
        let empty = self.str_lit("", span);
        self.json_space_call(ix::json_space_of_string, empty, span)
    }

    /// The call of row `hook` (`jsonSpaceOfString`, `jsonSpaceOfNumber`) of `arg`, which makes a
    /// `space` the layout reads.
    fn json_space_call(&mut self, hook: usize, arg: hir::Expr, span: Span) -> hir::Expr {
        let Some(ty) = (self.cx.hook_fn(&HOOKS[hook], span)).map(|d| self.cx.fn_info(d).ret) else {
            return self.error_expr(span);
        };
        self.json_helper_call(hook, vec![arg], ty, span)
    }

    /// A call of the prelude's helper of row `hook` of the hook table (a function the compiler
    /// calls itself).
    fn json_helper_call(
        &mut self,
        hook: usize,
        args: Vec<hir::Expr>,
        ty: TyId,
        span: Span,
    ) -> hir::Expr {
        let Some(d) = self.cx.hook_fn(&HOOKS[hook], span) else {
            return self.error_expr(span);
        };
        // The layout helpers may throw (`jsonAnyKeys` a `TypeError`).
        self.call_throws(d, &[], ty, span);
        let kind = H::Call {
            callee: Callee::Def(d, vec![]),
            args,
        };
        self.mk(kind, ty, span)
    }
}

/// Is `e` a literal `null` or `undefined` (a replacer or `space` JS reads as none)?
fn is_null(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Null) => true,
        ast::ExprKind::Paren(x) => is_null(x),
        _ => crate::body::defaults::is_undefined(e),
    }
}

/// A replacer function of `JSON.stringify`, checked.
enum Replacer {
    /// A `JsonReplacer`, for the typed walks (`jsonStringifyReplaced`).
    Walk(hir::Expr),
    /// A replacer returning `any`, for the same walks (`jsonStringifyReplacedAnySpaced`).
    WalkAny(hir::Expr),
    /// A `Function` (`function (this: any, key, value)`), for the walk over the value as an `any`
    /// that gives it its holder as `this` (`jsonStringifyThis`).
    This(hir::Expr),
}
