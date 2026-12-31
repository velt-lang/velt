//! `Object.assign({}, a, b)`: a target written as an object literal is a new object, which
//! nothing else refers to, so the call is the literal with the sources spread into it, `{ ...a,
//! ...b }`, of the type that has their fields. Written into the literal instead
//! (object_assign.rs), a source's field that its type doesn't declare is an error.
//!
//! JavaScript evaluates every argument before it copies the first source. So where evaluating one
//! may run something, the arguments are evaluated into temporaries, and those are spread.
//!
//! A target that has fields is written to where that compiles, which keeps its type; a literal
//! with a getter or a setter always is (a source's value goes through the setter).

use velt_common::Span;
use velt_syntax::ast;

use super::iface_object::is_accessor;
use super::object_builtins::strip_parens;
use super::setters::synth;
use crate::body::recheck::Mark;
use crate::body::{FnCx, Want};
use crate::ctx::Ctx;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, TyId, TyKind};
use crate::units::asked::Question;

impl FnCx<'_, '_> {
    /// `Object.assign(...)`, where a value of type `exp` is expected and used as `want` says.
    pub(super) fn object_assign_value(
        &mut self,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        (exp, want): (Option<TyId>, Want),
        span: Span,
    ) -> hir::Expr {
        let fields = match type_args.is_empty() {
            true => new_object(args),
            false => None,
        };
        let Some(fields) = fields else {
            return self.object_assign_call(type_args, args, want, span);
        };
        if fields == 0 {
            let h = self.assign_spread(args, exp, span);
            return self.assigned_record(h, span);
        }
        for spread in [false, true] {
            let mark = Mark::here(self.cx);
            let frames = self.trial_frames();
            let h = match spread {
                false => self.object_assign_call(type_args, args, want, span),
                true => self.assign_spread(args, exp, span),
            };
            if !mark.own_errors(self.cx) {
                return h;
            }
            mark.rollback(self.cx);
            self.restore_trial_frames(frames);
        }
        self.object_assign_call(type_args, args, want, span)
    }

    /// The record `h` that `Object.assign` made of its sources by spreading them, whose keys it would have
    /// written: `__proto__` is none of them then (std/lang/hooks/record_proto.velt).
    fn assigned_record(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        if !matches!(self.record_args(h.ty), Some((k, _)) if k == self.cx.ty.str_) {
            return h;
        }
        let ty = h.ty;
        let mut lets = vec![];
        let made = self.temp("<assigned>", h, &mut lets);
        let H::Local(l, _) = made.kind else {
            unreachable!("ICE: a temporary is a local");
        };
        let checked = velt_common::std_key!(record_assigned);
        let call = self.record_call(made, checked, &[], span);
        lets.push(hir::Stmt {
            kind: hir::StmtKind::Expr(call),
            span,
        });
        let read = self.read_temp(l, ty, span);
        self.with_lets(lets, read)
    }

    /// The object of the literal `args[0]` with the other `args` spread into it, in their order.
    fn assign_spread(&mut self, args: &[ast::Expr], exp: Option<TyId>, span: Span) -> hir::Expr {
        self.push_scope();
        let mut lets = vec![];
        let mark = self.cx.diags.len();
        let mut open = vec![];
        // A source whose type isn't known before it is checked goes into a temporary too.
        let in_order = (args.iter().skip(1).all(quiet) || args.len() == 2 && quiet(&args[0]))
            && args
                .iter()
                .skip(1)
                .all(|a| is_literal(a) || self.peek_ty(a).is_some());
        let mut props = vec![];
        for (i, a) in args.iter().enumerate() {
            match &strip_parens(a).kind {
                ast::ExprKind::Object(own) if i == 0 && (in_order || own.is_empty()) => {
                    props.extend(own.clone())
                }
                _ if in_order => {
                    if let Some(t) = self.peek_ty(a).filter(|_| i > 0) {
                        self.known_source(t, a, &mut open);
                    }
                    props.push(ast::ObjectProp::Spread(a.clone()))
                }
                _ => {
                    let want = match i {
                        0 => Want::Move,
                        _ => Want::Borrow,
                    };
                    let h = self.expr(a, None, want);
                    if i > 0 {
                        self.known_source(h.ty, a, &mut open);
                    }
                    let name = format!("<assign@{}:{i}>", span.lo);
                    self.named_temp(&name, h, &mut lets);
                    // At its own place: a literal tells its spreads apart by where they are
                    // (`written_order.rs`).
                    let at = a.span;
                    let read = synth(ast::ExprKind::Ident(ast::Ident { name, span: at }), at);
                    props.push(ast::ObjectProp::Spread(read));
                }
            }
        }
        if self.cx.diags.len() > mark {
            self.pop_scope();
            return self.error_expr(span);
        }
        let object = synth(ast::ExprKind::Object(props), span);
        let h = self.expr(&object, exp, Want::Move);
        self.pop_scope();
        if let Some(first) = spread_object(&h).filter(|_| !open.is_empty()) {
            // Known at each instantiation (`Ctx::reduce_convert`).
            let sources = self.cx.ty.intern(TyKind::Tuple(open));
            self.requirement(vec![sources], (first, first, span));
        }
        self.with_lets(lets, h)
    }

    /// Reports the source `a` of type `t` when it has own fields that a spread would leave out
    /// (`Ctx::whole_source`). A type known only per instantiation goes to `open`.
    fn known_source(&mut self, t: TyId, a: &ast::Expr, open: &mut Vec<TyId>) {
        let core = self.cx.ty.core(t).unwrap_or(t);
        if self.deferred_object(core) {
            open.push(core);
            return;
        }
        // A class instance that may be missing is not spread yet.
        if core != t {
            self.cx.whole_source(core, false, a.span);
            return;
        }
        // The spread copies the keys a class's type hides too (`spread_class.rs`), but for what a
        // generic subclass adds.
        if let Some((d, _)) = self.cx.class_of(t) {
            if self.cx.added_by_subclasses(d).1 {
                self.cx.other_class_source(t, a.span);
            }
        }
    }
}

/// How many properties the object literal has that the call `Object.assign(...args)` writes its
/// sources to; `None` for another target, one with an accessor, or sources that are spread.
fn new_object(args: &[ast::Expr]) -> Option<usize> {
    let (target, sources) = args.split_first()?;
    let ast::ExprKind::Object(props) = &strip_parens(target).kind else {
        return None;
    };
    let spread = |a: &ast::Expr| matches!(a.kind, ast::ExprKind::Spread(_));
    let own =
        |p: &ast::ObjectProp| !matches!(p, ast::ObjectProp::Method(_)) && is_accessor(p).is_none();
    (!sources.is_empty() && !sources.iter().any(spread) && props.iter().all(own))
        .then_some(props.len())
}

impl Ctx<'_> {
    /// Reports an `Object.assign` source of type `t` whose fields may be more than `t`'s.
    pub(super) fn other_class_source(&mut self, t: TyId, span: Span) {
        let tn = self.display(t);
        self.err(
            format!("`Object.assign` from a `{tn}`, which may hold an instance of another class, is not supported yet"),
            span,
        );
    }

    /// The requirement that the sources of an `Object.assign`, of the types in tuple `sources`,
    /// which are known only per instantiation, are spread whole: `sources`, or `Error` (reported
    /// at `span`) where one isn't.
    pub(crate) fn reduce_assign_sources(&mut self, sources: TyId, span: Span) -> TyId {
        let TyKind::Tuple(ts) = self.ty.kind(sources).clone() else {
            return self.ty.error;
        };
        match ts.into_iter().all(|t| self.whole_source(t, false, span)) {
            true => sources,
            false => self.ty.error,
        }
    }

    /// Has a source of type `t` (`exact`: an instance of just that class) only own fields that a
    /// spread copies? Else reported at `span`: it may hold an instance of a subclass, or its class
    /// has a `private` field, an own property like any other in JavaScript (a `#field` is none).
    /// A spread leaves these out without a word (#617).
    fn whole_source(&mut self, t: TyId, exact: bool, span: Span) -> bool {
        let core = self.ty.core(t).unwrap_or(t);
        let Some((d, _)) = self.class_of(core) else {
            return true;
        };
        let class = |s: DefId| self.adt(s).filter(|a| a.kind == AdtKind::Class);
        let subclass = |&s: &DefId| s != d && class(s).is_some() && self.class_extends(s, d);
        if !exact
            && self
                .classes_asked(Question::Subclasses(d))
                .iter()
                .any(subclass)
        {
            self.other_class_source(core, span);
            return false;
        }
        // What a class of std keeps (a `Map`'s entries) is no own property in JavaScript.
        let own = |s: DefId| (self.adt(s)).is_some_and(|a| !self.modules[a.module].is_std);
        let mut fields = class(d).into_iter().flat_map(|a| &a.fields);
        let private = fields
            .find(|f| f.private_to.is_some_and(own) && !f.name.starts_with('#'))
            .map(|f| f.name.clone());
        let Some(name) = private else {
            return true;
        };
        let tn = self.display(core);
        self.err(
            format!("`Object.assign` from a `{tn}` onto a new object is not supported yet: it copies the private field `{name}`, which the object's type can't have"),
            span,
        );
        false
    }
}

/// The type of the first part of the spread that `h` is, one of parts known only per
/// instantiation (`Intrinsic::SpreadObject`, in the blocks binding its parts).
fn spread_object(h: &hir::Expr) -> Option<TyId> {
    match &h.kind {
        H::Block(b) => spread_object(b.value.as_ref()?),
        H::Upcast(x) => spread_object(x),
        H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::SpreadObject),
            args,
        } => args.first().map(|a| a.ty),
        _ => None,
    }
}

fn is_literal(e: &ast::Expr) -> bool {
    matches!(strip_parens(e).kind, ast::ExprKind::Object(_))
}

/// Does evaluating `e` run nothing: a variable, a literal, a function, or an object or array
/// literal of these?
fn quiet(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    match &e.kind {
        E::Lit(_) | E::Ident(_) | E::This | E::Arrow { .. } => true,
        E::Paren(x) => quiet(x),
        E::Array(xs) => xs.iter().all(quiet),
        E::Object(props) => props.iter().all(|p| match p {
            ast::ObjectProp::KeyValue(_, v) => quiet(v),
            ast::ObjectProp::Shorthand(_) => true,
            _ => false,
        }),
        _ => false,
    }
}
