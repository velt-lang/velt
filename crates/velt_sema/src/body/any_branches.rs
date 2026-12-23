//! `x || a` with `x: T` and `a: any` (`any_fallback`), taken apart where it is used. For a typed
//! target ([`FnCx::any_branches`]) `x` stays what it is and `a` converts. For an operator, a
//! property, an index, a method call or a template around it ([`FnCx::per_branch`]) there are two
//! cases: a `T` (`x`, or an `any` that holds one, the same object), where the use is that of a `T`,
//! and any other value, where it is that of an `any`. So a use costs a test more than one of a
//! `T`, and what an `any` doesn't take yet (#924) still works on a `T`. An array or an object of
//! an object type is used as the `any` it is, which takes what a `T` does.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::any_cases::shared_local;
use super::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, TyId};

/// How many branches a use is written for, at most.
const MOST: usize = 6;

/// `f(e)` as written in the source.
fn call(name: &str, e: ast::Expr) -> ast::Expr {
    let span = e.span;
    let callee = E::Ident(ast::Ident {
        name: name.into(),
        span,
    });
    let kind = E::Call {
        callee: Box::new(synth(callee, span)),
        type_args: vec![],
        args: vec![e],
        optional: false,
    };
    synth(kind, span)
}

fn synth(kind: E, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

/// Is `e` a name or a literal, which each branch can read again?
fn simple(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Ident(_) | E::Lit(_) => true,
        E::Paren(x) => simple(x),
        E::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => matches!(expr.kind, E::Lit(_)),
        _ => false,
    }
}

/// Is `e` at most `room` names, literals, members and operators, which each case may have its own
/// of: only one of them runs.
fn small(e: &ast::Expr, room: &mut u32) -> bool {
    let Some(left) = room.checked_sub(1) else {
        return false;
    };
    *room = left;
    match &e.kind {
        E::Ident(_) | E::Lit(_) => true,
        E::Paren(x) | E::Unary { expr: x, .. } => small(x, room),
        E::Member { object, .. } => small(object, room),
        E::Index { object, index, .. } => small(object, room) && small(index, room),
        E::Binary { lhs, rhs, .. } => small(lhs, room) && small(rhs, room),
        E::Cond { cond, then, els } => small(cond, room) && small(then, room) && small(els, room),
        _ => false,
    }
}

/// Does the check of `e` leave nothing behind that a second check must not find: no function in
/// it, no assignment other than `e` itself?
fn plain(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Ident(_) | E::Lit(_) => true,
        E::Paren(x) | E::Unary { expr: x, .. } | E::Spread(x) => plain(x),
        E::Member { object, .. } => plain(object),
        E::Index { object, index, .. } => plain(object) && plain(index),
        E::Binary { lhs, rhs, .. } => plain(lhs) && plain(rhs),
        E::Cond { cond, then, els } => plain(cond) && plain(then) && plain(els),
        E::Call { callee, args, .. } => plain(callee) && args.iter().all(plain),
        E::Array(es) | E::Template { exprs: es, .. } => es.iter().all(plain),
        _ => false,
    }
}

/// [`plain`] of a use, which may be a write.
fn plain_use(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Assign { target, value, .. } => plain(target) && plain(value),
        E::Update { target, .. } => plain(target),
        _ => plain(e),
    }
}

/// The state of the function before a use is tried, to restore when it doesn't check. All of it
/// is copied only for a use that needs it ([`plain`]): a function of many uses would copy its
/// many variables for each.
enum Before {
    Uses(super::any_fallback::Noted),
    All(Box<super::expr::trial_frames::TrialFrames>),
}

/// Is `e` names and literals, also joined by `||` and the like, whose value assigns nothing?
fn reads_only(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Paren(x) => reads_only(x),
        E::Binary { lhs, rhs, .. } => reads_only(lhs) && reads_only(rhs),
        _ => simple(e),
    }
}

impl FnCx<'_, '_> {
    /// `l op r`, an operand of which is an `x || a`: on each case's value (`sides`: the operands
    /// as written). An operand that is no name or literal, which each case can read, is held in
    /// a `const` first, as is a variable that the right operand may assign.
    pub(super) fn per_branch_binary(
        &mut self,
        op: ast::BinaryOp,
        (l, r): (hir::Expr, hir::Expr),
        (lhs, rhs): (&ast::Expr, &ast::Expr),
        span: Span,
    ) -> Result<hir::Expr, Box<(hir::Expr, hir::Expr)>> {
        let cases = |cx: &Self, h: &hir::Expr| cx.cx.ty.any_fallbacks.contains_key(&h.ty);
        let (on_l, on_r) = (cases(self, &l), cases(self, &r));
        // A sum beside a string is one text, made in one go with what follows it.
        let str_ = self.cx.ty.str_;
        let text = op == ast::BinaryOp::Add && (l.ty == str_ || r.ty == str_);
        if text || !(on_l || on_r) || self.any_uses.off || self.any_uses.cases >= 2 {
            return Err(Box::new((l, r)));
        }
        let hold_l = match simple(lhs) {
            true => !reads_only(rhs) && !matches!(l.kind, H::Lit(_)),
            false => !on_l || !small(rhs, &mut 12),
        };
        let of = |a: ast::Expr, b: ast::Expr| {
            let (lhs, rhs) = (Box::new(a), Box::new(b));
            synth(E::Binary { op, lhs, rhs }, span)
        };
        if !hold_l && small(rhs, &mut 12) && on_l {
            let used = self.per_branch(l, &|v| of(v, rhs.clone()));
            return used.map_err(|l| Box::new((l, r)));
        }
        if !hold_l && on_r {
            let used = self.per_branch(r, &|v| of(lhs.clone(), v));
            return used.map_err(|r| Box::new((l, r)));
        }
        Ok(self.held_binary(op, (l, r), (lhs.span, rhs.span), span))
    }

    /// `l op r` with `l` held in a `const` before `r` runs, on each case's value.
    pub(in crate::body) fn held_binary(
        &mut self,
        op: ast::BinaryOp,
        (l, r): (hir::Expr, hir::Expr),
        (left, right): (Span, Span),
        span: Span,
    ) -> hir::Expr {
        let of = |a: ast::Expr, b: ast::Expr| {
            let (lhs, rhs) = (Box::new(a), Box::new(b));
            synth(E::Binary { op, lhs, rhs }, span)
        };
        let depth = self.any_uses.cases;
        let one = !self.cx.ty.any_fallbacks.contains_key(&l.ty);
        self.held(&format!("<left {depth}>"), l, left, |cx, l| {
            let r = match one {
                true => match cx.per_branch(r, &|v| of(l.clone(), v)) {
                    Ok(h) => return h,
                    Err(r) => r,
                },
                false => r,
            };
            cx.held(&format!("<right {depth}>"), r, right, |cx, r| {
                cx.expr(&of(l.clone(), r.clone()), None, Want::Move)
            })
        })
    }

    /// `body` with a `const` holding `h`, in its cases.
    fn held(
        &mut self,
        name: &str,
        h: hir::Expr,
        at: Span,
        body: impl FnOnce(&mut Self, &ast::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let h = self.share_if_place(h);
        self.push_scope();
        let name = ast::Ident {
            name: name.into(),
            span: at,
        };
        let local = self.declare_local(&name, h.ty, LocalKind::Const);
        let mut stmts = vec![];
        let init = Some(self.held_in_cases(local, h, &mut stmts));
        let kind = hir::StmtKind::Let { local, init };
        stmts.push(hir::Stmt { kind, span: at });
        let value = body(self, &synth(E::Ident(name), at));
        self.pop_scope();
        let (ty, span) = (value.ty, value.span);
        let block = hir::Block {
            stmts,
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// `h.name` of an `x || a` in `h`, on each branch's value.
    pub(super) fn per_branch_member(
        &mut self,
        h: hir::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        self.per_branch(h, &|v| {
            let object = Box::new(v);
            let (prop, optional) = (prop.clone(), false);
            let kind = E::Member {
                object,
                prop,
                optional,
            };
            synth(kind, span)
        })
    }

    /// The text of an `x || a` in `h`, on each case's value: a string itself, else as
    /// `text_of` writes it.
    fn per_branch_string(
        &mut self,
        h: hir::Expr,
        text_of: &dyn Fn(ast::Expr) -> ast::Expr,
    ) -> Result<hir::Expr, hir::Expr> {
        let str_ = self.cx.ty.str_;
        self.per_branch_of(h, &|v, ty| match ty == str_ {
            true => v,
            false => text_of(v),
        })
    }

    /// `${h}`: a symbol is refused, where `String` takes one.
    pub(super) fn per_branch_template(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        self.per_branch_string(h, &|v| {
            let span = v.span;
            let kind = E::Template {
                quasis: vec![String::new(); 2],
                exprs: vec![v],
            };
            synth(kind, span)
        })
    }

    /// `h` in a template, or beside a string in a `+` (`sum`).
    pub(super) fn per_branch_implicit_text(
        &mut self,
        h: hir::Expr,
        sum: bool,
    ) -> Result<hir::Expr, hir::Expr> {
        if !sum {
            return self.per_branch_template(h);
        }
        self.per_branch_string(h, &|v| {
            let span = v.span;
            let kind = E::Binary {
                op: ast::BinaryOp::Add,
                lhs: Box::new(synth(E::Lit(ast::Lit::Str(String::new())), span)),
                rhs: Box::new(v),
            };
            synth(kind, span)
        })
    }

    /// `String(h)`.
    pub(super) fn per_branch_text(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        self.per_branch_string(h, &|v| call("String", v))
    }
}

impl FnCx<'_, '_> {
    /// `x || a` as `exp`, in place of the `any` it is: `x` stays what it is and only `a`
    /// converts, checked at run time. `Err(h)`: `h` as it came, not written so.
    pub(super) fn any_branches(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let split = self.split_const(&h);
        let split = split.unwrap_or_else(|| h.clone());
        let used = self.each_branch(
            split,
            &mut |cx, v| cx.try_coerce(v, exp).ok(),
            &mut |_, _| exp,
        );
        used.map_err(|_| h)
    }

    /// `use_of(v)` for the value `v` of `h`, an `any` that remembers a type, in each of its cases
    /// (module docs). `Err(h)`: `h` as it came, when it has none or a case's use doesn't check.
    pub(super) fn per_branch(
        &mut self,
        h: hir::Expr,
        use_of: &dyn Fn(ast::Expr) -> ast::Expr,
    ) -> Result<hir::Expr, hir::Expr> {
        self.per_branch_of(h, &|v, _| use_of(v))
    }

    /// [`Self::per_branch`] of a use that depends on the type of the case's value.
    fn per_branch_of(
        &mut self,
        h: hir::Expr,
        use_of: &dyn Fn(ast::Expr, TyId) -> ast::Expr,
    ) -> Result<hir::Expr, hir::Expr> {
        let remembered = self.cx.ty.any_fallbacks.get(&h.ty).copied();
        let Some((any, t)) = remembered.filter(|_| !self.any_uses.off) else {
            return Err(h);
        };
        let overload = self.cx.ty.overload_first(h.ty).is_some();
        // A use in a use in a use is the `any`'s: each one doubles what is in it.
        if self.any_uses.cases >= 2 {
            return Err(h);
        }
        let whole = h.clone();
        let sample = synth(
            E::Ident(ast::Ident {
                name: "v".into(),
                span: h.span,
            }),
            h.span,
        );
        let sample = use_of(sample, h.ty);
        let all = !plain_use(&sample);
        // What an `any` has not is a method of its value.
        let calls = matches!(
            sample.kind,
            E::Call { .. } | E::Assign { .. } | E::Update { .. }
        );
        let mark = crate::body::recheck::Mark::here(self.cx);
        let before = self.before_use(all);
        let split = self.split_any(h, t, calls);
        self.any_uses.cases += 1;
        let used = self.each_branch(
            split,
            &mut |cx, v| {
                let is_any = cx.is_any(v.ty);
                let tried = crate::body::recheck::Mark::here(cx.cx);
                let before = is_any.then(|| (v.clone(), cx.before_use(all)));
                let rare = std::mem::replace(&mut cx.any_uses.rare, is_any);
                let r = cx.use_value(v, use_of);
                cx.any_uses.rare = rare;
                match before {
                    // What takes no `any` takes the `T` it converts to.
                    Some((v, before)) if tried.own_failed(cx.cx) => {
                        tried.rollback(cx.cx);
                        cx.restore_before(before);
                        let v = cx.coerce(v, t);
                        Some(cx.use_value(v, use_of))
                    }
                    _ if is_any && !all && cx.is_any(r.ty) => Some(cx.rare_result(r)),
                    _ => Some(r),
                }
            },
            // The uses' type, or an `any` that remembers that of the uses that have one.
            &mut |cx, tys| {
                let mut typed = tys.iter().copied().filter(|&t| !cx.is_any(t));
                let first = typed.next();
                let one = first.filter(|&t| typed.all(|u| u == t));
                match one {
                    Some(t) if tys.iter().all(|&u| u == t) => t,
                    Some(t) if overload => cx.any_or_first(any, t),
                    Some(t) => cx.any_or(any, t),
                    None => any,
                }
            },
        );
        self.any_uses.cases -= 1;
        if used.is_err() || mark.own_failed(self.cx) {
            mark.rollback(self.cx);
            self.restore_before(before);
            return Err(whole);
        }
        used
    }

    /// The result `r` of a use of the other case, in a variable that says so.
    fn rare_result(&mut self, r: hir::Expr) -> hir::Expr {
        let (ty, span) = (r.ty, r.span);
        let local = self.new_local("<rare>", ty, false, span, LocalKind::Temp);
        self.any_uses.rare_results.insert(local);
        let init = Some(r);
        let kind = hir::StmtKind::Let { local, init };
        let value = self.mk(H::Local(local, hir::UseMode::Move), ty, span);
        let block = hir::Block {
            stmts: vec![hir::Stmt { kind, span }],
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    fn before_use(&self, all: bool) -> Before {
        match all {
            true => Before::All(Box::new(self.trial_frames())),
            false => Before::Uses(self.any_uses.noted()),
        }
    }

    fn restore_before(&mut self, before: Before) {
        match before {
            Before::All(frames) => self.restore_trial_frames(*frames),
            Before::Uses(noted) => self.any_uses.restore(noted),
        }
    }

    /// `use_of(v)` with `v` a variable holding the value `h`.
    fn use_value(
        &mut self,
        h: hir::Expr,
        use_of: &dyn Fn(ast::Expr, TyId) -> ast::Expr,
    ) -> hir::Expr {
        let (at, ty) = (h.span, h.ty);
        let statement = self.any_uses.statement;
        let used_as = |cx: &mut Self, e: &ast::Expr| match statement {
            true => {
                cx.any_uses.statement = false;
                let used = cx.expr_stmt(e);
                cx.any_uses.statement = true;
                used
            }
            false => cx.expr(e, None, Want::Move),
        };
        // A use in a use names both values.
        let name = format!("<branch {}>", self.any_uses.cases);
        // What a `match` of a `const`'s case binds is read as it is.
        let bound = |l: &hir::LocalId| self.f.kinds[l.0 as usize] == LocalKind::Bind;
        if let Some(l) = shared_local(&h).filter(bound) {
            self.push_scope();
            let scope = self.f.scopes.last_mut().expect("ICE: a scope was pushed");
            scope.names.insert(name.clone(), l);
            let name = ast::Ident { name, span: at };
            let used = used_as(self, &use_of(synth(E::Ident(name), at), ty));
            self.pop_scope();
            if statement {
                return used;
            }
            // The variable itself: a value of its own, not a borrowed place.
            return match self.cx.is_copy(used.ty) {
                true => used,
                false => self.share_if_place(used),
            };
        }
        self.with_temp(&name, h, at, at, |cx, v| {
            used_as(cx, &use_of(v.clone(), ty))
        })
    }

    /// The write `e` as a statement, when it is one by index to an `x || a` or appends one.
    pub(super) fn per_branch_statement(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        match &e.kind {
            E::Assign {
                op: Some(ast::BinaryOp::Add),
                target,
                value,
            } if matches!(target.kind, E::Ident(_)) => {
                self.per_branch_append(target, value, e.span)
            }
            E::Update { .. } | E::Assign { .. } => self.per_branch_expr(e, e.span),
            _ => None,
        }
    }

    /// `s += v` as a statement, with `v` a `const` of an `x || a`: in each of its cases, so that
    /// a string is appended to `s` in place.
    fn per_branch_append(
        &mut self,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let E::Ident(id) = &value.kind else {
            return None;
        };
        let t = self.peek_local_ty(&id.name)?;
        if !self.cx.ty.any_fallbacks.contains_key(&t) || self.any_uses.off {
            return None;
        }
        let v = self.expr(value, None, Want::Borrow);
        self.any_uses.statement = true;
        let used = self.per_branch(v, &|v| {
            let kind = E::Assign {
                op: Some(ast::BinaryOp::Add),
                target: Box::new(target.clone()),
                value: Box::new(v),
            };
            synth(kind, span)
        });
        self.any_uses.statement = false;
        used.ok()
    }

    /// A method call, an index or a write by index on an `x || a`, in each of its cases: `e`,
    /// with the expression that gives the value.
    pub(super) fn per_branch_expr(&mut self, e: &ast::Expr, span: Span) -> Option<hir::Expr> {
        if self.any_uses.off || !self.cx.ty.has_any_fallbacks() {
            return None;
        }
        let object = match &e.kind {
            E::Call {
                callee,
                optional: false,
                ..
            } => match &callee.kind {
                E::Member {
                    object,
                    optional: false,
                    ..
                } => object,
                _ => return None,
            },
            E::Index {
                object,
                optional: false,
                ..
            } => object,
            E::Assign { target, .. } | E::Update { target, .. } => match &target.kind {
                E::Index {
                    object,
                    optional: false,
                    ..
                } => object,
                _ => return None,
            },
            _ => return None,
        };
        // Its type first, from a name or an `||` alone: nothing else is checked twice.
        let t = match &super::switch::cases::strip_parens(object).kind {
            E::Ident(id) => self.peek_local_ty(&id.name)?,
            E::Binary {
                op: ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                ..
            } if plain(object) => {
                let mark = crate::body::recheck::Mark::here(self.cx);
                let before = self.before_use(false);
                let temps = self.call_temps.len();
                let t = self.expr(object, None, Want::Borrow).ty;
                mark.rollback(self.cx);
                self.call_temps.truncate(temps);
                self.restore_before(before);
                t
            }
            E::Binary {
                op: ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                ..
            } => self.trial_type(object)?,
            _ => return None,
        };
        let &(_, t) = self.cx.ty.any_fallbacks.get(&t)?;
        if matches!(e.kind, E::Assign { .. } | E::Update { .. })
            && self.cx.ty.array_elem(t).is_some()
        {
            return None;
        }
        let h = self.expr(object, None, Want::Borrow);
        let h = self.share_if_place(h);
        let place = object.span;
        self.per_branch(h, &|v| {
            let mut e = e.clone();
            e.id = ast::NodeId(u32::MAX);
            e.span = span;
            let object = match &mut e.kind {
                E::Call { callee, .. } => match &mut callee.kind {
                    E::Member { object, .. } => object,
                    _ => return e,
                },
                E::Index { object, .. } => object,
                E::Assign { target, .. } | E::Update { target, .. } => match &mut target.kind {
                    E::Index { object, .. } => object,
                    _ => return e,
                },
                _ => return e,
            };
            **object = v;
            object.span = place;
            e
        })
        .ok()
    }

    /// `h` with the value of each branch, unboxed where it was boxed for the `any`, replaced by
    /// what `f` gives for it, all as the type `join` gives for theirs. `Err(h)`: `h` as it came,
    /// when no branch is boxed, `f` gives nothing for one or reports an error.
    fn each_branch(
        &mut self,
        mut h: hir::Expr,
        f: &mut dyn FnMut(&mut Self, hir::Expr) -> Option<hir::Expr>,
        join: &mut dyn FnMut(&mut Self, &[TyId]) -> TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let mut values = vec![];
        branches(&mut h, &mut values);
        let boxed = values.iter().any(|v| matches!(v.kind, H::ToDyn { .. }));
        if !boxed || values.len() > MOST {
            return Err(h);
        }
        let taken: Vec<hir::Expr> = values.iter().map(|v| (**v).clone()).collect();
        let from = self.cx.diags.len();
        let mut used = Vec::with_capacity(taken.len());
        for v in taken {
            let v = match v.kind {
                H::ToDyn { expr, .. } => *expr,
                kind => {
                    let ty = self.cx.ty.without_fallbacks(v.ty, false);
                    hir::Expr { kind, ty, ..v }
                }
            };
            match f(self, v) {
                Some(u) => used.push(u),
                None => return Err(h),
            }
        }
        let tys: Vec<TyId> = used.iter().map(|u| u.ty).collect();
        let ty = join(self, &tys);
        let used: Vec<hir::Expr> = used.into_iter().map(|u| self.coerce(u, ty)).collect();
        if self.cx.diags.len() > from {
            return Err(h);
        }
        let mut values = vec![];
        branches(&mut h, &mut values);
        for (v, u) in values.into_iter().zip(used) {
            *v = u;
        }
        self.retype(&mut h, ty);
        Ok(h)
    }

    /// The expressions around the values of `h`'s branches, which were of the `any`, as `ty`.
    pub(super) fn retype(&self, h: &mut hir::Expr, ty: TyId) {
        if h.ty == ty || !self.is_any(h.ty) {
            return;
        }
        h.ty = ty;
        match &mut h.kind {
            H::Block(b) => b.value.iter_mut().for_each(|v| self.retype(v, ty)),
            H::If { then, els, .. } => {
                self.retype(then, ty);
                self.retype(els, ty);
            }
            H::Match { arms, .. } => (arms.iter_mut()).for_each(|a| self.retype(&mut a.body, ty)),
            _ => {}
        }
    }
}

/// The values the branches of `h` give, in order; `h` itself when it has none.
pub(super) fn branches<'e>(h: &'e mut hir::Expr, out: &mut Vec<&'e mut hir::Expr>) {
    let taken_apart = match &h.kind {
        H::Block(b) => b.value.is_some(),
        H::If { .. } | H::Match { .. } => true,
        _ => false,
    };
    if !taken_apart {
        return out.push(h);
    }
    match &mut h.kind {
        H::Block(b) => b.value.iter_mut().for_each(|v| branches(v, out)),
        H::If { then, els, .. } => {
            branches(then, out);
            branches(els, out);
        }
        H::Match { arms, .. } => (arms.iter_mut()).for_each(|a| branches(&mut a.body, out)),
        _ => {}
    }
}
