//! `JSON.stringify(value, replacer, space)`: `JSON.stringify(value)` (unchanged, generated for
//! the value's type), or with a replacer function the prelude's `jsonStringifyReplaced` (the
//! value walked as JavaScript walks it), laid out again by the prelude's `jsonRelayout` with JS's
//! property list (an array replacer of strings or numbers, or `null`; one only known at run time,
//! an `any`, as Node reads it) and gap (`space`, a number or a string).
//! `JSON.stringify(value)` alone never comes here.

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
            || o.name != "JSON"
        {
            return None;
        }
        if self.is_local_name("JSON") {
            return None;
        }
        let json = self.cx.prelude_adt("JSON")?;
        if !matches!(self.cx.lookup_item_at(self.module, "JSON", o.span), Some(Item::Def(d)) if d == json)
        {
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
        let (text, keys, filter) = match self.json_replacer_fn(&args[1]) {
            // A replacer function walks the value as it is written; then only `space` lays it out.
            Ok(Replacer::Walk(f)) => {
                let text = self.json_replaced_call(text, f, span, "jsonStringifyReplaced");
                (text, self.str_lit("", span), false)
            }
            Ok(Replacer::This(f)) => {
                let text = self.json_replaced_call(text, f, span, "jsonStringifyThis");
                (text, self.str_lit("", span), false)
            }
            Err((keys, filter)) => (text, keys, filter),
        };
        let (helper, gap) = match args.get(2) {
            Some(a) => self.json_gap(a),
            None => ("jsonRelayout", self.str_lit("", span)),
        };
        if filter {
            return Some(self.json_listed_call(text, keys, (helper, gap), span));
        }
        let b = self.cx.ty.bool_;
        let filter = self.mk(H::Lit(hir::Lit::Bool(filter)), b, span);
        let str_ = self.cx.ty.str_;
        Some(self.json_helper_call(helper, vec![text, keys, filter, gap], str_, span))
    }

    /// The replacer, checked once: a function (an arrow or function expression, or a function
    /// value) is checked as the prelude's `JsonReplacer`,
    /// `(key: string, value: JsonValue) => JsonValue | undefined`, and is returned as `Ok`; an
    /// array of keys or `null` gives `Err` with what `json_replacer` makes of it.
    fn json_replacer_fn(&mut self, a: &ast::Expr) -> Result<Replacer, (hir::Expr, bool)> {
        let helper = self.cx.prelude_fn("jsonStringifyReplaced");
        let pty = helper.and_then(|d| self.cx.try_fn(d)?.params.get(1).map(|p| p.ty));
        // An arrow or function expression must write its value parameter `JsonValue`
        // (`json_callbacks`); its other parameters take their types from `JsonReplacer`. One
        // written `any` or `unknown` is checked below, as a function value is.
        match self.json_callback_typed(a, "`JSON.stringify`", true) {
            Some(false) => return Ok(Replacer::Walk(self.error_expr(a.span))),
            Some(true) if pty.is_some() => {
                let pty = pty.expect("ICE: checked");
                let h = self.expr(a, Some(pty), Want::Borrow);
                return Ok(Replacer::Walk(self.coerce(h, pty)));
            }
            _ => {}
        }
        if is_null(a) {
            return Err((self.str_lit("", a.span), false));
        }
        let h = self.expr(a, None, Want::Borrow);
        if let (TyKind::FnPtr { .. } | TyKind::Closure(_), Some(pty)) = (self.cx.ty.kind(h.ty), pty)
        {
            // One that returns `any`: what it returns is converted as Node writes it.
            let h = match self.json_replacer_of_any(h) {
                Ok(w) => return Ok(Replacer::Walk(w)),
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

    /// Is the replacer `h` of type `Function` (`function rep(this: any, k: string, v: any)`)? Its
    /// walk is the prelude's `jsonStringifyThis(value, h)`, which calls it with the object holding
    /// the member as `this`, as Node does (#3943).
    fn json_replacer_this(&self, h: &hir::Expr) -> bool {
        matches!(self.cx.dynamic(h.ty), Some(Dynamic::Function))
            && self.cx.prelude_fn("jsonStringifyThis").is_some()
    }

    /// The replacer function `h` when it returns `any` or `unknown` (`(k: string, v: any): any`):
    /// the prelude's `jsonReplacerOfAny(h)`, a `JsonReplacer` that converts what `h` returns as
    /// Node writes it, where a plain conversion would take only a `JsonValue` (#3871). `Err(h)`
    /// for any other function, or one that does not fit `(key: string, value: any) => any`.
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
        let Some(d) = self.cx.prelude_fn("jsonReplacerOfAny") else {
            return Err(h);
        };
        let Some((pty, wrapped)) = self.cx.try_fn(d).map(|f| (f.params[0].ty, f.ret)) else {
            return Err(h);
        };
        let span = h.span;
        let h = self.try_coerce(h, pty)?;
        let kind = H::Call {
            callee: Callee::Def(d, vec![]),
            args: vec![h],
        };
        Ok(self.mk(kind, wrapped, span))
    }

    /// `JSON.stringify(value)` (`call`, checked) with the replacer function `f`: the prelude's
    /// `walk`, `jsonStringifyReplaced<T>(value, f)`, which walks the value as JavaScript does, its
    /// `toJSON(key)` and the replacer per key (#3774), or `jsonStringifyThis(value, f)` for a
    /// replacer of type `Function` ([`Replacer::This`]). A call already in error stays one.
    fn json_replaced_call(
        &mut self,
        call: hir::Expr,
        f: hir::Expr,
        span: Span,
        walk: &str,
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
        let Some(d) = self.cx.prelude_fn(walk) else {
            self.cx.err(
                "`JSON.stringify` with a replacer needs the prelude (std/prelude)",
                span,
            );
            return self.error_expr(span);
        };
        // `jsonStringifyThis` walks the value as an `any`.
        let (value, targs) = match self.cx.fn_info(d).generics.names.is_empty() {
            true => {
                let pty = self.cx.fn_info(d).params[0].ty;
                (self.coerce(value, pty), vec![])
            }
            false => (value, targs),
        };
        // The walk throws a `TypeError` for a root replaced by `undefined`, and what the
        // replacer and the `toJSON` methods throw.
        self.call_throws(d, &targs, str_, span);
        let kind = H::Call {
            callee: Callee::Def(d, targs),
            args: vec![value, f],
        };
        self.mk(kind, str_, span)
    }

    /// `JSON.stringify(value)` (`call`, checked) with the replacer array whose JSON text `keys`
    /// holds and the gap that `helper` lays it out with: the prelude's
    /// `jsonStringifyListed<T>(value, keys, gap)` (or `jsonStringifyListedNumber` for a number
    /// `space`), which writes the value while the list applies, so that a member the list leaves
    /// out is not read, neither its getter nor its `toJSON` called (#3767). The value, the keys
    /// and the gap are evaluated first, as JS evaluates its arguments. A call already in error
    /// stays one.
    fn json_listed_call(
        &mut self,
        call: hir::Expr,
        keys: hir::Expr,
        (helper, gap): (&str, hir::Expr),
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
        let name = match helper {
            "jsonRelayoutNumber" => "jsonStringifyListedNumber",
            _ => "jsonStringifyListed",
        };
        let Some(d) = self.cx.prelude_fn(name) else {
            self.cx.err(
                "`JSON.stringify` with a replacer needs the prelude (std/prelude)",
                span,
            );
            return self.error_expr(span);
        };
        // What the `toJSON` methods throw, and the layout's `TypeError`s.
        self.call_throws(d, &targs, str_, span);
        let kind = H::Call {
            callee: Callee::Def(d, targs),
            args: vec![value, keys, gap],
        };
        self.mk(kind, str_, span)
    }

    /// The replacer `h` (checked; not a function, not `null`): its keys' JSON text and whether
    /// it filters.
    fn json_replacer(&mut self, h: hir::Expr, span: Span) -> (hir::Expr, bool) {
        let str_ = self.cx.ty.str_;
        let elem = self.cx.ty.array_elem(h.ty).map(|e| self.cx.widened(e));
        let helper = match elem {
            Some(e) if e == str_ => Some("jsonKeys"),
            Some(e) if self.cx.ty.is_float(e) => Some("jsonNumberKeys"),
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
                    self.json_helper_call("jsonAnyKeys", vec![h], str_, span),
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

    /// The prelude helper that lays the text out for `space`, and its last argument: the gap of
    /// a string (`null`: none) for `jsonRelayout`, or the number for `jsonRelayoutNumber`.
    fn json_gap(&mut self, a: &ast::Expr) -> (&'static str, hir::Expr) {
        let span = a.span;
        if is_null(a) {
            return ("jsonRelayout", self.str_lit("", span));
        }
        let f64 = self.cx.ty.f64;
        let h = self.expr(a, Some(f64), Want::Borrow);
        let h = self.unbrand(h);
        let t = self.cx.widened(h.ty);
        let str_ = self.cx.ty.str_;
        if t == str_ {
            let h = self.coerce(h, str_);
            let gap = self.json_helper_call("jsonGapOfString", vec![h], str_, span);
            return ("jsonRelayout", gap);
        }
        if self.cx.ty.is_numeric(t) {
            let h = match self.try_coerce(h, f64) {
                Ok(h) => h,
                Err(h) => self.mk(H::Cast(Box::new(h)), f64, span),
            };
            return ("jsonRelayoutNumber", h);
        }
        if t != self.cx.ty.error && !self.cx.ty.is_bottom(t) {
            let found = self.cx.display(h.ty);
            self.cx.err(
                format!("the `space` of `JSON.stringify` is a number or a string, not a `{found}`"),
                span,
            );
        }
        ("jsonRelayout", self.error_expr(span))
    }

    /// A call of the prelude's helper `name` (a function the compiler calls itself).
    fn json_helper_call(
        &mut self,
        name: &str,
        args: Vec<hir::Expr>,
        ty: TyId,
        span: Span,
    ) -> hir::Expr {
        let Some(d) = self.cx.prelude_fn(name) else {
            self.cx.err(
                "`JSON.stringify` with a replacer or `space` needs the prelude (std/prelude)",
                span,
            );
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

fn is_null(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Null) => true,
        ast::ExprKind::Paren(x) => is_null(x),
        _ => false,
    }
}

/// A replacer function of `JSON.stringify`, checked.
enum Replacer {
    /// A `JsonReplacer`, for the typed walks (`jsonStringifyReplaced`).
    Walk(hir::Expr),
    /// A `Function` (`function (this: any, key, value)`), for the walk over the value as an `any`
    /// that gives it its holder as `this` (`jsonStringifyThis`).
    This(hir::Expr),
}
