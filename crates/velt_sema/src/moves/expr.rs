//! Expressions in the moves dataflow: place paths, branches, matches, closure captures.

use velt_common::{Diagnostic, Span};

use super::keeps::borrowed_root;
use super::scopes::pat_indices;
use super::state::{join, Flow, Path, UNWRAP, VARIANT};
use super::Moves;
use crate::hir::{Arm, Callee, DefId, Expr, ExprKind, Intrinsic as I, LocalId, PassMode, UseMode};

/// `(local, path)` of a place made of `Local` / `Field` / `UnwrapSome` / `UnwrapVariant`
/// projections.
pub(super) fn place_path(e: &Expr) -> Option<(LocalId, Path)> {
    match &e.kind {
        ExprKind::Local(l, _) => Some((*l, vec![])),
        ExprKind::Field { base, index, .. } => {
            let (l, mut p) = place_path(base)?;
            p.push(*index);
            Some((l, p))
        }
        ExprKind::UnwrapSome(base, _) => {
            let (l, mut p) = place_path(base)?;
            p.push(UNWRAP);
            Some((l, p))
        }
        ExprKind::UnwrapVariant { expr: base, .. } => {
            let (l, mut p) = place_path(base)?;
            p.push(VARIANT);
            Some((l, p))
        }
        // The same object, seen as its subclass.
        ExprKind::Downcast(base) => place_path(base),
        _ => None,
    }
}

/// The path a move of `p` consumes: moving (a part of) a union member moves the union value
/// (lowering drops the rest of the member right away, like a `match` arm's bindings).
fn moved_path(mut p: Path) -> Path {
    if let Some(i) = p.iter().position(|x| *x == VARIANT) {
        p.truncate(i);
    }
    p
}

/// The place an operand moves as a whole (through value-preserving conversions), and its span.
fn moved_place(e: &Expr) -> Option<(LocalId, Path, Span)> {
    match &e.kind {
        ExprKind::WrapSome(x) | ExprKind::Upcast(x) | ExprKind::ToDyn { expr: x, .. } => {
            moved_place(x)
        }
        _ if outer_mode(e) == UseMode::Move => {
            place_path(e).map(|(l, p)| (l, moved_path(p), e.span))
        }
        _ => None,
    }
}

pub(super) fn outer_mode(e: &Expr) -> UseMode {
    match e.kind {
        ExprKind::Local(_, m)
        | ExprKind::Field { mode: m, .. }
        | ExprKind::UnwrapSome(_, m)
        | ExprKind::UnwrapVariant { mode: m, .. } => m,
        ExprKind::Downcast(ref x) => outer_mode(x),
        _ => UseMode::Borrow,
    }
}

impl Moves<'_> {
    /// A use of place `e` as a whole; false if `e` is not rooted at a local.
    fn place(&mut self, e: &Expr, mode: UseMode, st: &mut Flow) -> bool {
        match place_path(e) {
            Some((l, p)) => {
                let p = if mode == UseMode::Move {
                    moved_path(p)
                } else {
                    p
                };
                self.use_path(l, &p, mode, e.span, st, false);
                true
            }
            None => false,
        }
    }

    pub(super) fn expr(&mut self, e: &Expr, st: &mut Flow) {
        // Only a closure that is the whole initializer has a known holder.
        let holder = self
            .holder
            .take()
            .filter(|_| matches!(e.kind, ExprKind::Closure(_)));
        match &e.kind {
            // Constants (a `ConstArray`'s elements are literals: nothing to move).
            ExprKind::Lit(_)
            | ExprKind::ConstArray(_)
            | ExprKind::Global(_)
            | ExprKind::FnRef(..) => {}
            ExprKind::Closure(d) => self.closure(*d, e.span, holder, st),
            ExprKind::Local(..)
            | ExprKind::Field { .. }
            | ExprKind::UnwrapSome(..)
            | ExprKind::UnwrapVariant { .. }
            | ExprKind::Downcast(_) => self.projection(e, st),
            ExprKind::Index { base, index, .. } => {
                if !self.place(base, UseMode::Borrow, st) {
                    self.expr(base, st);
                }
                self.expr(index, st);
                // `xs[f(xs)]`: `xs` is held while the index is evaluated.
                self.kept_base(base, st);
            }
            ExprKind::Unary { expr, .. }
            | ExprKind::Cast(expr)
            | ExprKind::WrapSome(expr)
            | ExprKind::Upcast(expr)
            | ExprKind::ToDyn { expr, .. } => self.expr(expr, st),
            ExprKind::Await(expr) => {
                self.expr(expr, st);
                // An awaited promise may reject.
                self.record_throw(st);
            }
            ExprKind::Throw(expr) => {
                self.expr(expr, st);
                // The handler (and `finally`) of the enclosing `try` start from here too.
                self.record_throw(st);
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs, st);
                self.expr(rhs, st);
                // `s === f(s)`: `s` is read when both sides are evaluated.
                self.kept_borrows(std::slice::from_ref(&**lhs), &[], st);
            }
            ExprKind::Logical { lhs, rhs, .. } => {
                self.expr(lhs, st);
                let skip = st.clone();
                self.expr(rhs, st);
                *st = join(st.take(), skip);
            }
            ExprKind::Assign { place, value } => {
                self.target_object(place, st);
                self.expr(value, st);
                self.assign_place(place, st);
            }
            ExprKind::CompoundAssign { place, value, .. } => {
                self.target_object(place, st);
                self.expr(value, st);
                if let Some((l, _)) = place_path(place) {
                    self.assigned(l, place.span, st);
                }
                if !self.place(place, UseMode::Borrow, st) {
                    self.held_target(place, st);
                }
                self.assigned_operand(place);
            }
            ExprKind::Call { callee, args } => {
                if let Callee::Indirect(c) = callee {
                    self.expr(c, st);
                }
                self.operands(args, st);
                if let Callee::Indirect(c) = callee {
                    self.held_call(c, e.span, st);
                    self.called(c, st);
                }
                if let (Callee::Intrinsic(I::Spawn | I::SpawnHandled), [p, ..]) =
                    (callee, args.as_slice())
                {
                    self.lets_go(p, st);
                }
                // The call may throw: a handler (and `finally`) can start from here.
                self.record_throw(st);
            }
            ExprKind::If { cond, then, els } => {
                self.expr(cond, st);
                Self::count_branches(1, st);
                let mut other = st.clone();
                self.expr(then, st);
                self.expr(els, &mut other);
                *st = join(st.take(), other);
            }
            ExprKind::Block(b) => self.block(b, st),
            ExprKind::AdtLit { fields, spread, .. } => {
                self.operands(fields, st);
                if let Some(s) = spread {
                    self.spread_sources(&s.sources, e.span, st);
                }
            }
            ExprKind::Variant { args: xs, .. } | ExprKind::ArrayLit(xs) | ExprKind::Tuple(xs) => {
                self.operands(xs, st)
            }
            ExprKind::New { args, .. } => {
                self.operands(args, st);
                self.record_throw(st);
            }
            ExprKind::Match { scrutinee, arms } => self.match_arms(scrutinee, arms, st),
        }
        // A `never` member of an object converted from `any` (`{ ...w }` copying it, #3121) is
        // a place with nothing in it, not a divergence: the code after it runs.
        let member = matches!(e.kind, ExprKind::Field { .. });
        if e.ty == self.never && !member {
            // Diverging (`panic`, a function that always throws): a throw point.
            self.record_throw(st);
            *st = None;
        }
    }

    /// Operands of one call / construction, evaluated left to right. A place moved as a whole
    /// operand is moved when the call happens, after every operand is evaluated (two-phase),
    /// so `m.set(k, m.get(k) + 1)` and `P { a: s, n: s.length }` may still read it. Lowering has
    /// taken it by then, so to a `catch` that a later operand throws to, it is moved
    /// ([`tries`](super::tries), #5762).
    fn operands(&mut self, xs: &[Expr], st: &mut Flow) {
        let mut deferred = vec![];
        let taken = self.taken.len();
        for (i, x) in xs.iter().enumerate() {
            match moved_place(x) {
                Some((l, path, span)) => {
                    self.use_path(l, &path, UseMode::Borrow, span, st, false);
                    self.taken.push((self.tries.len(), l, path.clone(), span));
                    deferred.push((i, l, path, span));
                }
                None => self.expr(x, st),
            }
        }
        self.taken.truncate(taken);
        for (_, l, path, span) in &deferred {
            self.use_path(*l, path, UseMode::Move, *span, st, false);
        }
        let moved: Vec<_> = deferred.iter().map(|(i, _, _, span)| (*i, *span)).collect();
        self.kept_borrows(xs, &moved, st);
    }

    /// A spread literal reads the key order of its `sources` once its fields are made, also of
    /// one whose every field a later key replaces (`{ ...o, a, b }`): no field value reads that
    /// one. Fields moved out of a source are no matter, the object is still there.
    fn spread_sources(&mut self, sources: &[LocalId], span: Span, st: &mut Flow) {
        for l in sources {
            if (st.as_ref()).is_some_and(|s| s.is_moved(l.0 as usize)) {
                self.use_path(*l, &[], UseMode::Borrow, span, st, false);
            }
        }
    }

    /// A read of a place (a projection of a local, or of a temporary).
    fn projection(&mut self, e: &Expr, st: &mut Flow) {
        if self.place(e, outer_mode(e), st) {
            return;
        }
        if let ExprKind::Field { base, .. }
        | ExprKind::UnwrapSome(base, _)
        | ExprKind::UnwrapVariant { expr: base, .. }
        | ExprKind::Downcast(base) = &e.kind
        {
            self.expr(base, st);
        }
    }

    fn count_branches(copies: usize, st: &Flow) {
        let entries = st.as_ref().map_or(0, |s| s.entries());
        crate::check_work::add_move_branch_state((copies * entries) as u64);
    }

    fn match_arms(&mut self, scrutinee: &Expr, arms: &[Arm], st: &mut Flow) {
        self.expr(scrutinee, st);
        Self::count_branches(arms.len(), st);
        let start = st.take();
        let mut out = None;
        for arm in arms {
            let mut s = start.clone();
            Self::init_pat(&arm.pat, &mut s);
            self.scope(pat_indices(&arm.pat), &mut s, |m, s| {
                if let Some(g) = &arm.guard {
                    m.expr(g, s);
                }
                m.expr(&arm.body, s);
            });
            out = join(out, s);
        }
        *st = out;
    }

    /// The object an assignment to `place` writes into is the one its variable holds before the
    /// value runs, which may give the variable another (`t.n = (t = u).n`). A target in a value
    /// some code gives (`g(t).n`, `(t as any).n`, `xs[i]`) is evaluated here, before the value:
    /// what it moves is moved when the value reads the variable (`g(t).n = (t = t).n`).
    fn target_object(&mut self, place: &Expr, st: &mut Flow) {
        match place_path(place) {
            Some((_, p)) if p.is_empty() => {}
            Some((l, p)) => {
                self.use_path(l, &p[..p.len() - 1], UseMode::Borrow, place.span, st, false);
            }
            None => self.expr(place, st),
        }
    }

    /// The place a target in no place path lies in (the `xs` of `xs[i]`) is written once the value
    /// is there: it must not be moved by then.
    fn held_target(&mut self, place: &Expr, st: &mut Flow) {
        if let Some(k) = borrowed_root(place) {
            self.use_path(k.local, &k.path, UseMode::Borrow, k.span, st, false);
        }
    }

    /// `place` is assigned while operands of calls around it are taken already: one that took the
    /// variable's only reference shares it instead, since the value the variable gets may be the
    /// one it had (`new N(p, (p = p).s)`), and both let go of theirs.
    fn assigned_operand(&mut self, place: &Expr) {
        let Some((l, _)) = place_path(place).filter(|(_, p)| p.is_empty() && self.report) else {
            return;
        };
        for (_, _, _, span) in self.taken.iter().filter(|t| t.1 == l) {
            if self.soft.contains(span) {
                self.reused.insert((*span, l));
            }
        }
    }

    /// Writing a place re-initializes it (a field of a wholly moved value is an error).
    fn assign_place(&mut self, place: &Expr, st: &mut Flow) {
        if let Some((l, _)) = place_path(place) {
            self.assigned(l, place.span, st);
        }
        match place_path(place) {
            Some((l, p)) if p.is_empty() => {
                // It is written where it is.
                if let Some(s) = st.as_ref().filter(|_| self.boxed.contains(&l)) {
                    self.cell_used(l, s);
                }
                Self::init_local(l, st)
            }
            Some((l, p)) => {
                self.use_path(l, &p[..p.len() - 1], UseMode::Borrow, place.span, st, false);
                if let Some(s) = st {
                    s.reinit(l.0 as usize, &p);
                }
            }
            None => self.held_target(place, st),
        }
        self.assigned_operand(place);
    }

    /// A call through `callee`, a local holding a non-escaping closure, uses the variables the
    /// closure borrows (a variable moved before the call is used again there).
    fn held_call(&mut self, callee: &Expr, span: Span, st: &mut Flow) {
        let ExprKind::Local(l, _) = callee.kind else {
            return;
        };
        let Some(caps) = self.held.get(&l).and_then(|d| self.captures.get(d)) else {
            return;
        };
        for c in caps.clone() {
            if !matches!(c.mode, PassMode::Borrow | PassMode::BorrowMut) {
                continue;
            }
            if c.mode == PassMode::BorrowMut {
                self.assigned(c.outer, span, st);
            }
            self.capturing = true;
            self.use_path(c.outer, &[], UseMode::Borrow, span, st, false);
            self.capturing = false;
        }
    }

    /// Creating a closure uses its captures: by-value captures move the variable (softly for
    /// shared values: a variable used again is shared with the closure instead).
    fn closure(&mut self, d: DefId, span: Span, holder: Option<LocalId>, st: &mut Flow) {
        let Some(caps) = self.captures.get(&d) else {
            self.unlisted = Some(d);
            return;
        };
        let escaping = self.escaping.contains(&d);
        let kept =
            |c: &crate::hir::Capture| self.kept.get(&d).is_some_and(|k| k.contains(&c.outer));
        let writes =
            |c: &crate::hir::Capture| self.writers.get(&d).is_some_and(|w| w.contains(&c.outer));
        for c in caps.clone() {
            let i = c.outer.0 as usize;
            // A second escaping closure capturing a variable that one of them assigns.
            if escaping && matches!(c.mode, PassMode::Owned | PassMode::Copy) && self.boxable[i] {
                let prev = st.as_ref().and_then(|s| s.captured(i));
                if prev.is_some_and(|p| p.writes || writes(&c)) {
                    self.boxed.insert(c.outer);
                }
            }
            // Each generator of a generator closure, and each call of a local async closure,
            // has its own state: a variable it assigns lives in a cell so that the closure's
            // generators (or calls) and this function see one value.
            let by_value = matches!(c.mode, PassMode::Owned | PassMode::Copy);
            // A variable this closure captured, assigned by an escaping closure created here
            // (#904): the assignment must reach the variable itself, which every call of this
            // closure and the function that declared it see, so it lives in a cell all the way up
            // (`crate::ownership::cells`).
            if escaping && by_value && writes(&c) && self.own_captures.contains(&c.outer) {
                self.nested_writes(c.outer, span);
            }
            if let (true, true, Some(&generator)) = (escaping, by_value, self.generators.get(&d)) {
                if writes(&c) {
                    self.generator_writes(c.outer, span, generator);
                }
            }
            let soft_share = self.soft.contains(&span) && self.shared[c.outer.0 as usize];
            let (mode, by_closure) = match c.mode {
                // An arrow may hold the `any` of a number (`body/expr/kept_pairs.rs`): the number
                // stays.
                PassMode::Owned if self.copy[i] && !writes(&c) => (UseMode::Copy, false),
                PassMode::Owned => (UseMode::Move, !soft_share),
                PassMode::Copy => (UseMode::Copy, false),
                PassMode::Borrow | PassMode::BorrowMut => (UseMode::Borrow, false),
            };
            if c.mode == PassMode::BorrowMut {
                self.assigned(c.outer, span, st);
            }
            if self.late[i] && by_value {
                // A `const` (or its flag) captured while its initializer runs, by a closure
                // created in a closure that captured it: the cell is shared on down.
                self.late_capture(c.outer, span);
            }
            self.capturing = true;
            self.use_path(c.outer, &[], mode, span, st, by_closure);
            self.capturing = false;
            if escaping && matches!(c.mode, PassMode::Owned | PassMode::Copy) {
                let w = writes(&c);
                // Kept by a closure this one makes: the hold outlives `holder` (a callback in a
                // block's `const` that stores one, #2807). Assigned by this closure: it may have
                // run before `holder` leaves its block, and what it wrote is read after (#2833).
                let holder = holder.filter(|_| !kept(&c) && !w);
                if let Some(s) = st {
                    s.capture(i, span, holder.map(|h| h.0 as usize), w);
                }
            }
            // A closure that doesn't escape, but makes one that keeps this variable by value (an
            // executor storing a callback, #2807): the variable is held as by an escaping closure,
            // and by no local.
            if !escaping && kept(&c) {
                if let Some(s) = st {
                    s.capture(i, span, None, false);
                }
            }
        }
    }

    /// A closure captures `l`, a `const` it is part of the initializer of
    /// (`body::late_consts`): the variable lives in a cell, or, when it cannot, that is an
    /// error.
    pub(super) fn late_capture(&mut self, l: LocalId, span: Span) {
        let i = l.0 as usize;
        if self.boxable[i] {
            self.boxed.insert(l);
            return;
        }
        let name = &self.locals[i].name;
        // Once per constant: not for its hidden flag (`<ready x>`), nor again at the assignment.
        if !self.report || name.starts_with('<') || !self.late_reported.insert(l) {
            return;
        }
        let why = if self.threaded[i] {
            format!("a closure that may run on another thread (a timer callback, a spawned closure) keeps its own copy of `{name}`, made before `{name}` is assigned")
        } else if self.promise[i] {
            format!("`{name}` holds a promise, which cannot be shared")
        } else {
            format!("a value of the type of `{name}` cannot be shared with the closure")
        };
        self.errors.push(
            Diagnostic::error(
                format!(
                    "`{name}` is used by a closure in its own initializer, which cannot share it"
                ),
                span,
            )
            .with_note(why)
            .with_note("this is not supported yet (#1292)"),
        );
    }
}
