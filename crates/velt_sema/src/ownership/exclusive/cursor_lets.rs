//! Cursor `let`s (`LocalDef::cursor`, hir_encodings.md "Loops"): a variable that walks a
//! structure its function's params keep alive (`let p = head; while (p) { …; p = p.next; }`)
//! holds no count of its own. Counted, each step shares the next object and releases the one it
//! leaves, which for a cycle-capable class is a call of the cycle collector (the object stays
//! shared, so it may be a root of garbage). Uncounted it is a pointer copy.
//!
//! What it points to stays alive when every value it is given is `null`, a param, or a place
//! reached from a param or from the variable itself, and the function changes no reference
//! between objects meanwhile: it writes no field or element of a type that is not a plain value,
//! removes no element of an array (`elems_stay::keeps`), and runs no code of the program. The
//! params it starts from are neither assigned nor moved elsewhere, so the caller (or, for an
//! owned param, the frame until it returns) holds them.

use crate::ctx::Ctx;
use crate::hir::{Callee, Expr, ExprKind as E, FnDef, Intrinsic, Lit, LocalId, Pat, PatKind};
use crate::hir::{Stmt, StmtKind as S, TyKind, UseMode};
use crate::visit::{self, VisitMut};
use crate::visit_ref::{self, Visit};

use super::elems_stay::keeps;

/// Mark the cursor `let`s of `f` and rewrite their values and moves (module docs).
pub(super) fn mark(cx: &Ctx, f: &mut FnDef) {
    let n = f.body.locals.len();
    if !f.captures.is_empty() || f.is_generator || n <= f.params.len() {
        return;
    }
    let (mut keep, mut closures) = (true, false);
    visit_ref::exprs(&f.body.block, &mut |e| {
        keep = keep && keeps(cx, e, true);
        closures |= matches!(e.kind, E::Closure(_));
    });
    if !keep || closures {
        return;
    }
    let mut uses = Uses {
        assigned: vec![false; n],
        compound: vec![false; n],
        bound: vec![false; n],
        declared: vec![false; n],
        moves: vec![0; n],
    };
    visit_ref::block(&f.body.block, &mut uses);
    let candidate: Vec<bool> = (0..n)
        .map(|i| {
            let l = &f.body.locals[i];
            i >= f.params.len()
                && uses.declared[i]
                && !uses.bound[i]
                && !uses.compound[i]
                && !l.boxed
                && !l.weak
                && class_like(cx, l.ty)
        })
        .collect();
    let mut root: Vec<bool> = vec![false; n];
    for p in &f.params {
        let i = p.local.0 as usize;
        root[i] = !uses.assigned[i];
    }
    // A root moved anywhere but into an accepted cursor leaves the frame: it may be freed while a
    // cursor points into it. Drop such roots until the rest agree.
    let cursor = loop {
        let mut w = Writes {
            candidate: &candidate,
            root: &root,
            bad: vec![false; n],
            root_moves: vec![vec![0; n]; n],
        };
        visit_ref::block(&f.body.block, &mut w);
        let Writes {
            bad, root_moves, ..
        } = w;
        let ok: Vec<bool> = (0..n).map(|i| candidate[i] && !bad[i]).collect();
        let mut changed = false;
        for p in 0..n {
            let into: u32 = (0..n).filter(|&x| ok[x]).map(|x| root_moves[x][p]).sum();
            if root[p] && into != uses.moves[p] {
                root[p] = false;
                changed = true;
            }
        }
        if !changed {
            break ok;
        }
    };
    if !cursor.iter().any(|&c| c) {
        return;
    }
    for (i, c) in cursor.iter().enumerate() {
        f.body.locals[i].cursor |= *c;
    }
    visit::block(&mut f.body.block, &mut Rewrite { cursor: &cursor });
}

/// A class instance or `C | null`.
fn class_like(cx: &Ctx, t: crate::hir::TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Option(inner, _) => cx.class_of(*inner).is_some(),
        _ => cx.class_of(t).is_some(),
    }
}

/// How each local is declared, assigned and moved.
struct Uses {
    assigned: Vec<bool>,
    compound: Vec<bool>,
    /// Bound by a pattern (not a plain `let`).
    bound: Vec<bool>,
    declared: Vec<bool>,
    moves: Vec<u32>,
}

impl Visit for Uses {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let { local, .. } = &s.kind {
            self.declared[local.0 as usize] = true;
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } => {
                if let E::Local(l, _) = place.kind {
                    self.assigned[l.0 as usize] = true;
                }
            }
            E::CompoundAssign { place, .. } => {
                if let E::Local(l, _) = place.kind {
                    self.assigned[l.0 as usize] = true;
                    self.compound[l.0 as usize] = true;
                }
            }
            E::Local(l, UseMode::Move) => self.moves[l.0 as usize] += 1,
            _ => {}
        }
    }

    fn pat(&mut self, p: &Pat) {
        if let PatKind::Binding(l, _) = p.kind {
            self.bound[l.0 as usize] = true;
        }
    }
}

/// Checks every value a candidate is given.
struct Writes<'a> {
    candidate: &'a [bool],
    root: &'a [bool],
    bad: Vec<bool>,
    /// Per candidate, per root: the moves of the root in its values.
    root_moves: Vec<Vec<u32>>,
}

impl Writes<'_> {
    fn write(&mut self, x: LocalId, v: &Expr) {
        let i = x.0 as usize;
        if self.candidate[i] && !self.value(x, v) {
            self.bad[i] = true;
        }
    }

    /// Is `v` a value cursor `x` may point to without a count?
    fn value(&mut self, x: LocalId, v: &Expr) -> bool {
        match &v.kind {
            E::Lit(Lit::Null) => true,
            E::WrapSome(inner) => self.value(x, inner),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => match args.as_slice() {
                [a] => place_root(a).is_some_and(|r| r == x || self.root[r.0 as usize]),
                _ => false,
            },
            E::Local(p, mode) if self.root[p.0 as usize] => {
                if *mode == UseMode::Move {
                    self.root_moves[x.0 as usize][p.0 as usize] += 1;
                }
                true
            }
            _ => false,
        }
    }
}

impl Visit for Writes<'_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(v),
        } = &s.kind
        {
            self.write(*local, v);
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, value } = &e.kind {
            if let E::Local(x, _) = place.kind {
                self.write(x, value);
            }
        }
    }
}

/// The local a borrowed place (`p`, `p.next`, `p!.next.next`) is reached from.
fn place_root(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, UseMode::Borrow | UseMode::Copy) => Some(*l),
        E::Field {
            base,
            mode: UseMode::Borrow,
            ..
        }
        | E::UnwrapSome(base, UseMode::Borrow) => place_root(base),
        _ => None,
    }
}

/// Values given to a cursor become borrowed places; its moves become shares.
struct Rewrite<'a> {
    cursor: &'a [bool],
}

impl Rewrite<'_> {
    fn is(&self, l: LocalId) -> bool {
        self.cursor[l.0 as usize]
    }
}

/// `v` (accepted by `Writes::value`) as a borrowed place.
fn borrow_value(v: &mut Expr) {
    match &mut v.kind {
        E::WrapSome(inner) => borrow_value(inner),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => {
            if let Some(a) = args.pop() {
                *v = a;
            }
        }
        E::Local(_, mode) => *mode = UseMode::Borrow,
        _ => {}
    }
}

impl VisitMut for Rewrite<'_> {
    fn stmt(&mut self, s: &mut Stmt) {
        if let S::Let {
            local,
            init: Some(v),
        } = &mut s.kind
        {
            if self.is(*local) {
                borrow_value(v);
            }
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            E::Assign { place, value } => {
                if let E::Local(x, _) = place.kind {
                    if self.is(x) {
                        borrow_value(value);
                    }
                }
            }
            E::Local(l, UseMode::Move) if self.is(*l) => super::super::soft::make_share(e),
            _ => {}
        }
    }
}
