//! Pre-pass over a function body:
//! - decides which droppable locals need a runtime `Bool` drop flag: those whose ownership state
//!   changes (a move, or re-initialization of a local that may be moved/uninitialized) inside a
//!   conditional region — an `if` branch, loop, `&&`/`||` rhs, ternary branch, match arm or
//!   `try` part — nested deeper than the local's declaration. All other state changes happen in
//!   straight-line code of the declaring block, so lowering tracks them statically;
//! - collects pattern bindings that bind by reference (`UseMode::Borrow`/`BorrowMut`): they hold a
//!   pointer to the matched part instead of a copy.

use super::whole::Whole;
use velt_sema::hir::{self, LocalId, PassMode, UseMode};

/// Decides an `if`'s condition when it is fixed per instantiation (see `FlagScan::pick`).
pub(super) type Pick<'a> = dyn FnMut(&hir::Expr) -> Option<bool> + 'a;

pub(super) struct FlagScan<'h, 'p> {
    hir: Whole<'h>,
    /// Which branch lowering takes of an `if` on a condition fixed per instantiation (expr.rs
    /// `const_cond`: `HoldsDynamic`, `stdUsed`, a CPU check): `Some(true)` for the `then`, `None`
    /// for a condition decided when the program runs. Without it both branches count as
    /// conditional regions.
    pick: Option<&'p mut Pick<'p>>,
    /// What the body's `spawn`s let go of (`FnDef::let_go`): moves of these locals, but of those in a
    /// cell, which stay (drops.rs `let_go_now`).
    let_go: Vec<(velt_common::Span, LocalId)>,
    depth: u32,
    decl: Vec<u32>,
    moved: Vec<bool>,
    uninit: Vec<bool>,
    cond_move: Vec<bool>,
    cond_assign: Vec<bool>,
    /// What becomes of the value each local is given (`Scan::fate`).
    fate: Vec<u8>,
    /// A field moved out of the local inside a conditional region.
    cond_part: Vec<bool>,
    /// The local is given another value in a conditional region after a part was moved out of it:
    /// whether that part is there again depends on the way the program took.
    cond_refill: Vec<bool>,
    ref_bindings: Vec<LocalId>,
    assigned: Vec<bool>,
    awaits: bool,
    /// An async generator's `yield` (`Intrinsic::Yield`) seen.
    yields: bool,
}

/// A part of the local is moved out of it.
pub(super) const PARTED: u8 = 1;
/// The local is given another value after its declaration, moved, captured by a closure, or asked
/// for the count of its object (`isUnique`, a `using` cleanup).
pub(super) const GOES: u8 = 2;
/// Reads of the local in a region nested deeper than its declaration (a loop) are checked
/// ([`checked_read`]).
pub(super) const CHECKED: u8 = 4;
/// The body names the local after its declaration, or a closure in it does.
pub(super) const NAMED: u8 = 8;

/// The local that `match (scrutinee) { arms }` reads where it is `null` only by mistake: the arm
/// for the value, then one that panics (checked_place.rs).
pub(super) fn checked_read(scrutinee: &hir::Expr, arms: &[hir::Arm]) -> Option<LocalId> {
    use hir::ExprKind as K;
    let (K::Local(id, UseMode::Borrow), [_, fail]) = (&scrutinee.kind, arms) else {
        return None;
    };
    let panics = matches!(
        fail.body.kind,
        K::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Panic),
            ..
        }
    );
    panics.then_some(*id)
}

/// Result of the pre-pass.
pub(super) struct Scan {
    /// Per HIR local: does it need a drop flag (if it is droppable at all)?
    pub flagged: Vec<bool>,
    pub ref_bindings: Vec<LocalId>,
    /// Per HIR local: are fields moved out of it zeroed in place instead of being tracked
    /// statically (it has a drop flag, a field is moved in a conditional region, or the local is
    /// assigned in one after a field was moved)? See
    /// `LInfo::zero_parts`.
    pub zero_parts: Vec<bool>,
    /// Per HIR local, whether it holds the value it is given to the end of its scope
    /// ([`PARTED`], [`GOES`]), and whether its reads are checked ([`CHECKED`]). See lent_read.rs.
    pub fate: Vec<u8>,
    /// Per HIR local: may it be given another value (`l = …`) after its declaration, also by a
    /// closure that borrows it?
    pub assigned: Vec<bool>,
    /// The body has an `await` (one lowering takes): an async function without one never
    /// suspends (async_fn/context.rs).
    pub awaits: bool,
}

impl<'h, 'p> FlagScan<'h, 'p> {
    /// Of a body with `n` locals.
    fn new(hir: Whole<'h>, pick: Option<&'p mut Pick<'p>>, n: usize) -> Self {
        FlagScan {
            hir,
            pick,
            let_go: vec![],
            depth: 0,
            decl: vec![0; n],
            moved: vec![false; n],
            uninit: vec![false; n],
            cond_move: vec![false; n],
            cond_assign: vec![false; n],
            fate: vec![0; n],
            cond_part: vec![false; n],
            cond_refill: vec![false; n],
            ref_bindings: vec![],
            assigned: vec![false; n],
            awaits: false,
            yields: false,
        }
    }

    /// Per local, [`Scan::flagged`].
    fn flagged(&self) -> Vec<bool> {
        (0..self.decl.len())
            .map(|i| {
                self.cond_move[i] || (self.cond_assign[i] && (self.moved[i] || self.uninit[i]))
            })
            .collect()
    }

    /// Which locals of `e`, an expression checked outside any body whose locals are numbered
    /// below `n`, need a drop flag ([`Scan::flagged`]).
    pub(super) fn flagged_in(hir: Whole<'h>, e: &hir::Expr, n: usize) -> Vec<bool> {
        let mut s = FlagScan::new(hir, None, n);
        s.expr(e);
        s.flagged()
    }

    /// Scans `body`, only the branch lowering takes of an `if` on a condition fixed per
    /// instantiation (`pick`): the code of that branch is straight-line code of its block.
    pub(super) fn run_picking(
        hir: Whole<'h>,
        body: &hir::Body,
        let_go: &[(velt_common::Span, LocalId)],
        pick: Option<&'p mut Pick<'p>>,
    ) -> Scan {
        let n = body.locals.len();
        let mut s = FlagScan::new(hir, pick, n);
        let moves = |x: &&(velt_common::Span, LocalId)| !body.locals[x.1 .0 as usize].boxed;
        s.let_go = let_go.iter().filter(moves).copied().collect();
        s.block(&body.block);
        let flagged = s.flagged();
        let zero_parts = (0..n)
            .map(|i| flagged[i] || s.cond_part[i] || s.cond_refill[i])
            .collect();
        Scan {
            flagged,
            fate: s.fate,
            ref_bindings: s.ref_bindings,
            zero_parts,
            assigned: s.assigned,
            awaits: s.awaits,
        }
    }

    /// The branch lowering takes of an `if` on `cond`, when `cond` is fixed per instantiation:
    /// lowering then lowers neither `cond` nor the other branch (stmt.rs `if_stmt`, expr.rs
    /// `if_expr`).
    fn fixed(&mut self, cond: &hir::Expr) -> Option<bool> {
        self.pick.as_mut().and_then(|pick| pick(cond))
    }

    fn nested(&mut self, f: impl FnOnce(&mut Self)) {
        self.depth += 1;
        f(self);
        self.depth -= 1;
    }

    fn block(&mut self, b: &hir::Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
        if let Some(v) = &b.value {
            self.expr(v);
        }
    }

    fn move_local(&mut self, id: LocalId) {
        let i = id.0 as usize;
        self.moved[i] = true;
        self.fate[i] |= GOES;
        self.cond_move[i] |= self.depth > self.decl[i];
    }

    /// Record the locals a pattern declares (at the current depth).
    fn pat(&mut self, p: &hir::Pat) {
        use hir::PatKind as P;
        match &p.kind {
            P::Binding(id, mode) => {
                self.decl[id.0 as usize] = self.depth;
                if matches!(mode, UseMode::Borrow | UseMode::BorrowMut) {
                    self.ref_bindings.push(*id);
                }
            }
            P::Variant { args: ps, .. } | P::Tuple(ps) | P::Or(ps) => {
                ps.iter().for_each(|q| self.pat(q))
            }
            P::Adt { fields } => fields.iter().for_each(|(_, q)| self.pat(q)),
            P::Array { elems, rest } => {
                elems.iter().for_each(|q| self.pat(q));
                if let Some(r) = rest {
                    self.decl[r.0 as usize] = self.depth;
                }
            }
            P::Some(q) => self.pat(q),
            P::Wildcard | P::Lit(_) | P::None | P::InstanceOf(_) => {}
        }
    }

    fn stmt(&mut self, s: &hir::Stmt) {
        use hir::StmtKind as S;
        match &s.kind {
            S::Let { local, init } => {
                if let Some(e) = init {
                    self.expr(e);
                }
                self.decl[local.0 as usize] = self.depth;
                self.uninit[local.0 as usize] |= init.is_none();
            }
            S::LetPat { pat, init } => {
                self.expr(init);
                self.pat(pat);
            }
            S::Expr(e) | S::Return(Some(e)) => self.expr(e),
            S::If { cond, then, els } => match self.fixed(cond) {
                // Only the branch taken is lowered, as straight-line code: a move in it is not
                // conditional (a dead `stdUsed` branch must not flag what it would move).
                Some(true) => self.block(then),
                Some(false) => {
                    if let Some(b) = els {
                        self.block(b);
                    }
                }
                None => {
                    self.expr(cond);
                    self.nested(|s| {
                        s.block(then);
                        if let Some(b) = els {
                            s.block(b);
                        }
                    });
                }
            },
            S::While {
                cond, body, step, ..
            } => self.nested(|s| {
                s.expr(cond);
                s.block(body);
                if let Some(e) = step {
                    s.expr(e);
                }
            }),
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                self.expr(iter);
                self.nested(|s| {
                    s.pat(binding);
                    s.block(body);
                });
            }
            S::Try {
                body,
                catch,
                finally,
            } => self.nested(|s| {
                s.block(body);
                if let Some((local, handler)) = catch {
                    if let Some(l) = local {
                        s.decl[l.0 as usize] = s.depth;
                    }
                    s.block(handler);
                }
                if let Some(f) = finally {
                    s.block(f);
                }
            }),
            S::Block(b) => self.block(b),
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
        }
    }

    /// What can suspend the function while it evaluates `e`, an expression of a body with
    /// `locals` locals: does it hold an `await`, and does it hold a `yield` (not in a closure, a
    /// function of its own)?
    pub(super) fn suspends(hir: Whole<'h>, e: &hir::Expr, locals: usize) -> (bool, bool) {
        let mut s = FlagScan::new(hir, None, locals);
        s.expr(e);
        (s.awaits, s.yields)
    }

    fn exprs(&mut self, es: &[hir::Expr]) {
        es.iter().for_each(|e| self.expr(e));
    }

    fn expr(&mut self, e: &hir::Expr) {
        if matches!(e.kind, K::Await(_)) {
            self.awaits = true;
        }
        if let K::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Yield),
            ..
        } = &e.kind
        {
            self.yields = true;
        }
        use hir::ExprKind as K;
        if let K::Local(id, _) = &e.kind {
            self.fate[id.0 as usize] |= NAMED;
        }
        if let K::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Spawn | hir::Intrinsic::SpawnHandled),
            args,
        } = &e.kind
        {
            let p = args.first().map(|p| p.span);
            let going = self.let_go.iter().filter(|x| Some(x.0) == p);
            for l in going.map(|x| x.1).collect::<Vec<_>>() {
                self.move_local(l);
            }
        }
        match &e.kind {
            K::Local(id, UseMode::Move) => self.move_local(*id),
            K::Field {
                base,
                mode: UseMode::Move,
                ..
            } => {
                if let K::Local(id, _) = base.kind {
                    let i = id.0 as usize;
                    self.fate[i] |= PARTED;
                    self.cond_part[i] |= self.depth > self.decl[i];
                } else if let Some(id) = super::place::member_root(base) {
                    // A field of a union member: the union value is consumed.
                    self.move_local(id);
                } else if let Some(id) = super::place::part_root(base) {
                    self.fate[id.0 as usize] |= PARTED;
                }
                self.expr(base);
            }
            // An option / union payload is all a value owns: moving it moves the whole local.
            K::UnwrapSome(base, UseMode::Move)
            | K::UnwrapVariant {
                expr: base,
                mode: UseMode::Move,
                ..
            } => {
                if let Some(id) = super::place::unwrap_root(base) {
                    self.move_local(id);
                } else if let Some(id) = super::place::part_root(base) {
                    self.fate[id.0 as usize] |= PARTED;
                }
                self.expr(base);
            }
            K::Assign { place, value } => {
                self.expr(value);
                match &place.kind {
                    K::Local(id, _) => {
                        let i = id.0 as usize;
                        self.fate[i] |= GOES | NAMED;
                        let cond = self.depth > self.decl[i];
                        self.cond_assign[i] |= cond;
                        self.cond_refill[i] |= cond && self.fate[i] & PARTED != 0;
                        self.assigned[i] = true;
                    }
                    _ => self.expr(place),
                }
            }
            K::CompoundAssign { place, value, .. } => {
                self.expr(value);
                match place.kind {
                    K::Local(id, _) => self.fate[id.0 as usize] |= GOES | NAMED,
                    _ => self.expr(place),
                }
            }
            K::Unary { expr, .. }
            | K::Cast(expr)
            | K::Await(expr)
            | K::WrapSome(expr)
            | K::UnwrapSome(expr, _)
            | K::UnwrapVariant { expr, .. }
            | K::Upcast(expr)
            | K::Downcast(expr)
            | K::ToDyn { expr, .. }
            | K::Throw(expr)
            | K::Field { base: expr, .. } => self.expr(expr),
            K::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            K::Index { base, index, .. } => {
                self.expr(base);
                self.expr(index);
            }
            K::Logical { lhs, rhs, .. } => {
                self.expr(lhs);
                self.nested(|s| s.expr(rhs));
            }
            K::Call { callee, args } => {
                use hir::Intrinsic as I;
                if let hir::Callee::Intrinsic(I::IsUnique | I::DropDisposed) = callee {
                    let asked = args.first().and_then(super::place::part_root);
                    asked.iter().for_each(|l| self.fate[l.0 as usize] |= GOES);
                }
                if let hir::Callee::Indirect(c) = callee {
                    self.expr(c);
                }
                self.exprs(args);
            }
            // A condition fixed per instantiation: lowering takes one branch, as straight-line
            // code (expr.rs), so a move in it is not conditional.
            K::If { cond, then, els } => match self.fixed(cond) {
                Some(taken) => self.expr(if taken { then } else { els }),
                None => {
                    self.expr(cond);
                    self.nested(|s| {
                        s.expr(then);
                        s.expr(els);
                    });
                }
            },
            K::Block(b) => self.block(b),
            K::AdtLit { fields: es, .. }
            | K::Variant { args: es, .. }
            | K::ArrayLit(es)
            | K::Tuple(es)
            | K::New { args: es, .. } => self.exprs(es),
            K::Match { scrutinee, arms } => {
                // Once per run of a loop, say, not once per declaration.
                if let Some(id) = checked_read(scrutinee, arms) {
                    if self.depth > self.decl[id.0 as usize] {
                        self.fate[id.0 as usize] |= CHECKED;
                    }
                }
                self.expr(scrutinee);
                self.nested(|s| {
                    for arm in arms {
                        s.pat(&arm.pat);
                        if let Some(g) = &arm.guard {
                            s.expr(g);
                        }
                        s.expr(&arm.body);
                    }
                });
            }
            K::Closure(def) => self.closure(*def),
            // A `ConstArray`'s elements are literals, as an `ArrayLit`'s would be visited.
            K::Lit(_) | K::ConstArray(_) | K::Local(..) | K::Global(_) | K::FnRef(..) => {}
        }
    }

    /// Owned captures move the captured local into the closure environment; one captured by a
    /// mutable reference may be assigned.
    fn closure(&mut self, def: hir::DefId) {
        if let hir::Def::Fn(f) = self.hir.def(def) {
            for c in &f.captures {
                self.fate[c.outer.0 as usize] |= GOES | NAMED;
                match c.mode {
                    PassMode::Owned => self.move_local(c.outer),
                    // One that stays in the frame writes through to the variable.
                    PassMode::BorrowMut => self.assigned[c.outer.0 as usize] = true,
                    PassMode::Borrow | PassMode::Copy => {}
                }
            }
        }
    }
}
