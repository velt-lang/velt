//! `[a, b, c].join(sep)` of an array literal written in place, also with `.filter((x) => x)` or
//! `.filter(Boolean)` between: no array is made. The elements are evaluated in order into hidden
//! variables, as the literal's would be, then the separator, and then the text of each element is
//! appended to one string: `null` and `undefined` as empty text, an `any` as `String` writes it.
//! So the elements may have different types, as in JavaScript
//! (`["btn", kind, on && "active"].filter((x) => x).join(" ")`).
//!
//! A literal with a spread, or with an element of another type (an array, an object), is joined
//! as the array it is, and so is a long one: a loop is smaller than the code of each element.
//! One whose elements have different types is an `any[]` then.

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp, Expr, ExprKind as E, StmtKind as S};

use super::consume::Synth;
use super::narrow::nothing_word;
use super::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Nothing, TyId, TyKind, UseMode};

/// A literal of more elements than this is joined as an array.
const MANY: usize = 16;

/// An element: a constant text, or the hidden variable that holds it.
enum Part {
    Text(String),
    Held(String, TyId),
}

/// An array literal, its elements (none: many plain numbers, `ast::NumArray`) and the function its
/// `filter` is given.
type Literal<'e> = (&'e Expr, &'e [Expr], Option<&'e Expr>);

/// The names and nodes of one such join.
struct Joined {
    syn: Synth,
    /// The variable of the text so far.
    out: String,
    /// With a filter: the variable that says whether an element was written.
    some: String,
    sep: Expr,
}

impl Joined {
    fn text(&self, s: &str) -> Expr {
        self.syn.expr(E::Lit(ast::Lit::Str(s.to_string())))
    }

    /// `` `${e}` ``
    fn written(&self, e: Expr) -> Expr {
        self.syn.expr(E::Template {
            quasis: vec![String::new(), String::new()],
            exprs: vec![e],
        })
    }

    /// `out += e;`
    fn add(&self, e: Expr) -> ast::Stmt {
        self.syn.expr_stmt(self.syn.expr(E::Assign {
            op: Some(BinaryOp::Add),
            target: Box::new(self.syn.name(&self.out)),
            value: Box::new(e),
        }))
    }

    /// `some = true;`
    fn note_some(&self) -> ast::Stmt {
        self.syn.expr_stmt(self.syn.expr(E::Assign {
            op: None,
            target: Box::new(self.syn.name(&self.some)),
            value: Box::new(self.syn.expr(E::Lit(ast::Lit::Bool(true)))),
        }))
    }

    fn when(&self, cond: Expr, then: Vec<ast::Stmt>, els: Option<ast::Stmt>) -> ast::Stmt {
        self.syn.stmt(S::If {
            cond: Box::new(cond),
            then: self.syn.block(then),
            els: els.map(Box::new),
        })
    }

    /// `name != null`
    fn present(&self, name: &str) -> Expr {
        let null = self.syn.expr(E::Lit(ast::Lit::Null));
        (self.syn).binary(BinaryOp::NotEq, self.syn.name(name), null)
    }

    /// Appends the text of the `any` in `name`: a string as it is, without a new one.
    fn add_any(&self, name: &str) -> ast::Stmt {
        let syn = &self.syn;
        let kind = syn.expr(E::Unary {
            op: ast::UnaryOp::TypeOf,
            expr: Box::new(syn.name(name)),
        });
        let is_text = syn.binary(BinaryOp::StrictEq, kind, self.text("string"));
        let text = format!("{name}.text");
        let decl = syn.stmt(S::Var(Box::new(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern: syn.ident_pat(&text),
            ty: Some(Box::new(syn.named_type("string"))),
            init: Some(syn.expr(E::Cast {
                expr: Box::new(syn.name(name)),
                ty: Box::new(syn.named_type("string")),
            })),
            span: syn.at,
            c_const: false,
            c_global: None,
        })));
        let other = vec![self.add(self.written(syn.name(name)))];
        let other = self.when(self.present(name), other, None);
        self.when(is_text, vec![decl, self.add(syn.name(&text))], Some(other))
    }
}

impl FnCx<'_, '_> {
    /// The value of `object.join(args)` when `object` is such a literal (see the module docs).
    pub(super) fn joined_literal(
        &mut self,
        object: &Expr,
        prop: &ast::Ident,
        args: &[Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        if prop.name != "join" || args.len() > 1 || self.cx.scopes[self.module].is_std {
            return None;
        }
        let (literal, elems, filter) = self.joined_elems(object)?;
        let filtered = filter.is_some();
        let one_type = self.joinable(elems)?;
        if !args.iter().all(|a| self.separates(a)) {
            return None;
        }
        let n = self.f.locals.len();
        let syn = Synth::new(span, n);
        if elems.is_empty() || elems.len() > MANY {
            let typed = one_type && args.iter().all(|a| self.is_text(a));
            if typed && filter.is_none_or(|f| !matches!(f.kind, E::Ident(_))) {
                return None;
            }
            let literal = match one_type {
                true => literal.clone(),
                false => as_any_array(literal, &syn),
            };
            return Some(self.joined_array(&syn, &literal, (filter, args.first()), prop, span));
        }
        let mut stmts = vec![];
        self.push_scope();
        let mut parts = Vec::with_capacity(elems.len());
        for (i, e) in elems.iter().enumerate() {
            parts.push(match element_text(e) {
                Some(t) => Part::Text(t),
                None => {
                    let h = self.expr(e, None, Want::Move);
                    let (name, ty) = (format!("<part#{n}.{i}>"), h.ty);
                    self.hidden_local(syn.ident(&name), h, false, &mut stmts);
                    Part::Held(name, ty)
                }
            });
        }
        let sep = self.joined_separator(&syn, args.first(), n, &mut stmts);
        let joined = Joined {
            syn,
            out: format!("<joined#{n}>"),
            some: format!("<some#{n}>"),
            sep,
        };
        let str_ = self.cx.ty.str_;
        let empty = self.expr_coerce(&joined.text(""), str_, Want::Move);
        let out = self.hidden_local(joined.syn.ident(&joined.out), empty, true, &mut stmts);
        let body = match filtered {
            true => {
                let no = joined.syn.expr(E::Lit(ast::Lit::Bool(false)));
                let no = self.expr_coerce(&no, self.cx.ty.bool_, Want::Move);
                self.hidden_local(joined.syn.ident(&joined.some), no, true, &mut stmts);
                self.filtered_parts(&joined, &parts)
            }
            false => self.all_parts(&joined, &parts),
        };
        for s in &body {
            self.stmt(s, &mut stmts);
        }
        self.pop_scope();
        let value = self.mk(H::Local(out, UseMode::Move), str_, span);
        Some(self.with_lets(stmts, value))
    }

    /// The long `literal` joined as an array, held in a hidden variable, as the separator is: so
    /// both may be what they may be for a short one. `Boolean` is written as `(x) => x`.
    fn joined_array(
        &mut self,
        syn: &Synth,
        literal: &Expr,
        (filter, sep): (Option<&Expr>, Option<&Expr>),
        prop: &ast::Ident,
        span: Span,
    ) -> hir::Expr {
        let n = self.f.locals.len();
        let mut stmts = vec![];
        self.push_scope();
        let array = format!("<parts#{n}>");
        let h = self.expr(literal, None, Want::Move);
        self.hidden_local(syn.ident(&array), h, false, &mut stmts);
        let sep = self.joined_separator(syn, sep, n, &mut stmts);
        let mut object = syn.name(&array);
        if let Some(f) = filter {
            let f = match f.kind {
                E::Arrow { .. } => f.clone(),
                _ => itself(syn),
            };
            object = syn.method(object, "filter", vec![f]);
        }
        let value = self.member_call(&object, prop, false, &[], &[sep], None, span);
        self.pop_scope();
        self.with_lets(stmts, value)
    }

    /// The statements that append each of `parts`, the separator before all but the first.
    fn all_parts(&mut self, j: &Joined, parts: &[Part]) -> Vec<ast::Stmt> {
        let mut body = vec![];
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                body.push(j.add(j.sep.clone()));
            }
            body.push(self.add_element(j, p));
        }
        body
    }

    /// The statements that append each truthy one of `parts`, the separator before all but the
    /// first of them.
    fn filtered_parts(&mut self, j: &Joined, parts: &[Part]) -> Vec<ast::Stmt> {
        let mut body = vec![];
        // Is an element written before this one? `None`: only the program knows (`Joined::some`).
        let mut written = Some(false);
        for p in parts {
            let mut one = match written {
                Some(true) => vec![j.add(j.sep.clone())],
                Some(false) => vec![],
                None => {
                    let sep = vec![j.add(j.sep.clone())];
                    vec![j.when(j.syn.name(&j.some), sep, None)]
                }
            };
            one.push(self.add_element(j, p));
            match p {
                Part::Text(t) if t.is_empty() => continue,
                Part::Text(_) => {
                    written = Some(true);
                    body.append(&mut one);
                }
                Part::Held(name, _) => {
                    if written != Some(true) {
                        one.push(j.note_some());
                        written = None;
                    }
                    body.push(j.when(j.syn.name(name), one, None));
                }
            }
        }
        body
    }

    /// The statement that appends the text of `p`.
    fn add_element(&mut self, j: &Joined, p: &Part) -> ast::Stmt {
        let (name, ty) = match p {
            Part::Text(t) => return j.add(j.text(t)),
            Part::Held(name, ty) => (name, *ty),
        };
        if self.is_any(ty) {
            return j.add_any(name);
        }
        let v = j.syn.name(name);
        if self.cx.widened(ty) == self.cx.ty.str_ {
            return j.add(v);
        }
        let add = j.add(j.written(v));
        match self.cx.ty.kind(ty) {
            TyKind::Option(..) => j.when(j.present(name), vec![add], None),
            _ => add,
        }
    }

    /// The separator `arg` as a text to append again: a constant, or a hidden variable holding
    /// it. `undefined` is `","`, as no argument is, and an `any` is written as `String` writes it,
    /// before any element is.
    fn joined_separator(
        &mut self,
        syn: &Synth,
        arg: Option<&Expr>,
        n: usize,
        stmts: &mut Vec<hir::Stmt>,
    ) -> Expr {
        let text = |s: String| syn.expr(E::Lit(ast::Lit::Str(s)));
        let arg = match arg {
            Some(a) if !matches!(a.kind, E::Lit(ast::Lit::Undefined)) => a,
            _ => return text(",".into()),
        };
        if let Some(t) = constant(arg) {
            return text(t);
        }
        let h = self.expr(arg, None, Want::Move);
        let (name, ty) = (format!("<sep#{n}>"), h.ty);
        self.hidden_local(syn.ident(&name), h, false, stmts);
        if !self.is_any(ty) && self.cx.ty.nothing_of(ty).is_none() {
            return syn.name(&name);
        }
        let undefined = syn.expr(E::Lit(ast::Lit::Undefined));
        let written = syn.expr(E::Cond {
            cond: Box::new(syn.binary(BinaryOp::StrictEq, syn.name(&name), undefined)),
            then: Box::new(text(",".into())),
            els: Box::new(syn.expr(E::Template {
                quasis: vec![String::new(), String::new()],
                exprs: vec![syn.name(&name)],
            })),
        });
        let h = self.expr_coerce(&written, self.cx.ty.str_, Want::Move);
        let name = format!("<sep#{n}.text>");
        self.hidden_local(syn.ident(&name), h, false, stmts);
        syn.name(&name)
    }

    /// Can `a` separate the elements here: a `string`, one that may be `undefined`, or an `any`?
    fn separates(&mut self, a: &Expr) -> bool {
        if constant(a).is_some() || matches!(a.kind, E::Lit(ast::Lit::Undefined)) {
            return true;
        }
        let Some(t) = self.remembered_type(a) else {
            return false;
        };
        let undefined = !matches!(self.cx.ty.nothing_of(t), Some(n) if n != Nothing::Undefined);
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.is_any(t) || undefined && self.cx.widened(core) == self.cx.ty.str_
    }

    /// Is `e` a `string`?
    fn is_text(&mut self, e: &Expr) -> bool {
        constant(e).is_some() || self.remembered_type(e) == Some(self.cx.ty.str_)
    }

    /// Whether `elems`, each with a text of its own (`has_text`), all have one type; `None`: some
    /// element has another type.
    fn joinable(&mut self, elems: &[Expr]) -> Option<bool> {
        let str_ = self.cx.ty.str_;
        let mut first = None;
        let mut one_type = true;
        for e in elems {
            if nothing_word(e).is_some() {
                continue;
            }
            let t = match constant(e) {
                Some(_) => str_,
                None => {
                    let t = self.remembered_type(e)?;
                    if !self.has_text(t) {
                        return None;
                    }
                    self.cx.widened(t)
                }
            };
            one_type &= *first.get_or_insert(t) == t;
        }
        Some(one_type)
    }

    /// Is `t` the type of a text, a number, a boolean or an `any`, or of one of the first three
    /// that may be `null` or `undefined`, or a union of these (`on && "y"`: `false | "y"`)?
    fn has_text(&mut self, t: TyId) -> bool {
        if self.is_any(t) {
            return true;
        }
        let t = self.cx.ty.core(t).unwrap_or(t);
        let t = self.cx.widened(t);
        if let Some(members) = self.cx.union_members(t) {
            return members.into_iter().all(|m| self.has_text(m));
        }
        let kind = self.cx.ty.kind(t);
        matches!(
            kind,
            TyKind::Str | TyKind::Float(_) | TyKind::Int(_) | TyKind::Bool
        )
    }

    /// The literal `[…]` that `e` is, or that `[…].filter((x) => x)` or `[…].filter(Boolean)`
    /// filters: it, its elements and the function given to `filter`.
    fn joined_elems<'e>(&self, e: &'e Expr) -> Option<Literal<'e>> {
        match &e.kind {
            E::Paren(x) => self.joined_elems(x),
            E::Array(xs) => {
                let plain = !xs.is_empty() && !xs.iter().any(|x| matches!(x.kind, E::Spread(_)));
                plain.then_some((e, xs.as_slice(), None))
            }
            E::NumArray(_) => Some((e, &[], None)),
            E::Call {
                callee,
                args,
                optional: false,
                ..
            } => {
                let E::Member {
                    object,
                    prop,
                    optional: false,
                } = &callee.kind
                else {
                    return None;
                };
                let [f] = args.as_slice() else {
                    return None;
                };
                if prop.name != "filter" || !self.keeps_truthy(f) {
                    return None;
                }
                match self.joined_elems(object)? {
                    (literal, xs, None) => Some((literal, xs, Some(f))),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Is `f` `(x) => x`, or JavaScript's `Boolean`?
    fn keeps_truthy(&self, f: &Expr) -> bool {
        match &f.kind {
            E::Ident(id) => {
                id.name == "Boolean"
                    && self.peek_local(&id.name).is_none()
                    && self.cx.lookup_item(self.module, &id.name).is_none()
            }
            E::Arrow {
                params,
                body: ast::ArrowBody::Expr(b),
                ret: None,
                is_async: false,
                ..
            } => match params.as_slice() {
                [p] => {
                    let plain = p.pattern.is_none() && p.ty.is_none();
                    plain && matches!(&b.kind, E::Ident(b) if p.name.name == b.name)
                }
                _ => false,
            },
            _ => false,
        }
    }
}

/// `literal as any[]`
fn as_any_array(literal: &Expr, syn: &Synth) -> Expr {
    syn.expr(E::Cast {
        expr: Box::new(literal.clone()),
        ty: Box::new(ast::TypeExpr {
            kind: ast::TypeExprKind::Array(Box::new(syn.named_type("any"))),
            span: syn.at,
        }),
    })
}

/// `(x) => x`
fn itself(syn: &Synth) -> Expr {
    syn.expr(E::Arrow {
        type_params: vec![].into(),
        params: vec![ast::ArrowParam {
            name: syn.ident("x"),
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        }]
        .into(),
        ret: None,
        throws: None,
        body: ast::ArrowBody::Expr(Box::new(syn.name("x"))),
        is_async: false,
    })
}

/// The text an element has as it is written: that of a string literal, none for `null` and
/// `undefined`.
fn element_text(e: &Expr) -> Option<String> {
    match nothing_word(e) {
        Some(_) => Some(String::new()),
        None => constant(e),
    }
}

/// The text of a string literal.
fn constant(e: &Expr) -> Option<String> {
    match &e.kind {
        E::Lit(ast::Lit::Str(s)) => Some(s.clone()),
        _ => None,
    }
}
