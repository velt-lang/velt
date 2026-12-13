//! Matches over a union that error-set variables made, once solving left it one type (#4837).
//!
//! While bodies are checked with variables (`throws::vars`), a type built from error types that
//! are still variables is a union of them (`LookupError | V`, the rejection type `Promise.all`
//! and its kin join), and converting a value of it (`reason as Error`) is a `match` over its
//! members (`FnCx::map_members`). After solving, `V` is often nothing and the union erases to
//! its one member (`crate::union_layouts`: its variants are the whole value in lowering), so the
//! `match` only binds the value it reads: an arm that borrows it makes the converted result an
//! owned copy (a reference count and a drop) where a check without variables reads the place.
//!
//! Such a `match` of a place, whose first arm binds the whole value by borrow or copy without a
//! guard, is that arm's body with the place for its binding: what the check without variables
//! makes of the same source.

use rustc_hash::FxHashSet;

use crate::hir::{
    Body, DefId, Expr, ExprKind as E, LocalDef, LocalId, Pat, PatKind, Stmt, StmtKind as S, TyKind,
    UseMode,
};
use crate::types::Types;
use crate::visit::{self, VisitMut};

/// Collapse those matches in body `b`, its types erased: `solved` are the union defs of types
/// with error-set variables, `is_union` tells an erased type that is still a union. The
/// bindings they had leave the body's locals, the later ones renumbered: the renumbering, for
/// the captures of the closures the body makes (`FnDef::captures`), which the caller applies.
pub(crate) fn collapse_body(
    b: &mut Body,
    ty: &Types,
    solved: &FxHashSet<DefId>,
    is_union: &dyn Fn(DefId) -> bool,
) -> Option<Renumbered> {
    if solved.is_empty() {
        return None;
    }
    let mut c = Collapse {
        ty,
        locals: &b.locals,
        solved,
        is_union,
        removed: vec![],
    };
    visit::block(&mut b.block, &mut c);
    let mut removed = c.removed;
    if removed.is_empty() {
        return None;
    }
    removed.sort_unstable();
    removed.dedup();
    for l in removed.iter().rev() {
        b.locals.remove(l.0 as usize);
    }
    let r = Renumbered {
        removed,
        closures: vec![],
    };
    let mut shift = Shift {
        r: &r,
        closures: vec![],
    };
    visit::block(&mut b.block, &mut shift);
    let closures = shift.closures;
    Some(Renumbered { closures, ..r })
}

/// Locals a body lost ([`collapse_body`]) and the closures it makes, whose captures name its
/// locals.
pub(crate) struct Renumbered {
    removed: Vec<LocalId>,
    pub closures: Vec<DefId>,
}

impl Renumbered {
    /// Local `l` of the body, renumbered.
    pub(crate) fn local(&self, l: LocalId) -> LocalId {
        let below = self.removed.iter().filter(|r| r.0 < l.0).count() as u32;
        LocalId(l.0 - below)
    }
}

/// Renumbers the body's locals and lists the closures it makes.
struct Shift<'a> {
    r: &'a Renumbered,
    closures: Vec<DefId>,
}

impl VisitMut for Shift<'_> {
    fn expr(&mut self, e: &mut Expr) {
        if let E::Closure(d) = e.kind {
            self.closures.push(d);
        }
    }

    fn local(&mut self, l: &mut LocalId) {
        *l = self.r.local(*l);
    }
}

struct Collapse<'a> {
    ty: &'a Types,
    locals: &'a [LocalDef],
    solved: &'a FxHashSet<DefId>,
    is_union: &'a dyn Fn(DefId) -> bool,
    removed: Vec<LocalId>,
}

impl VisitMut for Collapse<'_> {
    fn expr(&mut self, e: &mut Expr) {
        let E::Match { scrutinee, arms } = &mut e.kind else {
            return;
        };
        if !crate::body::places::is_place(scrutinee) {
            return;
        }
        if let TyKind::Adt(d, _) = self.ty.kind(scrutinee.ty) {
            if (self.is_union)(*d) {
                return;
            }
        }
        let Some(first) = arms.first() else { return };
        if first.guard.is_some() {
            return;
        }
        let PatKind::Variant { def, args, .. } = &first.pat.kind else {
            return;
        };
        if !self.solved.contains(def) {
            return;
        }
        let [sub] = args.as_slice() else { return };
        let PatKind::Binding(b, mode) = sub.kind else {
            return;
        };
        let bound = self.locals.get(b.0 as usize).map(|l| l.ty);
        if !matches!(mode, UseMode::Borrow | UseMode::Copy) || bound != Some(scrutinee.ty) {
            return;
        }
        // The other arms go: the locals they declare with them, unless one makes a closure
        // (whose captures would name them).
        let mut dropped = Declared::default();
        for a in &mut arms[1..] {
            visit::pat(&mut a.pat, &mut dropped);
            if let Some(g) = &mut a.guard {
                visit::expr(g, &mut dropped);
            }
            visit::expr(&mut a.body, &mut dropped);
        }
        if dropped.closure {
            return;
        }
        // The place is read again where the body reads the binding: only a body that writes
        // nothing and runs no code of its own (a conversion) reads what the binding held.
        let mut pure = Pure(true);
        visit::expr(&mut arms[0].body, &mut pure);
        if !pure.0 {
            return;
        }
        let place = (**scrutinee).clone();
        let mut body = arms.swap_remove(0).body;
        visit::expr(
            &mut body,
            &mut Substitute {
                local: b,
                place: &place,
            },
        );
        self.removed.push(b);
        self.removed.extend(dropped.locals);
        *e = body;
    }
}

/// The locals an arm declares (its bindings and `let`s), and whether it makes a closure.
#[derive(Default)]
struct Declared {
    locals: Vec<LocalId>,
    closure: bool,
}

impl VisitMut for Declared {
    fn stmt(&mut self, s: &mut Stmt) {
        if let S::Let { local, .. } = &s.kind {
            self.locals.push(*local);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        self.closure |= matches!(e.kind, E::Closure(_));
    }

    fn pat(&mut self, p: &mut Pat) {
        if let PatKind::Binding(l, _) = p.kind {
            self.locals.push(l);
        }
    }
}

/// Every read of `local` is `place`, in the read's mode.
struct Substitute<'a> {
    local: LocalId,
    place: &'a Expr,
}

impl VisitMut for Substitute<'_> {
    fn expr(&mut self, e: &mut Expr) {
        if let E::Local(l, mode) = e.kind {
            if l == self.local {
                let mut p = self.place.clone();
                crate::body::places::set_place_mode(&mut p, mode);
                *e = p;
            }
        }
    }
}

/// Does an expression write nothing and run no code of its own (no call, assignment, closure,
/// `await`, `new` or `throw`, no place used mutably or moved)?
struct Pure(bool);

impl VisitMut for Pure {
    fn expr(&mut self, e: &mut Expr) {
        let ok = match &e.kind {
            E::Assign { .. }
            | E::CompoundAssign { .. }
            | E::Call { .. }
            | E::Closure(_)
            | E::Await(..)
            | E::New { .. }
            | E::Throw(..) => false,
            E::Local(_, m) | E::Field { mode: m, .. } | E::Index { mode: m, .. } => {
                !matches!(m, UseMode::BorrowMut | UseMode::Move)
            }
            _ => true,
        };
        self.0 &= ok;
    }
}
