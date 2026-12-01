//! Functions joined with one that gives nothing: `c ? (s) => xs.push(s) : (s) => {}`, an array of
//! both, or two `return`s. The first one's type is the context the next is checked in, which must
//! not make an arrow without a result return a `number`. Their common type is the function type
//! giving `void`, which the others convert to (TypeScript's union of the two is called as that).

use std::borrow::Cow;

use velt_syntax::ast;

use super::args::Callable;
use super::callback::{synth, Callee, Wrap};
use super::callback_wrap::Shape;
use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The context of the function `e` beside one of type `hint`: `hint` giving `void` when `e`
    /// gives nothing, else `hint`.
    pub(crate) fn sibling_hint(&mut self, hint: TyId, e: &ast::Expr) -> TyId {
        match self.void_fn(hint) {
            Some(void) if self.gives_nothing(e, hint) => void,
            _ => hint,
        }
    }

    /// The element type of the array literal `elems` that its element `first`, of type `t`, gives:
    /// `t` widened, or the function type giving `void` when another element gives nothing.
    pub(super) fn first_elem_ty(&mut self, elems: &[ast::Expr], first: usize, t: TyId) -> TyId {
        let t = self.cx.widened(t);
        if !self.is_fn_elem(t) {
            return t;
        }
        (elems.iter().enumerate())
            .filter(|(i, _)| *i != first)
            .fold(t, |t, (_, e)| self.sibling_hint(t, e))
    }

    /// The function type `t` giving `void` (`Promise<void>` for a promise of a value). `None`
    /// when `t` is no function type, or gives what takes `undefined` as it is.
    pub(crate) fn void_fn(&mut self, t: TyId) -> Option<TyId> {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(t).clone()
        else {
            return None;
        };
        let unit = self.cx.ty.unit;
        let takes_undefined = |s: &Self, t: TyId| {
            t == unit
                || t == s.cx.ty.never
                || s.cx.ty.has_error(t)
                || s.cx.ty.core(t).is_some()
                || s.cx.dynamic(t).is_some()
                || matches!(s.cx.ty.kind(t), TyKind::Param(_) | TyKind::Op(..))
        };
        let ret = match self.cx.ty.kind(ret).clone() {
            TyKind::Promise(v, _) if takes_undefined(self, v) => return None,
            TyKind::Promise(_, err) => self.cx.ty.promise_rejecting(unit, err),
            _ if takes_undefined(self, ret) => return None,
            _ => unit,
        };
        let void = TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        };
        Some(self.cx.ty.intern(void))
    }

    /// Marks the arrows of `es`, values joined with no type from context, that give a value and
    /// stand beside one that gives nothing: they drop it (`closure.rs`). Arrows stand beside each
    /// other as the values themselves, at one position of array literals (`[["a", f], ["b", g]]`)
    /// and under one name of object literals.
    pub(super) fn mark_void_siblings(&mut self, es: &[&ast::Expr]) {
        let mut vs = vec![];
        es.iter().for_each(|e| arms(e, &mut vs));
        if vs.len() < 2 {
            return;
        }
        let arrays: Vec<&[ast::Expr]> = (vs.iter())
            .filter_map(|e| match &e.kind {
                ast::ExprKind::Array(xs) => Some(xs.as_slice()),
                _ => None,
            })
            .collect();
        for j in 0..arrays.iter().map(|xs| xs.len()).max().unwrap_or(0) {
            let column: Vec<&ast::Expr> = arrays.iter().filter_map(|xs| xs.get(j)).collect();
            self.mark_void_siblings(&column);
        }
        let objects: Vec<&[ast::ObjectProp]> = (vs.iter())
            .filter_map(|e| match &e.kind {
                ast::ExprKind::Object(ps) => Some(ps.as_slice()),
                _ => None,
            })
            .collect();
        if let [first, _, ..] = objects.as_slice() {
            for name in first.iter().filter_map(|p| Some(prop(p)?.0)) {
                let values: Vec<Cow<ast::Expr>> = (objects.iter().copied().flatten())
                    .filter_map(prop)
                    .filter_map(|(n, v)| (n.name == name.name).then_some(v))
                    .collect();
                let values: Vec<&ast::Expr> = values.iter().map(AsRef::as_ref).collect();
                self.mark_void_siblings(&values);
            }
        }
        let (mut void, mut values) = (false, vec![]);
        // Named functions, and arrows with a written result, are told by their types.
        let (arrows, mut named): (Vec<&ast::Expr>, Vec<&ast::Expr>) = (vs.iter().copied())
            .filter(|e| may_be_fn(e))
            .partition(|e| matches!(e.kind, ast::ExprKind::Arrow { .. }));
        if arrows.is_empty() && named.len() < 2 {
            return;
        }
        for e in arrows {
            match &e.kind {
                ast::ExprKind::Arrow {
                    ret: None, body, ..
                } => match self.arrow_gives_nothing(e, body) {
                    true => void = true,
                    false => values.push(e.span),
                },
                _ => named.push(e),
            }
        }
        for e in named {
            match self.trial_type(e) {
                Some(t) if !self.is_fn_elem(t) => return,
                Some(t) if self.fn_gives_nothing(t) => void = true,
                Some(t) if self.void_fn(t).is_some() => values.push(e.span),
                _ => {}
            }
        }
        if void {
            self.dropped_results.extend(values);
        }
    }

    /// `h`, the value of `e`: converted to a function giving `void` when `e` is a function marked
    /// as such ([`Self::mark_void_siblings`]). A marked arrow gives `void` already.
    pub(super) fn dropped_result(&mut self, e: &ast::Expr, h: hir::Expr) -> hir::Expr {
        if self.dropped_results.is_empty() || !self.dropped_results.contains(&e.span) {
            return h;
        }
        let Some(void) = self.void_fn(h.ty) else {
            return h;
        };
        // The conversion checks a call of the function, at the same place.
        self.dropped_results.remove(&e.span);
        let outer = std::mem::replace(&mut self.dropping_result, true);
        let h = match &e.kind {
            // No frame holds a hidden local: a function or a constant is called by its name.
            ast::ExprKind::Ident(id)
                if self.frameless()
                    && !self.is_local_name(&id.name)
                    && (self.named_fn_sig(e, false).is_some() || self.names_module_constant(e)) =>
            {
                let shape = self.fn_shape(void);
                let callee = Callee::Named(e.clone());
                self.wrap(callee, shape, &shape.same(), Wrap::Call, Some(void))
            }
            _ => self.coerce(h, void),
        };
        self.dropping_result = outer;
        self.dropped_results.insert(e.span);
        h
    }

    /// The shape of the parameters of the function type `t`.
    fn fn_shape(&self, t: TyId) -> Shape {
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { params, rest, .. } => Shape::of(params.len(), *rest),
            _ => unreachable!("ICE: a function type"),
        }
    }

    /// The element type `elem` an array literal's context gives, when it is known; else its
    /// elements are joined ([`Self::mark_void_siblings`]).
    pub(super) fn known_elem(&mut self, elem: Option<TyId>, es: &[ast::Expr]) -> Option<TyId> {
        let elem = elem.filter(|t| !self.cx.ty.has_error(*t));
        if elem.is_none() && es.len() > 1 {
            let es: Vec<&ast::Expr> = es.iter().collect();
            self.mark_void_siblings(&es);
        }
        elem
    }

    fn arrow_gives_nothing(&mut self, e: &ast::Expr, body: &ast::ArrowBody) -> bool {
        if !may_give_nothing(body) {
            return false;
        }
        match body {
            // `never`, not `void`.
            ast::ArrowBody::Block(b) => !matches!(
                b.stmts.last().map(|s| &s.kind),
                Some(ast::StmtKind::Throw(_))
            ),
            ast::ArrowBody::Expr(_) => {
                let t = self.trial_type(e);
                t.is_some_and(|t| self.fn_gives_nothing(t))
            }
        }
    }

    /// The statements of the function body `b`, the values it returns joined where its result is
    /// inferred ([`Self::mark_void_siblings`]).
    pub(crate) fn fn_body_stmts(&mut self, b: &ast::Block, out: &mut Vec<hir::Stmt>) {
        if self.f.ret.is_none() {
            let mut values = vec![];
            returned_values(b, &mut values);
            self.mark_void_siblings(&values);
        }
        self.stmts_into(&b.stmts, out);
    }

    /// [`Self::mark_void_siblings`] of the arguments passed for one type parameter.
    pub(super) fn mark_void_args(&mut self, c: &Callable, args: &[ast::Expr]) {
        if args.len() < 2 {
            return;
        }
        let params: Vec<TyId> = c.params.iter().map(|p| p.ty).collect();
        for (i, p) in params.iter().enumerate() {
            if !matches!(self.cx.ty.kind(*p), TyKind::Param(_)) || params[..i].contains(p) {
                continue;
            }
            let same: Vec<&ast::Expr> = (params.iter().zip(args))
                .filter_map(|(q, a)| (q == p).then_some(a))
                .collect();
            self.mark_void_siblings(&same);
        }
    }

    /// Is `h` the new length of an array (`xs.push(x)`), or a conditional of such?
    pub(crate) fn is_push_length(&self, h: &hir::Expr) -> bool {
        use hir::{Callee, ExprKind as H, Intrinsic as I};
        match &h.kind {
            H::Cast(x) => self.is_push_length(x),
            H::Call {
                callee: Callee::Intrinsic(I::ArrayPush),
                ..
            } => true,
            // Several items, or a spread (`push_items.rs`): the length read after them.
            H::Block(hir::Block { value: Some(v), .. }) => {
                self.is_push_length(v)
                    || matches!(
                        v.kind,
                        H::Call {
                            callee: Callee::Intrinsic(I::ArrayLen),
                            ..
                        }
                    )
            }
            H::If { then, els, .. } => self.is_push_length(then) && self.is_push_length(els),
            _ => false,
        }
    }

    /// The value `h` dropped: a block that gives nothing (a `?:` with one arm giving `void`).
    pub(crate) fn dropped_value(&mut self, h: hir::Expr) -> hir::Expr {
        let (unit, span) = (self.cx.ty.unit, h.span);
        if h.ty == unit {
            return h;
        }
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(h),
                span,
            }],
            value: None,
            span,
        };
        self.mk(hir::ExprKind::Block(block), unit, span)
    }

    /// Is `t` a function type giving `void` or a promise of it?
    fn fn_gives_nothing(&self, t: TyId) -> bool {
        let TyKind::FnPtr { ret, .. } = self.cx.ty.kind(t) else {
            return false;
        };
        self.cx.ty.promise_payload(*ret).unwrap_or(*ret) == self.cx.ty.unit
    }

    /// Is `e` a function that gives nothing, or a conditional with one: an arrow with no written
    /// result whose body gives nothing with parameters typed by `hint`, or a name of one?
    fn gives_nothing(&mut self, e: &ast::Expr, hint: TyId) -> bool {
        let ty = match &e.kind {
            ast::ExprKind::Paren(inner) => return self.gives_nothing(inner, hint),
            ast::ExprKind::Cond { then, els, .. } => {
                return self.gives_nothing(then, hint) || self.gives_nothing(els, hint)
            }
            ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. } => self.trial_type(e),
            ast::ExprKind::Arrow {
                ret: None, body, ..
            } if may_give_nothing(body) => {
                let outer = self.infer_result.replace(e.span);
                let ty = self.trial_with(|cx| cx.closure_checked(e, Some(hint), false).ty);
                self.infer_result = outer;
                ty
            }
            _ => None,
        };
        ty.is_some_and(|t| self.fn_gives_nothing(t))
    }
}

/// The name and the value of the property `p` of an object literal.
fn prop(p: &ast::ObjectProp) -> Option<(&ast::Ident, Cow<'_, ast::Expr>)> {
    match p {
        ast::ObjectProp::KeyValue(name, v) => Some((name, Cow::Borrowed(v))),
        ast::ObjectProp::Shorthand(name) => {
            let value = synth(ast::ExprKind::Ident(name.clone()), name.span);
            Some((name, Cow::Owned(value)))
        }
        _ => None,
    }
}

/// May `e` be a function: an arrow, or a name (told without its type)?
fn may_be_fn(e: &ast::Expr) -> bool {
    use ast::ExprKind as A;
    matches!(e.kind, A::Arrow { .. } | A::Ident(_) | A::Member { .. })
}

/// May the arrow body `b` give nothing (told without its types)?
fn may_give_nothing(b: &ast::ArrowBody) -> bool {
    match b {
        ast::ArrowBody::Block(b) => !crate::nested_closures::scan::returns_value(b),
        ast::ArrowBody::Expr(e) => expr_may_give_nothing(e),
    }
}

fn expr_may_give_nothing(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(x) | ast::ExprKind::Await(x) => expr_may_give_nothing(x),
        ast::ExprKind::Cond { then, .. } => expr_may_give_nothing(then),
        ast::ExprKind::Unary { op, .. } => *op == ast::UnaryOp::Void,
        ast::ExprKind::Call { .. } => true,
        _ => false,
    }
}

/// `e`, or the arms of a conditional.
fn arms<'e>(e: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) {
    match &e.kind {
        ast::ExprKind::Paren(x) => arms(x, out),
        ast::ExprKind::Cond { then, els, .. } => {
            arms(then, out);
            arms(els, out);
        }
        _ => out.push(e),
    }
}

/// The values of the `return`s of body `b`, outside nested functions.
fn returned_values<'e>(b: &'e ast::Block, out: &mut Vec<&'e ast::Expr>) {
    b.stmts.iter().for_each(|s| stmt_returned(s, out));
}

fn stmt_returned<'e>(s: &'e ast::Stmt, out: &mut Vec<&'e ast::Expr>) {
    use ast::StmtKind as S;
    match &s.kind {
        S::Return(Some(e)) => out.push(e),
        S::If { then, els, .. } => {
            returned_values(then, out);
            if let Some(s) = els {
                stmt_returned(s, out);
            }
        }
        S::While { body, .. }
        | S::DoWhile { body, .. }
        | S::For { body, .. }
        | S::ForOf { body, .. } => returned_values(body, out),
        S::Block(b) | S::Unsafe(b) => returned_values(b, out),
        S::Labeled { body, .. } => stmt_returned(body, out),
        S::Switch { cases, .. } => {
            for c in cases {
                c.body.iter().for_each(|s| stmt_returned(s, out));
            }
        }
        S::Try {
            body,
            catch,
            finally,
        } => {
            returned_values(body, out);
            if let Some((_, c)) = catch {
                returned_values(c, out);
            }
            if let Some(f) = finally {
                returned_values(f, out);
            }
        }
        _ => {}
    }
}
