//! Params a cursor `let` starts from (`let cur = leaf; while (cur) cur = cur.parent;`). Mode
//! inference makes a param its body moves from `Owned` (`super::super::infer`), and `let cur =
//! leaf` moves `leaf`: every call would then share the argument for the callee and release it
//! when the callee returns, a count the walk itself no longer takes (`super::cursor_lets`).
//! [`param_moves`] names the params whose only moves initialize `let`s shaped like cursors;
//! inference leaves them borrowed, the move becomes a share of the borrowed param (a soft move,
//! `super::super::soft`), and the cursor pass then borrows it. When the cursor pass refuses the
//! `let` after all, the share stays: a counted local, as correct as before.
//!
//! A param whose type may run a `[Symbol.dispose]()` keeps its move: borrowed, the caller would
//! drop it at the end of its own scope instead of the callee at its last reference. The body
//! check sees to that: a `let` given a value that may dispose is code (`super::elems_stay::Keeps`),
//! so such a body has no cursor `let` to start.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{Callee, Expr, ExprKind as E, FnDef, Intrinsic, Lit, LocalId, PatKind};
use crate::hir::{Pat, Stmt, StmtKind as S, UseMode};
use crate::visit_ref::{self, Visit};

use super::cursor_lets::class_like;
use super::elems_stay::Keeps;
use super::may_dispose::Disposes;

/// The params of `f` whose every move is the initializer of a `let` shaped like a cursor (module
/// docs).
pub(super) fn param_moves(cx: &Ctx, disposes: &Disposes, f: &FnDef) -> FxHashSet<LocalId> {
    let mut out = FxHashSet::default();
    if !f.captures.is_empty() || f.is_generator || f.is_async {
        return out;
    }
    let n = f.body.locals.len();
    let mut param = vec![false; n];
    for p in &f.params {
        let l = &f.body.locals[p.local.0 as usize];
        param[p.local.0 as usize] = class_like(cx, l.ty) && !l.boxed;
    }
    let mut s = Shape {
        param: &param,
        moves: vec![0; n],
        inits: FxHashMap::default(),
        bad: vec![false; n],
        assigned_params: vec![false; n],
        closures: false,
    };
    visit_ref::block(&f.body.block, &mut s);
    // Cheap first: most bodies have no such `let`.
    if s.inits.is_empty() || s.closures {
        return out;
    }
    let mut into = vec![0u32; n];
    for (x, p) in &s.inits {
        let l = &f.body.locals[x.0 as usize];
        if !s.bad[x.0 as usize] && class_like(cx, l.ty) && !l.boxed && !l.weak {
            into[p.0 as usize] += 1;
        }
    }
    let ok = |i: usize| param[i] && into[i] > 0 && into[i] == s.moves[i] && !s.assigned_params[i];
    if !(0..n).any(ok) {
        return out;
    }
    let mut k = Keeps::new(cx, disposes, true);
    visit_ref::block(&f.body.block, &mut k);
    if !k.ok {
        return out;
    }
    out.extend((0..n).filter(|&i| ok(i)).map(|i| LocalId(i as u32)));
    out
}

/// What [`param_moves`] reads of a body.
struct Shape<'a> {
    param: &'a [bool],
    /// Per local, its moves (`UseMode::Move` uses).
    moves: Vec<u32>,
    /// The `let`s initialized by moving a param, and that param.
    inits: FxHashMap<LocalId, LocalId>,
    /// Locals given a value no cursor may hold, bound by a pattern or compound-assigned.
    bad: Vec<bool>,
    assigned_params: Vec<bool>,
    closures: bool,
}

impl Shape<'_> {
    /// Is `v` a value a cursor `x` may hold: `null`, a param, or a place reached from `x` or a
    /// param (in any use mode: soft moves are not settled yet)?
    fn value(&self, x: LocalId, v: &Expr) -> bool {
        match &v.kind {
            E::Lit(Lit::Null) => true,
            E::WrapSome(inner) => self.value(x, inner),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => matches!(args.as_slice(), [a] if self.value(x, a)),
            _ => root(v).is_some_and(|r| r == x || self.param[r.0 as usize]),
        }
    }
}

/// The param moved by initializer `v` (`leaf`, `leaf` as `T | null`).
fn moved_param(v: &Expr) -> Option<LocalId> {
    match &v.kind {
        E::WrapSome(inner) => moved_param(inner),
        E::Local(p, UseMode::Move) => Some(*p),
        _ => None,
    }
}

/// The local a place (`p`, `p.next`, `p!.kids[0]`, in any use mode) is reached from.
fn root(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, _) => Some(*l),
        E::Field { base, .. } | E::Index { base, .. } | E::UnwrapSome(base, _) => root(base),
        _ => None,
    }
}

impl Visit for Shape<'_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(v),
        } = &s.kind
        {
            match moved_param(v).filter(|p| self.param[p.0 as usize]) {
                Some(p) => {
                    self.inits.insert(*local, p);
                }
                None if !self.value(*local, v) => self.bad[local.0 as usize] = true,
                None => {}
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(l, UseMode::Move) => self.moves[l.0 as usize] += 1,
            E::Assign { place, value } => {
                if let E::Local(x, _) = place.kind {
                    if self.param[x.0 as usize] {
                        self.assigned_params[x.0 as usize] = true;
                    }
                    if !self.value(x, value) {
                        self.bad[x.0 as usize] = true;
                    }
                }
            }
            E::CompoundAssign { place, .. } => {
                if let E::Local(x, _) = place.kind {
                    self.bad[x.0 as usize] = true;
                    self.assigned_params[x.0 as usize] = true;
                }
            }
            E::Closure(_) => self.closures = true,
            _ => {}
        }
    }

    fn pat(&mut self, p: &Pat) {
        if let PatKind::Binding(l, _) = p.kind {
            self.bad[l.0 as usize] = true;
        }
    }
}
