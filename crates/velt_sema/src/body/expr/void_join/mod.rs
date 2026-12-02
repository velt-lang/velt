//! Functions joined with one that gives nothing: `c ? (s) => xs.push(s) : (s) => {}`, an array of
//! both, two `return`s. They are looked at together before they are checked, as no type from
//! context says what they give: where one gives nothing, the others drop what they give, as
//! TypeScript's union of the two is called. An arrow giving a value is checked as giving `void`;
//! another function is converted to the function type giving `void` (`Promise<void>` beside one
//! giving `Promise<void>`).

mod push;
mod shapes;

pub(crate) use push::stmt_holds_push;

use std::borrow::Cow;

use velt_common::Span;
use velt_syntax::ast;

use super::args::Callable;
use super::callback::{synth, Callee, Wrap};
use super::callback_wrap::Shape;
use crate::body::{FnCx, MainJoins, Want};
use crate::hir::{self, TyId, TyKind};
use shapes::{
    arms, gives_push, is_arrow, is_name, may_be_fn, may_give_nothing, may_not_complete, prop,
    returned_values, suspends, takes_untyped,
};

impl FnCx<'_, '_> {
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
        self.mark_join(es, Join::Values);
    }

    /// [`Self::mark_void_siblings`] of the branches of a `?:`, unless the `?:` checks as before
    /// marks: then the way it does ([`Self::unmarked_way`]).
    pub(super) fn mark_void_branches(
        &mut self,
        cond: &ast::Expr,
        then: &ast::Expr,
        els: &ast::Expr,
        span: Span,
    ) -> Option<MainJoins> {
        match self.mark_join(&[then, els], Join::Branches(cond, then, els, span)) {
            Joined::Unmarked(way) => Some(way),
            Joined::New | Joined::Never => None,
        }
    }

    /// [`Self::array_lit`] against `exp` from [`Self::array_expected`], functions among its
    /// elements joined ([`Self::array_join`]).
    pub(super) fn array_lit_in(
        &mut self,
        elems: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let way = self.array_join(elems, exp, span);
        self.joined(way, |s| s.array_lit_checked(elems, exp, span))
    }

    /// `check`, with joins checked the way `way` says (`None`: as they are).
    pub(super) fn joined(
        &mut self,
        way: Option<MainJoins>,
        check: impl FnOnce(&mut Self) -> hir::Expr,
    ) -> hir::Expr {
        let Some(way) = way else {
            return check(self);
        };
        let outer = std::mem::replace(&mut self.main_joins, way);
        let h = check(self);
        self.main_joins = outer;
        h
    }

    /// The way the elements of an array literal with no element type from context (`exp`) are
    /// checked as before marks, where they join functions that disagree and check that way;
    /// else they are marked ([`Self::mark_void_siblings`]). Where a context says something of
    /// the type (`[K, V][]` while inferring `K` and `V`), the literal alone doesn't say whether
    /// its type fits: marked.
    pub(super) fn array_join(
        &mut self,
        elems: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<MainJoins> {
        if self.main_joins != MainJoins::Off || elems.len() < 2 {
            return None;
        }
        let es: Vec<&ast::Expr> = elems.iter().collect();
        if let Some(t) = exp {
            if matches!(self.cx.ty.kind(t), TyKind::Tuple(_)) {
                return None;
            }
            let elem = self.literal_elem(t, elems);
            if elem.is_none_or(|t| self.cx.ty.has_error(t)) {
                self.mark_void_siblings(&es);
            }
            return None;
        }
        match self.mark_join(&es, Join::Array(elems, exp, span)) {
            Joined::Unmarked(way) => Some(way),
            Joined::New | Joined::Never => None,
        }
    }

    /// The first way of checking `join` as before marks that passes: with `push` giving its new
    /// length, then (where the join holds a function giving one: `pushes`) with it giving
    /// nothing, as before it gave the length. `None`: neither checks.
    fn unmarked_way(&mut self, join: &Join<'_>, pushes: bool) -> Option<MainJoins> {
        let ways: &[MainJoins] = match pushes {
            true => &[MainJoins::Length, MainJoins::Void],
            false => &[MainJoins::Length],
        };
        for &way in ways {
            let outer = std::mem::replace(&mut self.main_joins, way);
            let mut split = false;
            let ok = self
                .trial_with(|lw| {
                    let t = lw.join_check(join);
                    // With `push` giving its length, a join that holds one may split instead.
                    split = pushes && way == MainJoins::Length && lw.split_join(t);
                    t
                })
                .is_some();
            self.main_joins = outer;
            if ok && !split {
                return Some(way);
            }
        }
        None
    }

    /// Checks the code that joins (`join`), for [`Self::unmarked_way`].
    fn join_check(&mut self, join: &Join<'_>) -> TyId {
        match *join {
            Join::Branches(cond, then, els, span) => self.ternary(cond, then, els, None, span).ty,
            Join::Array(elems, exp, span) => self.array_lit_in(elems, exp, span).ty,
            Join::Returns(b) => {
                self.f.returns_kept = true;
                let mut stmts = vec![];
                self.stmts_into(&b.stmts, &mut stmts);
                let mut block = hir::Block {
                    stmts,
                    value: None,
                    span: b.span,
                };
                self.finish_inferred_ret(&mut block)
            }
            Join::Values => unreachable!("ICE: values side by side are not checked as before"),
        }
    }

    /// Marks `es` as [`Self::mark_void_siblings`] does, `join` saying where they are joined. A
    /// `?:`, an array or `return`s whose functions disagree, or that hold one giving `push`'s
    /// new length, are checked as before marks where that checks ([`Self::unmarked_way`]).
    fn mark_join(&mut self, es: &[&ast::Expr], join: Join<'_>) -> Joined {
        let mut vs = vec![];
        es.iter().for_each(|e| arms(e, &mut vs));
        if vs.len() < 2 {
            return Joined::New;
        }
        let tried = !matches!(join, Join::Values);
        let pushes = tried && vs.iter().any(|e| gives_push(e));
        if pushes {
            if let Some(way) = self.unmarked_way(&join, true) {
                return Joined::Unmarked(way);
            }
        }
        let Some(gives) = self.join_gives(&vs, pushes) else {
            self.mark_inner(&vs);
            return Joined::New;
        };
        let nothing = |gs: &[(&ast::Expr, Gives)], n: Gives| gs.iter().any(|(_, g)| *g == n);
        // A value beside nothing, a promise of one beside a promise of nothing.
        let (plain, promised) = (
            nothing(&gives, Gives::Nothing),
            nothing(&gives, Gives::PromiseOfNothing),
        );
        let marks = plain != promised;
        if marks && tried && !pushes {
            if let Some(way) = self.unmarked_way(&join, false) {
                return Joined::Unmarked(way);
            }
        }
        self.mark_inner(&vs);
        self.never_ends_first(&gives, marks);
        let never = nothing(&gives, Gives::Never);
        if !marks {
            return Joined::of(never);
        }
        for (e, g) in gives {
            let arrow = matches!(&e.kind, ast::ExprKind::Arrow { ret: None, .. });
            let marked = match g {
                Gives::Value if plain => true,
                Gives::AsyncValue if promised => true,
                Gives::PromiseValue if promised => true,
                _ => false,
            };
            if !marked {
                continue;
            }
            self.dropped_results.insert(e.span);
            // An arrow whose body says what it gives is checked as giving `void` (an async one
            // `Promise<void>`); another function is converted.
            if arrow && (g == Gives::Value || g == Gives::AsyncValue) {
                self.void_arrows.insert(e.span);
            }
        }
        Joined::of(never)
    }

    /// Marks the functions joined inside the arrays and objects `vs` joins: one position of the
    /// arrays, one name of the objects ([`Self::mark_void_siblings`]).
    fn mark_inner(&mut self, vs: &[&ast::Expr]) {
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
    }

    /// What the functions `vs` joins give, where that is known (`None`: one is no function, or
    /// fewer than two may be). With `pushes`, an arrow giving `push`'s new length gives nothing,
    /// as before it gave the length: the join didn't check otherwise.
    fn join_gives<'e>(
        &mut self,
        vs: &[&'e ast::Expr],
        pushes: bool,
    ) -> Option<Vec<(&'e ast::Expr, Gives)>> {
        // Arrows are told by their bodies where those say enough, named functions and arrows with
        // a written result by their types; what another expression gives is told only where
        // something gives nothing.
        let (arrows, others): (Vec<&ast::Expr>, Vec<&ast::Expr>) = (vs.iter().copied())
            .filter(|e| may_be_fn(e))
            .partition(|e| is_arrow(e));
        let (named, others): (Vec<&ast::Expr>, Vec<&ast::Expr>) =
            others.into_iter().partition(|e| is_name(e));
        if arrows.is_empty() && named.len() + others.len() < 2 {
            return None;
        }
        let mut gives = vec![];
        let mut untyped = vec![];
        for e in arrows.into_iter().chain(named) {
            let pushed = match &e.kind {
                ast::ExprKind::Arrow {
                    is_async,
                    ret: None,
                    ..
                } if pushes && gives_push(e) => Some(match is_async {
                    true => Gives::PromiseOfNothing,
                    false => Gives::Nothing,
                }),
                _ => None,
            };
            match pushed.or_else(|| self.gives(e, None)) {
                Some(Gives::Other) => return None,
                Some(g) => gives.push((e, g)),
                None if takes_untyped(e) => untyped.push(e),
                None => {}
            }
        }
        // An arrow whose parameters are typed by context only: by the parameters of another.
        let hint = match untyped.is_empty() {
            true => None,
            false => (gives.iter())
                .find_map(|(e, _)| self.trial_type(e))
                .and_then(|t| self.params_only(t)),
        };
        for e in untyped.into_iter().filter(|_| hint.is_some()) {
            match self.gives(e, hint) {
                Some(Gives::Other) => return None,
                Some(g) => gives.push((e, g)),
                None => {}
            }
        }
        let nothing = |n: Gives| gives.iter().any(|(_, g)| *g == n);
        if nothing(Gives::Nothing) || nothing(Gives::PromiseOfNothing) {
            for e in others {
                match self.gives(e, None) {
                    Some(Gives::Other) => return None,
                    Some(g) => gives.push((e, g)),
                    None => {}
                }
            }
        }
        Some(gives)
    }

    /// The arrows of `gives` that never end are checked where the type of one giving a value is
    /// expected (that type giving nothing, or a promise of nothing, where the others are `marked`
    /// to drop their values): first in the join, their own type would be the others' context
    /// (`never` or `Promise<void>`, not the value's).
    fn never_ends_first(&mut self, gives: &[(&ast::Expr, Gives)], marked: bool) {
        let nevers: Vec<Span> = (gives.iter())
            .filter(|(e, g)| *g == Gives::Never && is_arrow(e))
            .map(|(e, _)| e.span)
            .collect();
        if nevers.is_empty() {
            return;
        }
        let value = gives
            .iter()
            .find(|(_, g)| matches!(g, Gives::Value | Gives::AsyncValue | Gives::PromiseValue));
        let Some(t) = value.and_then(|(e, _)| self.trial_type(e)) else {
            return;
        };
        let t = match marked {
            true => match self.void_fn(t) {
                Some(v) => v,
                None => return,
            },
            false => t,
        };
        for at in nevers {
            self.never_hints.insert(at, t);
        }
    }

    /// What the function `e` gives (`None`: it is not known), checked where
    /// `hint` is expected when given (the parameters of another, [`Self::params_only`]).
    fn gives(&mut self, e: &ast::Expr, hint: Option<TyId>) -> Option<Gives> {
        if let ast::ExprKind::Arrow {
            ret: None,
            body,
            is_async,
            ..
        } = &e.kind
        {
            match body {
                // A value, told without its type.
                _ if !may_give_nothing(body) => {
                    return Some(if *is_async {
                        Gives::AsyncValue
                    } else {
                        Gives::Value
                    })
                }
                // Each statement completes: the end is reached.
                ast::ArrowBody::Block(b) if !may_not_complete(&b.stmts) => {
                    return Some(match is_async {
                        true => Gives::PromiseOfNothing,
                        false => Gives::Nothing,
                    })
                }
                // Its type says `Promise<void>` where it never ends: told by the body.
                ast::ArrowBody::Block(_) if *is_async => {
                    return match self.ends_never(e)? {
                        true => Some(Gives::Never),
                        false => Some(Gives::PromiseOfNothing),
                    };
                }
                _ => {}
            }
        }
        let t = match hint {
            Some(h) => self.trial_with(|lw| lw.expr(e, Some(h), Want::Borrow).ty)?,
            None => self.trial_type(e)?,
        };
        if !self.is_fn_elem(t) {
            return Some(Gives::Other);
        }
        let t = self.cx.ty.core(t).unwrap_or(t);
        let TyKind::FnPtr { ret, .. } = *self.cx.ty.kind(t) else {
            return Some(Gives::Other);
        };
        let ty = &self.cx.ty;
        let is_async = matches!(&e.kind, ast::ExprKind::Arrow { is_async: true, .. });
        let gives = match ty.promise_payload(ret) {
            _ if ret == ty.unit => Gives::Nothing,
            _ if ret == ty.never => return Some(Gives::Never),
            Some(v) if v == ty.unit => Gives::PromiseOfNothing,
            Some(_) if is_async => Gives::AsyncValue,
            Some(_) => Gives::PromiseValue,
            None => Gives::Value,
        };
        // A declared function giving nothing whose end may not be reached (TypeScript says
        // `void` where it never ends, Velt too).
        if matches!(gives, Gives::Nothing | Gives::PromiseOfNothing)
            && matches!(e.kind, ast::ExprKind::Ident(_))
            && self.ends_never(e)?
        {
            return Some(Gives::Never);
        }
        Some(gives)
    }

    /// Does the function `e`, an async arrow or a name of a declared function, never end?
    /// Told by the type of its body checked as a sync arrow's, which is `never` where the end
    /// can't be reached. `None` where that is not known: a body with `await` or `yield`, a
    /// generic function, one whose check fails.
    fn ends_never(&mut self, e: &ast::Expr) -> Option<bool> {
        let at = Span {
            hi: e.span.lo,
            ..e.span
        };
        let (params, body) = match &e.kind {
            ast::ExprKind::Arrow {
                params,
                ret: None,
                body: ast::ArrowBody::Block(b),
                type_params,
                ..
            } if type_params.is_empty() => (params.clone(), b),
            ast::ExprKind::Ident(id) if !self.is_local_name(&id.name) => {
                let Some(crate::ctx::Item::Def(d)) =
                    self.cx.lookup_item_at(self.module, &id.name, id.span)
                else {
                    return Some(false);
                };
                let crate::defs::DefInfo::Fn(f) = &self.cx.info[d.0 as usize] else {
                    return Some(false);
                };
                let Some(crate::defs::FnSource::Decl(decl)) = f.source else {
                    return Some(false);
                };
                let sig = &decl.sig;
                if sig.ret.is_some() || !may_not_complete(&decl.body.stmts) {
                    return Some(false);
                }
                if !sig.generics.is_empty() {
                    return None;
                }
                let params = (sig.params.iter())
                    .map(|p| ast::ArrowParam {
                        name: p.name.clone(),
                        pattern: p.pattern.clone(),
                        ty: Some(p.ty.clone()),
                        default: p.default.clone(),
                        optional: p.optional,
                        rest: p.rest,
                    })
                    .collect();
                (params, &decl.body)
            }
            _ => return Some(false),
        };
        if suspends(body) {
            return None;
        }
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![],
            params,
            ret: None,
            throws: None,
            body: ast::ArrowBody::Block(body.clone()),
            is_async: false,
        };
        let t = self.trial_type(&synth(arrow, at))?;
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { ret, .. } => Some(*ret == self.cx.ty.never),
            _ => None,
        }
    }

    /// `h`, the value of `e`, checked where `exp` is expected: converted to a function giving
    /// `void` when `e` is a function marked as such ([`Self::mark_void_siblings`]; a marked arrow
    /// gives `void` already), or one is expected where no frame holds the hidden local a
    /// conversion of `h` needs (module state, a field initializer).
    pub(super) fn dropped_result(
        &mut self,
        e: &ast::Expr,
        h: hir::Expr,
        exp: Option<TyId>,
    ) -> hir::Expr {
        let marked = !self.dropped_results.is_empty() && self.dropped_results.contains(&e.span);
        if !marked && (exp.is_none() || !self.frameless() || !may_be_fn(e) || is_arrow(e)) {
            return h;
        }
        let Some(void) = self.void_fn(h.ty) else {
            return h;
        };
        let by_name = self.frameless() && self.called_by_name(e);
        let mut to = void;
        if !marked {
            // A name is wrapped by `adapted_fn_value`.
            match exp.map(|t| self.cx.ty.core(t).unwrap_or(t)) {
                Some(t) if !by_name && t != h.ty && self.gives_as_void(t, void) => to = t,
                _ => return h,
            }
        }
        // The conversion checks a call of the function, at the same place.
        self.dropped_results.remove(&e.span);
        let outer = std::mem::replace(&mut self.dropping_result, true);
        let h = if by_name {
            let shape = self.fn_shape(void);
            let callee = Callee::Named(e.clone());
            self.wrap(callee, shape, &shape.same(), Wrap::Call, Some(void))
        } else if self.frameless() {
            self.in_frame(e, to)
        } else {
            self.coerce(h, void)
        };
        self.dropping_result = outer;
        if marked {
            self.dropped_results.insert(e.span);
        }
        h
    }

    /// The function type `t` giving what is not known (`error`), for an arrow converted after a
    /// check of its own: its parameters are typed by `t`, what it gives by its body.
    pub(super) fn params_only(&mut self, t: TyId) -> Option<TyId> {
        let t = self.cx.ty.core(t).unwrap_or(t);
        let TyKind::FnPtr {
            params,
            throws,
            rest,
            ..
        } = self.cx.ty.kind(t).clone()
        else {
            return None;
        };
        let ret = self.cx.ty.error;
        Some(self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        }))
    }

    /// Does the function type `t` give what `void` does, for as many parameters?
    fn gives_as_void(&self, t: TyId, void: TyId) -> bool {
        match (self.cx.ty.kind(t), self.cx.ty.kind(void)) {
            (
                TyKind::FnPtr {
                    params: p, ret: r, ..
                },
                TyKind::FnPtr {
                    params: q, ret: s, ..
                },
            ) => p.len() == q.len() && r == s,
            _ => false,
        }
    }

    /// `(() => e)()`, `e` converted to `to` in the arrow's frame and read once.
    fn in_frame(&mut self, e: &ast::Expr, to: TyId) -> hir::Expr {
        // An empty place where `e` starts: its own is that of a marked function.
        let at = Span {
            hi: e.span.lo,
            ..e.span
        };
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![],
            params: vec![],
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(e.clone())),
            is_async: false,
        };
        let callee = ast::ExprKind::Paren(Box::new(synth(arrow, at)));
        let call = ast::ExprKind::Call {
            callee: Box::new(synth(callee, at)),
            type_args: vec![],
            args: vec![],
            optional: false,
        };
        let inner = TyKind::FnPtr {
            params: vec![],
            ret: to,
            throws: self.cx.ty.error,
            rest: false,
        };
        let inner = self.cx.ty.intern(inner);
        let outer = self.immediate_hint.replace((at, inner));
        let h = self.expr(&synth(call, at), Some(to), Want::Move);
        self.immediate_hint = outer;
        h
    }

    /// Does `e` name a module-level function or constant, which a wrapper calls by its name (a
    /// `let` would be read when called, not once)?
    fn called_by_name(&mut self, e: &ast::Expr) -> bool {
        let ast::ExprKind::Ident(id) = &e.kind else {
            return false;
        };
        if self.is_local_name(&id.name) {
            return false;
        }
        match self.cx.lookup_item_at(self.module, &id.name, id.span) {
            Some(crate::ctx::Item::Def(d)) => match &self.cx.info[d.0 as usize] {
                crate::defs::DefInfo::Fn(_) => true,
                crate::defs::DefInfo::Global(g) => !g.mutable,
                _ => false,
            },
            _ => false,
        }
    }

    /// The shape of the parameters of the function type `t`.
    fn fn_shape(&self, t: TyId) -> Shape {
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { params, rest, .. } => Shape::of(params.len(), *rest),
            _ => unreachable!("ICE: a function type"),
        }
    }

    /// The element type `elem` an array literal's context gives, when it is known (else its
    /// elements are joined: [`Self::array_join`]).
    pub(super) fn known_elem(&self, elem: Option<TyId>) -> Option<TyId> {
        elem.filter(|t| !self.cx.ty.has_error(*t))
    }

    /// The statements of the function body `b`, the values it returns joined where its result is
    /// inferred: as before marks where that checks ([`Self::unmarked_way`]), else marked.
    pub(crate) fn fn_body_stmts(&mut self, b: &ast::Block, out: &mut Vec<hir::Stmt>) {
        if self.f.ret.is_some() {
            return self.stmts_into(&b.stmts, out);
        }
        if self.main_joins != MainJoins::Off {
            // Checked as before marks: nothing converted either.
            self.f.returns_kept = true;
            return self.stmts_into(&b.stmts, out);
        }
        let mut values = vec![];
        returned_values(b, &mut values);
        let joined = self.mark_join(&values, Join::Returns(b));
        self.f.returns_kept = !matches!(joined, Joined::New);
        let Joined::Unmarked(way) = joined else {
            return self.stmts_into(&b.stmts, out);
        };
        let outer = std::mem::replace(&mut self.main_joins, way);
        self.stmts_into(&b.stmts, out);
        self.main_joins = outer;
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
}

/// What a function gives, for [`FnCx::mark_void_siblings`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gives {
    Nothing,
    PromiseOfNothing,
    Value,
    /// An `async` arrow giving a value.
    AsyncValue,
    /// A promise of a value, not from an `async` arrow.
    PromiseValue,
    /// Never ends (its type may say `void` or `Promise<void>` all the same).
    Never,
    /// No function.
    Other,
}

/// Where functions are joined ([`FnCx::mark_join`]).
enum Join<'e> {
    /// Values side by side: array elements, properties, arguments for one type parameter.
    Values,
    /// The branches of the `?:` `cond ? then : els` at `span`.
    Branches(&'e ast::Expr, &'e ast::Expr, &'e ast::Expr, Span),
    /// The values the function body `.0` returns.
    Returns(&'e ast::Block),
    /// The values of an array literal with no element type from context (`exp`) at `span`.
    Array(&'e [ast::Expr], Option<TyId>, Span),
}

/// How functions were joined ([`FnCx::mark_join`]).
enum Joined {
    /// Marked where they disagree, or nothing to mark.
    New,
    /// One never ends: the others keep their types.
    Never,
    /// Checked as before marks, the way given.
    Unmarked(MainJoins),
}

impl Joined {
    fn of(never: bool) -> Self {
        match never {
            true => Joined::Never,
            false => Joined::New,
        }
    }
}
