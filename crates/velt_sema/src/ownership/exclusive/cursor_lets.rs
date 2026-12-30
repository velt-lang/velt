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
use crate::hir::{
    Block, Callee, Expr, ExprKind as E, FnDef, Intrinsic, Lit, LocalId, Pat, PatKind,
};
use crate::hir::{Stmt, StmtKind as S, TyId, TyKind, UseMode};
use crate::visit::{self, VisitMut};
use crate::visit_ref::{self, Visit};

use super::elems_stay::Keeps;
use super::may_dispose::Disposes;

/// Mark the cursor `let`s of `f` and rewrite their values and moves (module docs).
pub(super) fn mark(cx: &Ctx, disposes: &Disposes, f: &mut FnDef) {
    let n = f.body.locals.len();
    if !f.captures.is_empty() || f.is_generator || n <= f.params.len() {
        return;
    }
    let mut closures = false;
    visit_ref::exprs(&f.body.block, &mut |e| {
        closures |= matches!(e.kind, E::Closure(_))
    });
    let mut k = Keeps::new(cx, disposes, true);
    visit_ref::block(&f.body.block, &mut k);
    let keep = k.ok;
    if closures {
        return;
    }
    borrowed_consts(cx, disposes, f);
    if !keep {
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
    let tys: Vec<TyId> = f.body.locals.iter().map(|l| l.ty).collect();
    let mut root: Vec<bool> = vec![false; n];
    for p in &f.params {
        let i = p.local.0 as usize;
        root[i] = !uses.assigned[i];
    }
    // A root moved anywhere but into an accepted cursor leaves the frame: it may be freed while a
    // cursor points into it. Drop such roots until the rest agree.
    let cursor = loop {
        let mut w = Writes {
            cx,
            disposes,
            tys: &tys,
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

/// By-reference `const`s of a class instance (`const cur = queue[head]`, sema `const_borrow`)
/// whose rest of the block writes no field or element of a type that is not a plain value and
/// runs no code of the program (another reference may lead to the same place):
/// what they point to stays where it is, so lowering needs no share of it even when the place is
/// reached through a counted object or array, which other references could change.
/// The same for the names a pattern binds (`const { a, b: [c] } = CFG`, `for (const { a } of xs)`),
/// strings and arrays too, where the rest of the block or the body of the loop writes nothing they
/// may refer to.
fn borrowed_consts(cx: &Ctx, disposes: &Disposes, f: &mut FnDef) {
    struct Consts<'a, 'm>(&'a Ctx<'m>, Vec<LocalId>, &'a Disposes);
    impl Consts<'_, '_> {
        fn scan(&mut self, b: &Block) {
            for (i, s) in b.stmts.iter().enumerate() {
                let S::LetPat { pat, .. } = &s.kind else {
                    continue;
                };
                let mut names = vec![];
                let mut k = match pat.kind {
                    PatKind::Binding(l, UseMode::Borrow) if class_like(self.0, pat.ty) => {
                        names.push(l);
                        Keeps::new(self.0, self.2, true)
                    }
                    PatKind::Binding(..) => continue,
                    _ => {
                        borrowed_names(pat, &mut names);
                        Keeps::places(self.0, self.2)
                    }
                };
                if names.is_empty() {
                    continue;
                }
                for r in &b.stmts[i + 1..] {
                    visit_ref::stmt(r, &mut k);
                }
                if let Some(v) = &b.value {
                    visit_ref::expr(v, &mut k);
                }
                if k.ok {
                    self.1.extend(names);
                }
            }
        }
    }
    impl Visit for Consts<'_, '_> {
        fn stmt(&mut self, s: &Stmt) {
            match &s.kind {
                S::If { then, els, .. } => {
                    self.scan(then);
                    if let Some(b) = els {
                        self.scan(b);
                    }
                }
                S::ForOf { binding, body, .. } => {
                    let mut names = vec![];
                    if !matches!(binding.kind, PatKind::Binding(..)) {
                        borrowed_names(binding, &mut names);
                    }
                    if !names.is_empty() {
                        let mut k = Keeps::places(self.0, self.2);
                        visit_ref::block(body, &mut k);
                        if k.ok {
                            self.1.extend(names);
                        }
                    }
                    self.scan(body);
                }
                S::While { body, .. } => self.scan(body),
                S::Block(body) => self.scan(body),
                S::Try {
                    body,
                    catch,
                    finally,
                } => {
                    self.scan(body);
                    if let Some((_, b)) = catch {
                        self.scan(b);
                    }
                    if let Some(b) = finally {
                        self.scan(b);
                    }
                }
                _ => {}
            }
        }

        fn expr(&mut self, e: &Expr) {
            if let E::Block(b) = &e.kind {
                self.scan(b);
            }
        }
    }
    let mut c = Consts(cx, vec![], disposes);
    c.scan(&f.body.block);
    visit_ref::block(&f.body.block, &mut c);
    for l in c.1 {
        let ld = &mut f.body.locals[l.0 as usize];
        ld.cursor = !ld.boxed && !ld.weak && !ld.mutable;
    }
}

/// The names `p` binds by reference.
fn borrowed_names(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, UseMode::Borrow) => out.push(*l),
        PatKind::Adt { fields } => fields.iter().for_each(|(_, q)| borrowed_names(q, out)),
        PatKind::Array { elems: ps, .. } | PatKind::Tuple(ps) => {
            ps.iter().for_each(|q| borrowed_names(q, out))
        }
        PatKind::Some(q) => borrowed_names(q, out),
        _ => {}
    }
}

/// A class instance or `C | null`.
pub(super) fn class_like(cx: &Ctx, t: TyId) -> bool {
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
struct Writes<'a, 'm> {
    cx: &'a Ctx<'m>,
    disposes: &'a Disposes,
    /// Per local, its type.
    tys: &'a [TyId],
    candidate: &'a [bool],
    root: &'a [bool],
    bad: Vec<bool>,
    /// Per candidate, per root: the moves of the root in its values.
    root_moves: Vec<Vec<u32>>,
}

impl Writes<'_, '_> {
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
                if *mode != UseMode::Move {
                    return true;
                }
                // An owned param moved into the cursor is borrowed instead and dropped with the
                // frame: later than its last reference would drop it, which no `[Symbol.dispose]`
                // may notice.
                self.root_moves[x.0 as usize][p.0 as usize] += 1;
                !self.disposes.may(self.cx, self.tys[p.0 as usize])
            }
            _ => false,
        }
    }
}

impl Visit for Writes<'_, '_> {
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

/// The local a borrowed place (`p`, `p.next`, `p!.next.kids[0]`) is reached from.
fn place_root(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, UseMode::Borrow | UseMode::Copy) => Some(*l),
        E::Field {
            base,
            mode: UseMode::Borrow,
            ..
        }
        | E::Index {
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
