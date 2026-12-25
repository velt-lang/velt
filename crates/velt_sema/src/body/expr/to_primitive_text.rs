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
use velt_common::Span;
use velt_syntax::ast;

use super::any_text::{method_call, text_site_arg, Hint};
use super::setters::synth;
use crate::body::consume::Synth;
use crate::body::places::{is_place, set_place_mode};
use crate::body::{FnCx, LocalKind, Want};
use crate::defs::DefInfo;
use crate::hir::{
    self, AdtKind, DefId, ExprKind as H, Intrinsic, PatKind as P, TyId, TyKind, UseMode,
};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// Deeper than this, a type is not looked into (recursive types).
const MAX_DEPTH: u32 = 16;

/// Lists and unions inside each other whose text is written in place. Deeper ones, and a type that
/// holds itself (`type Child = string | P | Child[]`), are written by the text hooks.
const MAX_WRITTEN: usize = 3;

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

    /// How many arguments the `[Symbol.toPrimitive]` of class type `t` (no `Date`), its own or an
    /// inherited one, takes; `None`: it has none that can be called.
    fn own_primitive(&mut self, t: TyId) -> Option<usize> {
        let (c, _) = self.adt_of(t)?;
        self.cx.class_of(t)?;
        let date = self.cx.prelude_adt("Date");
        if date.is_some_and(|d| self.cx.class_extends(c, d)) {
            return None;
        }
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let params: Vec<_> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let method = self.callable_method(c, &params, "[Symbol.toPrimitive]");
        method.map(|(_, arity)| arity)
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
        if let Some(arity) = self.own_primitive(t) {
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

    /// May writing a value of type `t` call the `[Symbol.toPrimitive]` of a class named in the
    /// type (its own or an inherited one): an instance, a list's element, a union's member? What
    /// it throws leaves as from any call. (One a subclass declares, or a type parameter's, is
    /// called by velt_vir through `any`, `note_primitive_elements`.)
    fn calls_primitive(&mut self, t: TyId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let t = self.without_nothing(t);
        match self.cx.ty.kind(t).clone() {
            TyKind::Array(e) => self.calls_primitive(e, depth + 1),
            TyKind::Tuple(es) => es.into_iter().any(|e| self.calls_primitive(e, depth + 1)),
            _ => match self.cx.union_members(t) {
                Some(ms) => ms.into_iter().any(|m| self.calls_primitive(m, depth + 1)),
                None => self.own_primitive(t).is_some_and(|arity| arity <= 1),
            },
        }
    }

    /// The text of the list `h` ([`Self::calls_primitive`]) with `sep` (`None`: ",") between its
    /// elements, each written as `String(x)`, `null` and `undefined` as nothing. `Err` gives `h` back for other values.
    pub(crate) fn primitive_list_text(
        &mut self,
        h: hir::Expr,
        sep: Option<&ast::Expr>,
    ) -> Result<hir::Expr, hir::Expr> {
        let inner = self.without_nothing(h.ty);
        let kind = self.cx.ty.kind(inner).clone();
        if !matches!(kind, TyKind::Array(_) | TyKind::Tuple(_))
            || !self.writes_dynamic_text()
            || !self.written_in_place(inner)
        {
            return Err(h);
        }
        if let Some(payload) = self.cx.ty.opt_payload(h.ty) {
            return Ok(self.nothing_or_text(h, payload, |s, v| {
                s.primitive_list_text(v, None)
                    .unwrap_or_else(|v| s.error_expr(v.span))
            }));
        }
        let span = h.span;
        let h = self.share_if_place(h);
        self.cx.texts_written.push(inner);
        let text = self.with_temp("<list>", h, span, span, |cx, list| match kind {
            TyKind::Tuple(es) => {
                let mut exprs = vec![];
                for (i, e) in es.iter().enumerate() {
                    let index = ast::Lit::Int {
                        value: i as u128,
                        suffix: None,
                    };
                    let index = ast::ExprKind::Index {
                        object: Box::new(list.clone()),
                        index: Box::new(synth(ast::ExprKind::Lit(index), span)),
                        more: vec![],
                        optional: false,
                    };
                    let nullable = cx.cx.ty.opt_payload(*e).is_some();
                    exprs.push(element_text(synth(index, span), nullable));
                }
                let mut quasis = vec![",".to_string(); exprs.len().saturating_sub(1)];
                quasis.insert(0, String::new());
                quasis.push(String::new());
                let text = ast::ExprKind::Template { quasis, exprs };
                cx.expr(&synth(text, span), None, Want::Move)
            }
            TyKind::Array(e) => cx.array_text(list, sep, e, span),
            _ => cx.error_expr(span),
        });
        self.cx.texts_written.pop();
        Ok(text)
    }

    /// Is the text of the list or union `t` written in place, for what a `[Symbol.toPrimitive]`
    /// called for it throws ([`Self::calls_primitive`], [`MAX_WRITTEN`])?
    fn written_in_place(&mut self, t: TyId) -> bool {
        let open = &self.cx.texts_written;
        open.len() < MAX_WRITTEN && !open.contains(&t) && self.calls_primitive(t, 0)
    }

    /// The text of the array in the variable `list`, as JavaScript's `join` writes it: as many
    /// elements as there are at the start, one that is gone when its turn comes as nothing.
    ///
    /// ```text
    /// { const <sep> = sep; const <n> = list.length; let <i> = 0; let <text> = "";
    ///   while (<i> < <n>) {
    ///     if (<i> > 0) <text> += <sep>;
    ///     if (<i> < list.length) { const <element> = list[<i>]; <text> += `${<element>}`; }
    ///     <i> = <i> + 1; }
    ///   <text> }
    /// ```
    ///
    /// A list of a union whose other members are written without such a call (`(P | string)[]`) is
    /// looked through first: one that holds none of them now is written by `join` itself.
    ///
    /// A loop here and not in std: what a `[Symbol.toPrimitive]` throws, and the `TypeError` of one
    /// that returns an object, reach this function's `catch`.
    fn array_text(
        &mut self,
        list: &ast::Expr,
        sep: Option<&ast::Expr>,
        elem: TyId,
        span: Span,
    ) -> hir::Expr {
        let nullable = self.cx.ty.opt_payload(elem).is_some();
        use ast::{BinaryOp as B, ExprKind as E, StmtKind as S, VarKind};
        let syn = Synth::new(span, span.lo as usize);
        let (sep_, n, i, text, x) = ("<sep>", "<n>", "<i>", "<text>", "<element>");
        let string = |s: &str| syn.expr(E::Lit(ast::Lit::Str(s.to_string())));
        let var = |kind, name: &str, init| {
            syn.stmt(S::Var(Box::new(ast::VarDecl {
                kind,
                pattern: syn.ident_pat(name),
                ty: None,
                init: Some(init),
                span,
                c_const: false,
                c_global: None,
            })))
        };
        let assign = |op, name: &str, value| {
            syn.expr_stmt(syn.expr(E::Assign {
                op,
                target: Box::new(syn.name(name)),
                value: Box::new(value),
            }))
        };
        let when = |cond, body| {
            syn.stmt(S::If {
                cond,
                then: syn.block(body),
                els: None,
            })
        };
        let length = || syn.member(list.clone(), "length");
        let element = syn.expr(E::Index {
            object: Box::new(list.clone()),
            index: Box::new(syn.name(i)),
            more: vec![],
            optional: false,
        });
        let written = vec![
            var(VarKind::Const, x, element),
            assign(Some(B::Add), text, element_text(syn.name(x), nullable)),
        ];
        let body = vec![
            when(
                syn.binary(B::Gt, syn.name(i), syn.int(0)),
                vec![assign(Some(B::Add), text, syn.name(sep_))],
            ),
            when(syn.binary(B::Lt, syn.name(i), length()), written),
            assign(None, i, syn.binary(B::Add, syn.name(i), syn.int(1))),
        ];
        let first = [
            var(
                VarKind::Const,
                sep_,
                sep.cloned().unwrap_or_else(|| string(",")),
            ),
            var(VarKind::Const, n, length()),
        ];
        let stmts = [
            var(VarKind::Let, i, syn.int(0)),
            var(VarKind::Let, text, string("")),
            syn.stmt(S::While {
                cond: syn.binary(B::Lt, syn.name(i), syn.name(n)),
                body: syn.block(body),
            }),
        ];
        self.push_scope();
        let mut out = vec![];
        for s in &first {
            self.stmt(s, &mut out);
        }
        let none = self.no_primitive_member(list, n, elem, &mut out, span);
        self.push_scope();
        let mut written = vec![];
        for s in &stmts {
            self.stmt(s, &mut written);
        }
        let value = self.expr(&syn.name(text), None, Want::Move);
        self.pop_scope();
        let mut value = self.text_block(written, value);
        if let Some(none) = none {
            // Its type is being written: `join` is the array's own here.
            let join = method_call(list.clone(), "join", vec![syn.name(sep_)], span);
            let join = self.expr(&join, None, Want::Move);
            let kind = H::If {
                cond: Box::new(none),
                then: Box::new(join),
                els: Box::new(value),
            };
            value = self.mk(kind, self.cx.ty.str_, span);
        }
        self.pop_scope();
        self.text_block(out, value)
    }

    /// `{ stmts; value }`.
    fn text_block(&mut self, stmts: Vec<hir::Stmt>, value: hir::Expr) -> hir::Expr {
        let (ty, span) = (value.ty, value.span);
        let value = Some(Box::new(value));
        let block = hir::Block { stmts, value, span };
        self.mk(H::Block(block), ty, span)
    }

    /// For a list of a union with members that call no `[Symbol.toPrimitive]`: whether each of its
    /// `n` elements is one, found by a loop added to `out` ([`Self::array_text`]).
    ///
    /// ```text
    /// let <at> = 0;
    /// while (<at> < <n>) { const <calls> = list[<at>] is P; <at> = <calls> ? <n> + 1 : <at> + 1; }
    /// <at> === <n>
    /// ```
    fn no_primitive_member(
        &mut self,
        list: &ast::Expr,
        n: &str,
        elem: TyId,
        out: &mut Vec<hir::Stmt>,
        span: Span,
    ) -> Option<hir::Expr> {
        use ast::{BinaryOp as B, ExprKind as E};
        let union = self.without_nothing(elem);
        let members = self.cx.union_members(union)?;
        let calls: Vec<_> = (members.iter())
            .map(|&m| self.calls_primitive(m, 0))
            .collect();
        if calls.iter().all(|&c| c) {
            return None;
        }
        let syn = Synth::new(span, span.lo as usize);
        let (at, calls_one) = ("<at>", "<calls>");
        let start = syn.stmt(ast::StmtKind::Var(Box::new(ast::VarDecl {
            kind: ast::VarKind::Let,
            pattern: syn.ident_pat(at),
            ty: None,
            init: Some(syn.int(0)),
            span,
            c_const: false,
            c_global: None,
        })));
        self.stmt(&start, out);
        let cond = syn.binary(B::Lt, syn.name(at), syn.name(n));
        let cond = self.expr(&cond, None, Want::Borrow);
        self.push_scope();
        let mut body = vec![];
        let element = syn.expr(E::Index {
            object: Box::new(list.clone()),
            index: Box::new(syn.name(at)),
            more: vec![],
            optional: false,
        });
        let element = self.expr(&element, None, Want::Borrow);
        let test = self.holds_calling_member(element, &calls, span);
        self.bind_temp(calls_one, test, &mut body);
        let after = |name| syn.binary(B::Add, syn.name(name), syn.int(1));
        let next = syn.expr(E::Cond {
            cond: Box::new(syn.name(calls_one)),
            then: Box::new(after(n)),
            els: Box::new(after(at)),
        });
        let next = syn.expr_stmt(syn.expr(E::Assign {
            op: None,
            target: Box::new(syn.name(at)),
            value: Box::new(next),
        }));
        self.stmt(&next, &mut body);
        self.pop_scope();
        let body = hir::Block {
            stmts: body,
            value: None,
            span,
        };
        let kind = hir::StmtKind::While {
            label: None,
            cond,
            body,
            step: None,
        };
        out.push(hir::Stmt { kind, span });
        let none = syn.binary(B::StrictEq, syn.name(at), syn.name(n));
        Some(self.expr(&none, None, Want::Borrow))
    }

    /// Whether the union `h` (also inside `null` / `undefined`) holds a member `calls` says yes to.
    fn holds_calling_member(&mut self, h: hir::Expr, calls: &[bool], span: Span) -> hir::Expr {
        let bool_ = self.cx.ty.bool_;
        let mut levels = vec![];
        let mut union = h.ty;
        while let Some(p) = self.cx.ty.opt_payload(union) {
            levels.push(union);
            union = p;
        }
        let def = (self.cx.union_def(union).expect("ICE: a union's members")).0;
        let mut arms = vec![];
        for variant in (0..calls.len()).filter(|&v| calls[v]) {
            let member = self.cx.union_members(union).unwrap_or_default()[variant];
            let args = vec![self.pat(P::Wildcard, member, span)];
            let variant = variant as u32;
            let mut pat = self.pat(P::Variant { def, variant, args }, union, span);
            for &t in levels.iter().rev() {
                pat = self.pat(P::Some(Box::new(pat)), t, span);
            }
            let body = self.mk(H::Lit(hir::Lit::Bool(true)), bool_, span);
            let guard = None;
            arms.push(hir::Arm { pat, guard, body });
        }
        let pat = self.pat(P::Wildcard, h.ty, span);
        let body = self.mk(H::Lit(hir::Lit::Bool(false)), bool_, span);
        let guard = None;
        arms.push(hir::Arm { pat, guard, body });
        let scrutinee = Box::new(h);
        self.mk(H::Match { scrutinee, arms }, bool_, span)
    }

    /// The text of the union `h` with `hint`, whose members of a class with a
    /// `[Symbol.toPrimitive]`, and lists of them, are written by its method and any other as
    /// before. `Err` gives `h` back for other values.
    pub(crate) fn primitive_union_text(
        &mut self,
        h: hir::Expr,
        hint: Hint,
    ) -> Result<hir::Expr, hir::Expr> {
        let inner = self.without_nothing(h.ty);
        let Some((def, _)) = self.cx.union_def(inner) else {
            return Err(h);
        };
        if !self.writes_dynamic_text() || !self.written_in_place(inner) {
            return Err(h);
        }
        if let Some(payload) = self.cx.ty.opt_payload(h.ty) {
            return Ok(self.nothing_or_text(h, payload, |s, v| {
                s.primitive_union_text(v, hint)
                    .unwrap_or_else(|v| s.error_expr(v.span))
            }));
        }
        // Read where it is: what an arm that calls something writes is shared first. A string or a
        // number has an arm of its own, which builds nothing but its text.
        let (span, union, str_) = (h.span, h.ty, self.cx.ty.str_);
        self.cx.texts_written.push(inner);
        let (mut arms, mut others) = (vec![], false);
        let members = self.cx.union_members(union).unwrap_or_default();
        for (v, m) in members.into_iter().enumerate() {
            let plain = m == str_ || matches!(self.cx.ty.kind(m), TyKind::Float(_) | TyKind::Bool);
            if !plain && !self.calls_primitive(m, 0) {
                others = true;
                continue;
            }
            let b = self.new_local("<member>", m, false, span, LocalKind::Bind);
            let pat = self.pat(P::Binding(b, UseMode::Borrow), m, span);
            let (variant, args) = (v as u32, vec![pat]);
            let pat = self.pat(P::Variant { def, variant, args }, union, span);
            let value = self.mk(H::Local(b, UseMode::Borrow), m, span);
            let body = match self.primitive_text(value, hint) {
                Ok(text) => text,
                Err(text) if m == str_ => self.share_if_place(text),
                Err(value) => self.js_text_static(value, "a string conversion"),
            };
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        self.cx.texts_written.pop();
        if others {
            let other = self.new_local("<union>", union, false, span, LocalKind::Bind);
            let pat = self.pat(P::Binding(other, UseMode::Borrow), union, span);
            let rest = self.mk(H::Local(other, UseMode::Borrow), union, span);
            let body = self.intrinsic(Intrinsic::ToString, vec![rest], str_, span);
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        let mut h = h;
        if is_place(&h) {
            set_place_mode(&mut h, UseMode::Borrow);
        }
        let scrutinee = Box::new(h);
        Ok(self.mk(H::Match { scrutinee, arms }, str_, span))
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
        // Most hold no object: asked before the program's classes are looked through.
        if !held || !self.writes_dynamic_text() || !self.holds_instance(t, 0) {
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
                crate::body::lazy_std::ask_hook(self.cx, hook);
            }
        }
        own
    }

    /// May `t` be, or hold in a list or a union, a class instance: a class, an interface or a type
    /// parameter?
    fn holds_instance(&mut self, t: TyId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return true;
        }
        let t = self.without_nothing(t);
        let parts = match self.cx.ty.kind(t).clone() {
            TyKind::Array(e) => vec![e],
            TyKind::Tuple(es) => es,
            _ => match self.cx.union_members(t) {
                Some(members) => members,
                None => {
                    let iface = matches!(self.cx.ty.kind(t), TyKind::Dyn(..))
                        && self.cx.dynamic(t).is_none();
                    return iface || self.cx.class_of(t).is_some() || self.cx.mentions_params(t);
                }
            },
        };
        parts.into_iter().any(|p| self.holds_instance(p, depth + 1))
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
        let loose = self.writes_dynamic_text() && self.loose_value_of(inner).is_some();
        if !loose && !self.concat_value_of_class(inner) {
            return Err(h);
        }
        Ok(self.nothing_or_text(h, payload, |s, v| s.concat_operand(v)))
    }
}

/// `String(x)` of the list element `x`; where it may be `null` or `undefined`, those as nothing.
fn element_text(x: ast::Expr, nullable: bool) -> ast::Expr {
    let span = x.span;
    let syn = |kind| synth(kind, span);
    let text = syn(ast::ExprKind::Template {
        quasis: vec![String::new(), String::new()],
        exprs: vec![x.clone()],
    });
    if !nullable {
        return text;
    }
    let test = syn(ast::ExprKind::Binary {
        op: ast::BinaryOp::Eq,
        lhs: Box::new(x),
        rhs: Box::new(syn(ast::ExprKind::Lit(ast::Lit::Null))),
    });
    syn(ast::ExprKind::Cond {
        cond: Box::new(test),
        then: Box::new(syn(ast::ExprKind::Lit(ast::Lit::Str(String::new())))),
        els: Box::new(text),
    })
}
