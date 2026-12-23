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
use crate::body::{FnCx, LocalKind, Want};
use crate::defs::DefInfo;
use crate::hir::{
    self, AdtKind, DefId, ExprKind as H, Intrinsic, PatKind as P, TyId, TyKind, UseMode,
};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// Deeper than this, a type is not looked into (recursive types).
const MAX_DEPTH: u32 = 16;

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
                None => matches!(self.primitive_way(t), Some(PrimWay::Call(_))),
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
        if !self.writes_dynamic_text() || !self.program_to_primitive() {
            return Err(h);
        }
        let inner = self.without_nothing(h.ty);
        let kind = self.cx.ty.kind(inner).clone();
        if !matches!(kind, TyKind::Array(_) | TyKind::Tuple(_)) || !self.calls_primitive(inner, 0) {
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
        Ok(
            self.with_temp("<list>", h, span, span, |cx, list| match kind {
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
                TyKind::Array(e) => {
                    let nullable = cx.cx.ty.opt_payload(e).is_some();
                    cx.array_text(list, sep, nullable, span)
                }
                _ => cx.error_expr(span),
            }),
        )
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
    /// A loop here and not in std: what a `[Symbol.toPrimitive]` throws, and the `TypeError` of one
    /// that returns an object, reach this function's `catch`.
    fn array_text(
        &mut self,
        list: &ast::Expr,
        sep: Option<&ast::Expr>,
        nullable: bool,
        span: Span,
    ) -> hir::Expr {
        use ast::{BinaryOp as B, ExprKind as E, StmtKind as S, VarKind};
        let syn = Synth::new(span, span.lo as usize);
        let (sep_, n, i, text, x) = ("<sep>", "<n>", "<i>", "<text>", "<element>");
        let string = |s: &str| syn.expr(E::Lit(ast::Lit::Str(s.to_string())));
        let var = |kind, name: &str, init| {
            syn.stmt(S::Var(ast::VarDecl {
                kind,
                pattern: syn.ident_pat(name),
                ty: None,
                init: Some(init),
                span,
                c_const: false,
                c_global: None,
            }))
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
        let stmts = [
            var(
                VarKind::Const,
                sep_,
                sep.cloned().unwrap_or_else(|| string(",")),
            ),
            var(VarKind::Const, n, length()),
            var(VarKind::Let, i, syn.int(0)),
            var(VarKind::Let, text, string("")),
            syn.stmt(S::While {
                cond: syn.binary(B::Lt, syn.name(i), syn.name(n)),
                body: syn.block(body),
            }),
        ];
        self.push_scope();
        let mut out = vec![];
        for s in &stmts {
            self.stmt(s, &mut out);
        }
        let value = self.expr(&syn.name(text), None, Want::Move);
        self.pop_scope();
        let ty = value.ty;
        let block = hir::Block {
            stmts: out,
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// The text of the union `h` with `hint`, whose members of a class with a
    /// `[Symbol.toPrimitive]`, and lists of them, are written by its method and any other as
    /// before. `Err` gives `h` back for other values.
    pub(crate) fn primitive_union_text(
        &mut self,
        h: hir::Expr,
        hint: Hint,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.writes_dynamic_text() || !self.program_to_primitive() {
            return Err(h);
        }
        let inner = self.without_nothing(h.ty);
        let Some((def, _)) = self.cx.union_def(inner) else {
            return Err(h);
        };
        if !self.calls_primitive(inner, 0) {
            return Err(h);
        }
        if let Some(payload) = self.cx.ty.opt_payload(h.ty) {
            return Ok(self.nothing_or_text(h, payload, |s, v| {
                s.primitive_union_text(v, hint)
                    .unwrap_or_else(|v| s.error_expr(v.span))
            }));
        }
        let (span, union, str_) = (h.span, h.ty, self.cx.ty.str_);
        let h = self.share_if_place(h);
        let held = self.new_local("<union>", union, false, span, LocalKind::Temp);
        let mut arms = vec![];
        let members = self.cx.union_members(union).unwrap_or_default();
        for (v, m) in members.into_iter().enumerate() {
            if !self.calls_primitive(m, 0) {
                continue;
            }
            let b = self.new_local("<member>", m, false, span, LocalKind::Bind);
            let pat = self.pat(P::Binding(b, UseMode::Borrow), m, span);
            let (variant, args) = (v as u32, vec![pat]);
            let pat = self.pat(P::Variant { def, variant, args }, union, span);
            let value = self.mk(H::Local(b, UseMode::Borrow), m, span);
            let body = match self.primitive_text(value, hint) {
                Ok(text) => text,
                Err(list) => self.js_text_static(list, "a string conversion"),
            };
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        let pat = self.pat(P::Wildcard, union, span);
        let rest = self.mk(H::Local(held, UseMode::Borrow), union, span);
        let body = self.intrinsic(Intrinsic::ToString, vec![rest], str_, span);
        arms.push(hir::Arm {
            pat,
            guard: None,
            body,
        });
        let scrutinee = Box::new(self.mk(H::Local(held, UseMode::Borrow), union, span));
        let text = self.mk(H::Match { scrutinee, arms }, str_, span);
        let bind = hir::Stmt {
            kind: hir::StmtKind::Let {
                local: held,
                init: Some(h),
            },
            span,
        };
        Ok(self.with_temps_value(vec![bind], text))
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
