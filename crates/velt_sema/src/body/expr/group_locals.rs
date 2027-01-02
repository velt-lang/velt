//! Variables that hold a group of a regular expression's match (#6506): `const mo = m[3]`.
//!
//! `m[3]` is a `string`, as TypeScript types it, and `""` where the group took no part. An `s[i]` is
//! never `""` inside its string, so there `""` itself says that it is missing (`str_index.rs`); a
//! group may match nothing, so it can't. A variable without a written type keeps beside it, in a
//! hidden `boolean`, whether the group is missing:
//!
//! ```text
//! const mo = m[3];   →  const #t = <the group, or undefined>;
//!                       const #missing = #t === undefined;
//!                       const mo = #missing ? "" : #t;
//! ```
//!
//! Where `undefined` is told from a text (`mo ?? d`, `mo === undefined`, printed, given to a parameter
//! with a default), the test is that variable (`FnCx::missing_test`). Everywhere else `mo` is the
//! `string` it was: a program that reads it as one costs and does what it did.
//!
//! An assignment to the variable sets the other too, also one in a closure. A variable declared with
//! another text has none until the check meets an assignment of a group to it (`let mo = ""; mo = m[3];`):
//! then the body is checked again with one (`literal_locals::LateGroups`). A body without such an assignment
//! is compiled as if there were no groups. What a group is written to where a type is written holds `""`:
//! `const mo: string = m[3]`, a parameter, a field of a class.
//!
//! A value of an object or array literal whose type isn't given (`{ mo: m[3] }`, `[m[1], m[3]]`) is a
//! `string | undefined` instead ([`FnCx::group_in_literal`]), as is a `let mo;` that is assigned one:
//! a program that needs a text there has an error then, and is checked again with the `string`
//! (`kept_literals`), so it compiles as before.
//!
//! An array literal that a pattern takes apart at once (`const [a] = [m[1]]`) is no array but a hidden
//! variable for each element (`literal_patterns.rs`), which keeps one too.
//!
//! None of this is made for a group that can't be missing (`group_misses.rs`).

use std::rc::Rc;

use velt_common::Span;
use velt_syntax::ast;

use crate::body::literal_patterns::{is_pattern_temp, ASSIGNED_LATER};
use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, LocalId, TyId, UseMode};

/// The hidden variable that says whether another's group is missing.
#[derive(Clone)]
pub(crate) struct Flag {
    /// Its name, by which a closure captures it.
    name: Rc<str>,
    /// The variable itself, in the function that declares it: a value may be read again after the
    /// block it is declared in (`m[3] || m[2] || d`), where the name says nothing.
    local: Option<LocalId>,
}

impl FnCx<'_, '_> {
    /// Is a value `h` may give a group of a match, read here or held by a variable?
    pub(super) fn holds_group(&self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Local(l, _) => self.f.group_flags.contains_key(l),
            H::Call { .. } => self.is_group_read(h),
            H::If { then, els, .. } => self.holds_group(then) || self.holds_group(els),
            H::Block(b) => b.value.as_ref().is_some_and(|v| self.holds_group(v)),
            _ => false,
        }
    }

    /// The test for a missing `h`, a group read here or held by a variable, and `h` itself once it is
    /// not (`missing_test`).
    pub(super) fn group_test(
        &mut self,
        h: hir::Expr,
    ) -> Result<(Vec<hir::Stmt>, hir::Expr, hir::Expr), hir::Expr> {
        let (span, b) = (h.span, self.cx.ty.bool_);
        if let H::Local(l, _) = &h.kind {
            let Some(flag) = self.f.group_flags.get(l).cloned() else {
                return Err(h);
            };
            let Some(flag) = self.flag_local(&flag, span) else {
                return Err(h);
            };
            let test = self.mk(H::Local(flag, UseMode::Copy), b, span);
            return Ok((vec![], test, h));
        }
        let option = self.match_group_as(h, "indexOrUndefined")?;
        let mut stmts = vec![];
        let (test, value) = self.option_parts(option, &mut stmts);
        Ok((stmts, test, value))
    }

    /// The variable `flag` is here: this function's own, or captured.
    fn flag_local(&mut self, flag: &Flag, span: Span) -> Option<LocalId> {
        match flag.local {
            Some(l) => Some(l),
            None => self.lookup_local(&flag.name, span),
        }
    }

    /// Whether the `string | undefined` `h` is missing, and its text where it is not.
    fn option_parts(&mut self, h: hir::Expr, stmts: &mut Vec<hir::Stmt>) -> (hir::Expr, hir::Expr) {
        let (ty, span, b) = (h.ty, h.span, self.cx.ty.bool_);
        let name = format!("#unit{}", self.f.locals.len());
        let l = self.bind_temp(&name, h, stmts);
        let mut read = self.read_temp(l, ty, span);
        set_place_mode(&mut read, UseMode::Borrow);
        let test = self.intrinsic(hir::Intrinsic::IsNullish, vec![read], b, span);
        let mut held = self.read_temp(l, ty, span);
        set_place_mode(&mut held, UseMode::Borrow);
        let str_ = self.cx.ty.str_;
        let value = self.mk(H::UnwrapSome(Box::new(held), UseMode::Move), str_, span);
        (test, value)
    }

    /// `l === r` (`!==` with `not`) of two that may be missing, one of them a group: their texts are the
    /// same, and both are missing or neither is.
    pub(super) fn groups_equal(
        &mut self,
        l: hir::Expr,
        mut r: hir::Expr,
        not: bool,
        span: Span,
    ) -> hir::Expr {
        let b = self.cx.ty.bool_;
        let mut stmts = vec![];
        let changes = matches!(l.kind, H::Local(x, _)
            if super::hand_back::assigns(std::slice::from_mut(&mut r), x));
        let (mut l_missing, mut l) = self.group_and_text(l, &mut stmts);
        if changes {
            // `mo === (mo = x)`: what it held before.
            let str_ = self.cx.ty.str_;
            let text = self.share_if_place(l);
            let name = format!("#was{}", self.f.locals.len());
            let text = self.bind_temp(&name, text, &mut stmts);
            l = self.read_temp(text, str_, span);
            let name = format!("#was{}", self.f.locals.len());
            let missing = self.bind_temp(&name, l_missing, &mut stmts);
            l_missing = self.read_temp(missing, b, span);
        }
        let (r_missing, mut r) = self.group_and_text(r, &mut stmts);
        for h in [&mut l, &mut r] {
            set_place_mode(h, UseMode::Borrow);
        }
        let texts = self.eq(l, r, b);
        let both = self.eq(l_missing, r_missing, b);
        let no = self.bool_lit(false, span);
        let e = self.if_shown(texts, both, no);
        let e = self.negated(e, not, span);
        self.with_temps_value(stmts, e)
    }

    /// `s ?? rhs` where `s` holds a group, and `rhs` is a text: a choice of the two, whose own value
    /// may be missing (`mo ?? m[2]`). `Err(s)` for anything else.
    pub(super) fn group_or(
        &mut self,
        s: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if s.ty != self.cx.ty.str_ || !self.holds_group(&s) {
            return Err(s);
        }
        self.keeping_defaults(|this| {
            if this.default_type(rhs) != Some(this.cx.ty.str_) {
                return Err(s);
            }
            let mut stmts = vec![];
            let (test, value) = this.group_and_text(s, &mut stmts);
            let value = this.share_if_place(value);
            let other = this.expr(rhs, None, crate::body::Want::Move);
            let e = this.if_shown(test, other, value);
            Ok(hir::Expr {
                span,
                ..this.with_temps_value(stmts, e)
            })
        })
    }

    /// `f`, which checks a `??`: a right side in it is tried once (`default_type`).
    pub(super) fn keeping_defaults<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let outermost = self.index_reads.defaults.is_none();
        self.index_reads.defaults.get_or_insert_default();
        let r = f(self);
        if outermost {
            self.index_reads.defaults = None;
        }
        r
    }

    /// The type of `rhs`, the right side of a `??`. Tried once while the outermost `??` is checked:
    /// each level of `a ?? (b ?? (c ?? d))` would try all below it twice.
    fn default_type(&mut self, rhs: &ast::Expr) -> Option<TyId> {
        let known = self.index_reads.defaults.as_ref();
        if let Some(&ty) = known.and_then(|t| t.get(&rhs.span)) {
            return ty;
        }
        let ty = self.trial_type(rhs);
        if let Some(defaults) = &mut self.index_reads.defaults {
            defaults.insert(rhs.span, ty);
        }
        ty
    }

    /// The type of `m[1] ?? rhs` where `rhs` is `mo ?? d` of a variable that holds a group, and `d`
    /// may be missing: the variable is a `string`, the default is not.
    pub(super) fn group_default(&mut self, rhs: &ast::Expr) -> Option<TyId> {
        let ast::ExprKind::Binary {
            op: ast::BinaryOp::Nullish,
            lhs,
            ..
        } = &super::object_builtins::strip_parens(rhs).kind
        else {
            return None;
        };
        let ast::ExprKind::Ident(name) = &super::object_builtins::strip_parens(lhs).kind else {
            return None;
        };
        let mut scopes = self.f.scopes.iter().rev();
        let local = scopes.find_map(|s| s.names.get(name.name.as_str()).copied())?;
        if !self.f.group_flags.contains_key(&local) {
            return None;
        }
        let ty = self.default_type(rhs)?;
        (self.present_payload(ty) == Some(self.cx.ty.str_)).then_some(ty)
    }

    /// Whether `h`, which holds a group ([`holds_group`](Self::holds_group)), is missing, and its text,
    /// `""` then.
    fn group_and_text(
        &mut self,
        h: hir::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> (hir::Expr, hir::Expr) {
        if matches!(h.kind, H::Local(..)) {
            // Its text is `""` already where it is missing.
            if let Ok((_, test, value)) = self.group_test(h.clone()) {
                return (test, value);
            }
        }
        let span = h.span;
        let option = self.missing_option(h);
        let (test, value) = self.option_parts(option, stmts);
        let none = self.str_lit("", span);
        let value = self.if_shown(test.clone(), none, value);
        (test, value)
    }

    /// `init`, the value of the variable `local` declared as `v`: where it holds a group and the
    /// declaration has no type, its text, after the variable that says whether it is missing.
    pub(in crate::body) fn group_local(
        &mut self,
        local: LocalId,
        v: &ast::VarDecl,
        init: hir::Expr,
        out: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        self.f.group_flags.remove(&local);
        let (ast::PatternKind::Ident(name), None) = (&v.pattern.kind, &v.ty) else {
            return init;
        };
        let hidden = name.name.starts_with(['#', '<']);
        let plain = matches!(v.kind, ast::VarKind::Const | ast::VarKind::Let)
            && self.f.locals[local.0 as usize].ty == self.cx.ty.str_
            && !self.cx.modules[self.module].is_std
            && (!hidden || is_pattern_temp(&name.name));
        if !plain {
            return init;
        }
        // One that is assigned later may be missing then (`let x = m[1]; x = m[3];`).
        let is_let = v.kind == ast::VarKind::Let;
        let later = is_let && self.assigned_later(&name.name);
        let may_be = later || name.name.starts_with(ASSIGNED_LATER);
        let holds = self.holds_group(&init) || may_be && self.is_any_group_read(&init);
        let by_closure = is_let && self.f.closure_assigned.contains_key(&name.name);
        // Declared with something else, and assigned a group further down or by a closure.
        let decl = self.f.locals[local.0 as usize].span;
        let decided = self.literal.decided.is_late_group(decl);
        self.group_passed(decl, &init);
        if !decided && !hidden && (later || by_closure) {
            let late = self.literal.late_groups.get_or_insert_default();
            match holds {
                // It has one below, unless a closure assigns it.
                true => by_closure && late.found.insert(decl),
                false => late.candidates.insert(decl),
            };
        }
        if !decided && (!holds || by_closure) {
            return init;
        }
        let kind = match later || by_closure {
            true => LocalKind::Let,
            false => LocalKind::Const,
        };
        self.flagged(local, init, (kind, name.span), out)
    }

    /// `init`, the value of the compiler's variable `local`: as for one of the program's.
    pub(super) fn group_temp(
        &mut self,
        local: LocalId,
        init: hir::Expr,
        out: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        self.f.group_flags.remove(&local);
        if init.ty != self.cx.ty.str_ || !self.holds_group(&init) {
            return init;
        }
        let at = init.span;
        self.flagged(local, init, (LocalKind::Const, at), out)
    }

    /// The text of `init`, after the variable that says for `local` whether it is missing.
    fn flagged(
        &mut self,
        local: LocalId,
        init: hir::Expr,
        (kind, at): (LocalKind, Span),
        out: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        let span = init.span;
        let mut stmts = vec![];
        let (test, value) = match self.holds_group(&init) || self.maybe_missing(&init) {
            true => self.group_and_text(init, &mut stmts),
            false => (self.bool_lit(false, span), init),
        };
        out.append(&mut stmts);
        let flag: Rc<str> = format!("#missing{}_{}", at.lo, local.0).into();
        let id = ast::Ident {
            name: flag.to_string(),
            span: at,
        };
        let l = self.declare_local(&id, self.cx.ty.bool_, kind);
        out.push(hir::Stmt {
            kind: hir::StmtKind::Let {
                local: l,
                init: Some(test),
            },
            span,
        });
        let flag = Flag {
            name: flag,
            local: Some(l),
        };
        self.f.group_flags.insert(local, flag);
        self.index_reads.groups = true;
        value
    }

    /// `h`, a value in an object or array literal whose own type is not given: a `string | undefined`
    /// where it is a group that may be missing, unless the program needs a text there: its errors ask
    /// for that (`kept_literals`), and it is checked again with `""`.
    pub(in crate::body) fn group_in_literal(&mut self, h: hir::Expr) -> hir::Expr {
        if h.ty != self.cx.ty.str_
            || !self.holds_group(&h)
            || !self.cx.objects.kept_literals.group_kept(h.span)
        {
            return h;
        }
        self.missing_option(h)
    }

    /// Does the function assign a variable `name` after its declaration?
    fn assigned_later(&self, name: &str) -> bool {
        self.f.assign_ends.contains_key(name)
    }

    /// The value `v` assigned to the variable `local` that has a flag, which is set first (by the
    /// statements).
    pub(super) fn group_assign(
        &mut self,
        local: LocalId,
        v: hir::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        if v.ty != self.cx.ty.str_ {
            return v;
        }
        if self.literal.decided.has_late_groups() {
            self.group_passed(self.decl_span(local), &v);
        }
        if !self.f.group_flags.contains_key(&local) {
            if self.holds_group(&v) {
                let decl = self.decl_span(local);
                if let Some(late) = &mut self.literal.late_groups {
                    if late.candidates.contains(&decl) {
                        late.found.insert(decl);
                    }
                }
            }
            return v;
        }
        let span = v.span;
        let (test, value) = match self.maybe_missing(&v) {
            true => self.group_and_text(v, stmts),
            false => (self.bool_lit(false, span), v),
        };
        // `mo = mo ?? "x"`: the value is there before the flag changes.
        let name = format!("#unit{}", self.f.locals.len());
        let str_ = self.cx.ty.str_;
        let held = self.bind_temp(&name, value, stmts);
        let set = self.group_flag_set(local, test, span);
        stmts.extend(set);
        self.read_temp(held, str_, span)
    }

    /// `v` goes to the variable declared at `to`: notes the variables whose text it may be, in a body where
    /// some are known to hold a group later (`literal_locals::LateGroups`).
    fn group_passed(&mut self, to: Span, v: &hir::Expr) {
        if !self.literal.decided.has_late_groups() {
            return;
        }
        match &v.kind {
            H::Local(l, _) => {
                let from = self.decl_span(*l);
                let late = self.literal.late_groups.get_or_insert_default();
                late.passed.push((from, to));
            }
            H::If { then, els, .. } => {
                self.group_passed(to, then);
                self.group_passed(to, els);
            }
            H::Block(b) => {
                if let Some(v) = &b.value {
                    self.group_passed(to, v);
                }
            }
            _ => {}
        }
    }

    /// `#missing = value;` for the variable `local`, if it has a flag.
    pub(super) fn group_flag_set(
        &mut self,
        local: LocalId,
        value: hir::Expr,
        span: Span,
    ) -> Option<hir::Stmt> {
        let flag = self.f.group_flags.get(&local).cloned()?;
        let flag = self.flag_local(&flag, span)?;
        let (b, unit) = (self.cx.ty.bool_, self.cx.ty.unit);
        let set = H::Assign {
            place: Box::new(self.mk(H::Local(flag, UseMode::Borrow), b, span)),
            value: Box::new(value),
        };
        Some(hir::Stmt {
            kind: hir::StmtKind::Expr(self.mk(set, unit, span)),
            span,
        })
    }
}

impl crate::body::Frame {
    /// May the `string` variable `l` be `undefined` in JavaScript: does it hold a group, or an `s[i]`?
    /// Then `typeof l === "string"` may fail.
    pub(crate) fn may_be_undefined(&self, l: LocalId) -> bool {
        self.group_flags.contains_key(&l) || self.index_reads.contains_key(&l)
    }

    /// The flag of the variable `l`, for a closure that captures it, and the flag with it: an assignment sets
    /// both, whenever the closure runs.
    pub(crate) fn captured_group_flag(&self, l: LocalId) -> Option<Flag> {
        let flag = self.group_flags.get(&l)?;
        Some(Flag {
            name: flag.name.clone(),
            local: None,
        })
    }
}
