//! `await this.q` where a test found a promise in `q` and something that ran since may have set
//! `q` to `null` or `undefined` (#6601). TypeScript goes on with what the test left; JavaScript
//! awaits what is there now, and awaiting a nothing takes one step and gives that nothing. So
//! does Velt, and it stops with a `TypeError` only where the value is needed (`(await this.q).n`,
//! where JavaScript throws one). The rule is the one other reads of a tested place follow
//! (`checked_copies`): a value that is dropped, printed, tested or stored where a nothing fits is
//! taken as it is, and `const r = await this.q` is a checked copy.
//!
//! Where nothing ran between the test and the `await`, the place still holds what the test saw,
//! and the `await` is the ordinary one.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;
use velt_syntax::{ast, visit};

use crate::body::frame::Frame;
use crate::body::narrow::Fact;
use crate::body::switch::cases::source_text;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, LocalId, Nothing, PatKind as P, TyId, UseMode};

/// Which tested places may have changed since their test: how much code that can change one was
/// checked so far, and where each place was tested.
#[derive(Clone, Default)]
pub(crate) struct Tested {
    /// The calls, assignments and `await`s checked so far.
    effects: u32,
    /// `effects`, and how many loops were open, when a place was last tested or assigned.
    at: FxHashMap<LocalId, (u32, usize)>,
    /// Places that may have changed in a branch whose facts hold after it.
    stale: FxHashSet<LocalId>,
    /// The `await`, or the tested place, that an untyped `const` or `let` is initialized with, and
    /// whether it gave a value that may be a nothing.
    copy: Option<(Span, bool)>,
    /// The variables that hold such a value, and copies of them.
    copies: FxHashSet<LocalId>,
    /// The names [`FnCx::loses_facts`] is true for, once asked.
    losing: Option<FxHashSet<String>>,
    /// The names whose value goes on through another expression (`tested_uses`), once asked.
    pub(super) goes_on: Option<FxHashSet<String>>,
}

/// Finds the names a body assigns, those it assigns by a pattern, and those its closures use.
#[derive(Default)]
struct Losing {
    assigned: FxHashSet<String>,
    lost: FxHashSet<String>,
    captured: FxHashSet<String>,
    /// Where the closures seen so far end.
    closures_to: u32,
}

/// The names in the pattern that assignment target `t` is.
fn pattern_names(t: &ast::Expr, out: &mut FxHashSet<String>) {
    struct Names<'o>(&'o mut FxHashSet<String>);
    impl<'a> visit::Visit<'a> for Names<'_> {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::Ident(i) => _ = self.0.insert(i.name.clone()),
                ast::ExprKind::Object(props) => {
                    for p in props {
                        if let ast::ObjectProp::Shorthand(i) = p {
                            self.0.insert(i.name.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    visit::walk_expr(t, &mut Names(out));
}

impl<'a> visit::Visit<'a> for Losing {
    fn function(&mut self, _: &'a ast::FnSig, body: &'a ast::Block) {
        self.closures_to = self.closures_to.max(body.span.hi);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::ExprKind as E;
        match &e.kind {
            E::Arrow { .. } | E::Function(_) => {
                self.closures_to = self.closures_to.max(e.span.hi);
            }
            E::Ident(i) if e.span.lo < self.closures_to => {
                self.captured.insert(i.name.clone());
            }
            E::Object(props) if e.span.lo < self.closures_to => {
                for p in props {
                    if let ast::ObjectProp::Shorthand(i) = p {
                        self.captured.insert(i.name.clone());
                    }
                }
            }
            E::Assign { target, .. } | E::Update { target, .. } => match &target.kind {
                E::Ident(i) => _ = self.assigned.insert(i.name.clone()),
                E::Array(_) | E::Object(_) => pattern_names(target, &mut self.lost),
                _ => {}
            },
            _ => {}
        }
    }
}

/// Finds code that may change a tested place.
struct Effects(bool);

impl<'a> visit::Visit<'a> for Effects {
    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::ExprKind as E;
        self.0 |= matches!(
            e.kind,
            E::Call { .. }
                | E::New { .. }
                | E::Assign { .. }
                | E::Update { .. }
                | E::Await(_)
                | E::Yield { .. }
        );
    }
}

impl FnCx<'_, '_> {
    /// Code that may change a tested place was checked.
    pub(crate) fn note_effect(&mut self) {
        self.f.tested.effects += 1;
    }

    /// `l` was tested or assigned here.
    pub(crate) fn note_tested(&mut self, l: LocalId) {
        let now = (self.f.tested.effects, self.f.loops.len());
        self.f.tested.at.insert(l, now);
    }

    /// What the scope that ends here knows about `l` is passed on to the code after it.
    pub(crate) fn note_passed_on(&mut self, l: LocalId) {
        if self.may_have_changed(l) {
            self.f.tested.stale.insert(l);
        }
        self.note_write_passed_on(l);
    }

    /// `b` runs after the tests that gave `facts` (`this.q && this.clear()`).
    pub(crate) fn note_run_after(&mut self, facts: &[Fact], b: &ast::Expr) {
        if facts.is_empty() || !self.has_breakable_narrowing() {
            return;
        }
        let mut effects = Effects(false);
        visit::walk_expr(b, &mut effects);
        if effects.0 {
            (self.f.tested.stale).extend(facts.iter().map(Fact::local));
        }
    }

    /// [`Self::may_have_changed`], where that is asked at all.
    pub(crate) fn changed_since_test(&self, l: LocalId) -> bool {
        self.has_breakable_narrowing() && self.token_path(l).is_some() && self.may_have_changed(l)
    }

    /// May tested place `l` have changed since its test? Also in a loop the test is outside of,
    /// whose later statements run before its first, and in a closure.
    fn may_have_changed(&self, l: LocalId) -> bool {
        let t = &self.f.tested;
        t.stale.contains(&l) || t.at.get(&l) != Some(&(t.effects, self.f.loops.len()))
    }

    /// The operand `e` of an `await` or of a `return` without parentheses, and without a `!` on
    /// a tested place, when its value is a tested place that may have been cleared since;
    /// `dropped`: nothing uses the result.
    pub(crate) fn cleared_operand<'e>(
        &mut self,
        e: &'e ast::Expr,
        dropped: bool,
    ) -> Option<&'e ast::Expr> {
        if !self.has_breakable_narrowing() {
            return None;
        }
        let mut inner = e;
        while let ast::ExprKind::Paren(x) | ast::ExprKind::NonNull(x) = &inner.kind {
            inner = x;
        }
        self.gives_cleared(inner, dropped).then_some(inner)
    }

    /// Does `e`, or a branch of it, read a tested place that may have been cleared since? Not one
    /// a test left some members of a union in, which is read as those where its value is used.
    fn gives_cleared(&mut self, e: &ast::Expr, dropped: bool) -> bool {
        match &e.kind {
            ast::ExprKind::Paren(x) => self.gives_cleared(x, dropped),
            ast::ExprKind::Cond { then, els, .. } => {
                self.gives_cleared(then, dropped) || self.gives_cleared(els, dropped)
            }
            ast::ExprKind::Binary {
                op: ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                rhs,
                ..
            } => self.gives_cleared(rhs, dropped),
            _ => match self.narrowed_source(e) {
                Some(t) => {
                    self.may_have_changed(t) && (dropped || self.allowed_members(t).is_none())
                }
                None => false,
            },
        }
    }

    /// `await e` of a tested place that may have been cleared since (`cleared_operand`), `h` its
    /// value as it is, a promise (or another value) that may be missing:
    /// `match (h) { p => await p, null => { <step>; null } }`, with a `TypeError` in place of that
    /// `null` where the value is needed.
    pub(super) fn await_cleared(
        &mut self,
        h: hir::Expr,
        e: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let sty = h.ty;
        let (Some(n), Some(inner)) = (self.cx.ty.nothing_of(sty), self.cx.ty.core(sty)) else {
            return self.await_checked(h, span);
        };
        let unit = self.cx.ty.unit;
        let mode = match self.cx.is_copy(inner) {
            true => UseMode::Copy,
            false => UseMode::Move,
        };
        let b = self.new_local("<awaited>", inner, false, span, LocalKind::Bind);
        let bind = self.pat(P::Binding(b, mode), inner, span);
        let pat = self.present_pat(bind, sty, span);
        let read = self.mk(H::Local(b, mode), inner, h.span);
        let value = self.await_checked(read, span);
        let whole = self.type_or_nothing(value.ty, n);
        let as_is = self.raw_read == Some(span) || self.as_is_spans.contains(&span);
        // A promise of a value that may be `undefined` itself has a nothing of its own, which the
        // copy's checks would take for the place's: its value is needed.
        let own = value.ty != unit && self.cx.ty.nothing_of(value.ty).is_some();
        let copy = !own && self.f.tested.copy.is_some_and(|(at, _)| at == span);
        let ret = if self.discard_at == Some(span) {
            unit
        } else if as_is || copy {
            whole
        } else if value.ty == unit || self.needs_payload(span, exp, Want::Move, true, whole) {
            value.ty
        } else {
            whole
        };
        if copy {
            self.f.tested.copy = Some((span, ret != value.ty));
        }
        let mut arms = vec![];
        for n in Nothing::each(n) {
            let gone = match ret == whole || ret == unit {
                true => self.nothing_beside(n, ret, span),
                false => self.cleared_error(e, n, span),
            };
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, sty, span),
                guard: None,
                body: self.after_step(true, gone, span),
            });
        }
        let body = match ret == unit {
            true => self.dropped_value(value),
            false => self.beside_nothing(value, ret),
        };
        arms.push(hir::Arm {
            pat,
            guard: None,
            body,
        });
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        self.mk(kind, ret, span)
    }

    /// `await Promise.all([this.q, p])` (`race`, `any`, `allSettled`) whose result nothing uses: the
    /// elements that may have been cleared since their test are passed as they are. The caller
    /// truncates `as_is_spans`.
    pub(super) fn mark_combined(&mut self, e: &ast::Expr) {
        let ast::ExprKind::Call { callee, args, .. } = &e.kind else {
            return;
        };
        let ast::ExprKind::Member { object, prop, .. } = &callee.kind else {
            return;
        };
        let promise = matches!(&object.kind, ast::ExprKind::Ident(o) if o.name == "Promise");
        let combines = matches!(prop.name.as_str(), "all" | "allSettled" | "any" | "race");
        let [arg] = &args[..] else {
            return;
        };
        let ast::ExprKind::Array(items) = &arg.kind else {
            return;
        };
        if !promise || !combines {
            return;
        }
        let mut cleared = vec![];
        for x in items {
            if self.cleared_operand(x, true).is_some() {
                cleared.push(x);
            }
        }
        if cleared.is_empty() {
            return;
        }
        let mark = self.as_is_spans.len();
        cleared.into_iter().for_each(|x| self.mark_value(x, true));
        // (Then each is read as what its test left, checked, as where the result is used.)
        if !self.nothings_join(items) {
            self.as_is_spans.truncate(mark);
        }
    }

    /// Can what the promises `items` give, each beside the nothings of its place, be values of one
    /// type? Not a value of a type parameter beside `null` and one beside `undefined`: a `T | null`
    /// is no `T | null | undefined` yet (#930).
    fn nothings_join(&mut self, items: &[ast::Expr]) -> bool {
        let (mut all, mut each, mut generic) = (None, vec![], false);
        for x in items {
            let Some(t) = self.trial_type(x) else {
                return false;
            };
            let given = self.cx.ty.core(t).unwrap_or(t);
            let given = self.cx.ty.promise_payload(given).unwrap_or(given);
            generic |= self.cx.has_type_params(given);
            let own = match given == self.cx.ty.unit {
                true => Some(Nothing::Undefined),
                false => self.cx.ty.nothing_of(given),
            };
            let n = [self.cx.ty.nothing_of(t), own].into_iter().flatten();
            let n = n.reduce(Nothing::join);
            all = all.into_iter().chain(n).reduce(Nothing::join);
            each.push(n);
        }
        !generic || all != Some(Nothing::Both) || each.iter().all(|n| *n == all)
    }

    /// The `TypeError` of tested place `e` that holds the nothing `n` where its value is needed.
    fn cleared_error(&mut self, e: &ast::Expr, n: Nothing, span: Span) -> hir::Expr {
        let (name, what) = (source_text(e), n.word());
        let msg =
            format!("TypeError: `{name}` was checked, but it was set to {what} before this await");
        let msg = self.str_lit(&msg, span);
        let never = self.cx.ty.never;
        self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span)
    }

    /// `h` run for its effects, giving nothing.
    pub(crate) fn dropped_value(&mut self, h: hir::Expr) -> hir::Expr {
        let unit = self.cx.ty.unit;
        if h.ty == unit {
            return h;
        }
        let span = h.span;
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Expr(h),
            span,
        };
        let block = super::accessor_rmw::block(vec![stmt], None, span);
        self.mk(H::Block(block), unit, span)
    }

    /// `h`, what an async function returns for a promise that may be missing (`async_returned`),
    /// as its result `ret`: nothing where that is `void`, checked where the value is needed.
    pub(super) fn cleared_return(&mut self, h: hir::Expr, e: &ast::Expr, ret: TyId) -> hir::Expr {
        let span = h.span;
        if ret == self.cx.ty.unit {
            return self.dropped_value(h);
        }
        if self.cx.ty.nothing_of(h.ty).is_none() || self.fits_as_is(h.ty, ret) {
            return self.coerce(h, ret);
        }
        let name = source_text(e);
        let msg = format!("TypeError: `{name}` was checked, but it was cleared before this return");
        let h = self.checked_present(h, &msg, None, false, span);
        self.coerce(h, ret)
    }

    /// The initializer `e` of an untyped variable when it is an `await` of a tested place that
    /// may have been cleared since: its value may be a nothing.
    pub(crate) fn awaited_copy(&mut self, e: &ast::Expr, want: Want) -> Option<hir::Expr> {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        let ast::ExprKind::Await(p) = &inner.kind else {
            return None;
        };
        self.cleared_operand(p, false)?;
        self.f.tested.copy = Some((inner.span, false));
        Some(self.expr(e, None, want))
    }

    /// Would variable `name` of this function lose what is known of it: one that is assigned again
    /// and used in a closure, or assigned by a pattern?
    pub(crate) fn loses_facts(&mut self, name: &str) -> bool {
        // Once for a function and the closures in it.
        let known = |f: &Frame| f.tested.losing.as_ref().map(|l| l.contains(name));
        if let Some(lost) = known(self.outer.first().unwrap_or(&self.f)) {
            return lost;
        }
        let mut found = Losing::default();
        if !self.walk_body(&mut found) {
            return true;
        }
        let mut lost = found.lost;
        lost.extend(found.assigned.intersection(&found.captured).cloned());
        let loses = lost.contains(name);
        self.outer.first_mut().unwrap_or(&mut self.f).tested.losing = Some(lost);
        loses
    }

    /// The initializer at `span` of an untyped variable is a tested place that may have been
    /// cleared since, read as it is (`checked_copies::copy_init`).
    pub(crate) fn note_cleared_copy(&mut self, span: Span) {
        self.f.tested.copy = Some((span, true));
    }

    /// Did `e`, which untyped `local` was just initialized with, give a value beside a nothing
    /// (`awaited_copy`, `note_cleared_copy`)? Noted for that variable, one holding what a `Promise<void>` or a nothing
    /// gives, and a copy of either.
    pub(crate) fn note_awaited_copy(&mut self, local: LocalId, e: &ast::Expr) -> bool {
        let awaited = self.f.tested.copy == Some((e.span, true));
        if awaited || self.is_awaited_copy(e) {
            self.f.tested.copies.insert(local);
        }
        awaited && !self.only_nothing(local)
    }

    /// Can `l` hold only `null` or `undefined`?
    fn only_nothing(&self, l: LocalId) -> bool {
        self.cx.ty.core(self.local_ty(l)) == Some(self.cx.ty.never)
    }

    /// Is `e` a variable holding what the `await` of a `Promise<void>` cleared since its test gave
    /// (`null | undefined`)? A function giving nothing may return it, as TypeScript has it `void`.
    pub(crate) fn is_awaited_nothing(&mut self, e: &ast::Expr) -> bool {
        let l = self.named_local(e);
        l.is_some_and(|l| self.is_awaited_local(l) && self.only_nothing(l))
    }

    /// Is `e` a variable of [`Self::note_awaited_copy`]? It is read as what the test left where no
    /// type is expected (`{ r }`, `[r]`), as the awaited value of a promise that is there is.
    pub(crate) fn is_awaited_copy(&mut self, e: &ast::Expr) -> bool {
        (self.named_local(e)).is_some_and(|l| self.is_awaited_local(l))
    }

    /// Is `h` a read of such a variable, or of its value beside the nothing?
    pub(crate) fn reads_tested_copy(&self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Local(l, _) => self.is_awaited_local(*l),
            H::UnwrapSome(x, _) | H::Downcast(x) => self.reads_tested_copy(x),
            _ => false,
        }
    }

    pub(crate) fn is_awaited_local(&self, l: LocalId) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            if f.tested.copies.contains(&l) {
                return true;
            }
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return false,
            }
        }
        false
    }

    /// The type of the visible local `name` in a `typeof name` type: of a copy of a place that may
    /// have been cleared since its test, what the test left, as TypeScript has it.
    pub(crate) fn queried_local_ty(&mut self, name: &str) -> Option<TyId> {
        let ty = self.peek_local_ty(name)?;
        let (at, l) = self.peek_local(name)?;
        if std::ptr::eq(at, &self.f) && self.f.tested.copies.contains(&l) {
            if let Some(vs) = self.left_members(l) {
                let all = self.cx.union_members(self.cx.ty.core(ty).unwrap_or(ty))?;
                let left: Vec<TyId> = vs.iter().map(|v| all[*v as usize]).collect();
                return Some(match left.as_slice() {
                    [one] => *one,
                    _ => {
                        let span = self.f.locals[l.0 as usize].span;
                        self.cx.union_of(&left, false, span)
                    }
                });
            }
        }
        let (at, mut l) = self.peek_local(name)?;
        // From the frame that has it, through its captures, to the one that declares it.
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        for f in frames.skip_while(|f| !std::ptr::eq(*f, at)) {
            if f.tested.copies.contains(&l) {
                let left = self.cx.ty.core(ty).filter(|c| *c != self.cx.ty.never);
                return Some(left.unwrap_or(ty));
            }
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => break,
            }
        }
        Some(ty)
    }

    /// Is `l` a checked copy (`checked_copies`) of a value that may have changed since a test
    /// before the copy narrowed it to members of its union? An awaited one, and one of a path that
    /// a write narrowed, is only narrowed by tests of its own.
    pub(crate) fn is_unsure_copy(&self, l: LocalId) -> bool {
        self.is_checked_copy(l) && !self.is_awaited_local(l) && !self.is_written_copy(l)
    }

    /// `base`, a variable whose payload is read: with `checked`, as itself seen through a
    /// `Downcast`, whose payload lowering checks as it checks a tested field's
    /// (`narrowed_paths.rs`).
    pub(super) fn checked_base(&self, base: hir::Expr, checked: bool) -> hir::Expr {
        if !checked {
            return base;
        }
        let (ty, span) = (base.ty, base.span);
        self.mk(H::Downcast(Box::new(base)), ty, span)
    }

    /// `return e` in an async body whose result is being inferred, `e` a tested place holding a
    /// `Promise<void>` that may have been cleared since: its value as it is. The function gives
    /// nothing either way.
    pub(crate) fn cleared_void_return(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        if !self.f.is_async || self.f.yield_ty.is_some() {
            return None;
        }
        let x = self.cleared_operand(e, false)?;
        let t = self.trial_type(x)?;
        let p = self.cx.ty.core(t).unwrap_or(t);
        if self.cx.ty.promise_payload(p) != Some(self.cx.ty.unit) {
            return None;
        }
        Some(self.as_is_expr(x, None, Want::Move))
    }
}
