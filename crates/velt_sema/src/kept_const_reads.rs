//! The other members of a constant kept in the module state for its function (`kept_consts::ForFns`):
//! `const api = { load: (n) => …, limit: 3 }` with `bus.on(api.load)`. The one function comes from
//! the module state, but reading `api.limit` there costs a test and a load where the constant
//! evaluated at each use is the `3` itself. Nothing writes such a constant, or its use would have kept
//! it whatever its functions: when every use of it in the program only reads a number, a string or a
//! boolean of it, or a function, a read of a literal is that literal again, and a call of a member
//! calls the function its initializer has. Any other use (a write, the object itself given on or
//! taken over) leaves the constant's reads as they are.
//!
//! After every pass that reads the uses, and before the check of what runs with a lock held, which
//! then allows such a read. Not in a check that is kept to check edited bodies again: an edit may
//! write the constant.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, Callee, DefId, Expr, ExprKind as E, Lit, TyId, TyKind, UnOp, UseMode};
use crate::visit;
use crate::visit_ref;

/// Reads the literals of such constants at their uses (module docs).
pub(crate) fn at_uses(cx: &mut Ctx) {
    if cx.for_fns.kept.is_empty() || cx.body_records.is_some() || crate::error_count(cx) > 0 {
        return;
    }
    let mut inits = FxHashMap::default();
    for &d in &cx.for_fns.kept {
        if let Some(g) = cx.global(d).filter(|g| g.stored && !g.mutable) {
            if let Some(init) = g
                .init
                .as_ref()
                .filter(|i| matches!(i.kind, E::AdtLit { .. }))
            {
                inits.insert(d, init.clone());
            }
        }
    }
    let mut uses = Uses::default();
    count(cx, &mut uses);
    // Each use is the root of one read of a part.
    inits.retain(|d, _| {
        let u = uses.by.get(d).copied().unwrap_or_default();
        u.all == u.read
    });
    if !inits.is_empty() {
        rewrite(cx, &mut Read { inits });
    }
}

/// Counts the uses in every function's body and every initializer of the program's, which are only
/// read.
fn count(cx: &mut Ctx, uses: &mut Uses) {
    for d in cx.unit_fns() {
        if let Some(f) = cx.defs.lend(d) {
            visit_ref::exprs(&f.body.block, &mut |e: &Expr| uses.at(cx, e));
            cx.defs.give(d, f);
        }
    }
    for i in cx.unit_defs() {
        for x in &inits_of(&cx.info[i]) {
            visit_ref::exprs_in(x, &mut |e: &Expr| uses.at(cx, e));
        }
    }
}

/// The initializers of `info`: a constant's, or the fields' of an object type.
fn inits_of(info: &DefInfo) -> Vec<Expr> {
    match info {
        DefInfo::Global(g) => g.init.iter().cloned().collect(),
        DefInfo::Adt(a) => (a.fields.iter().filter_map(|f| f.default.clone()))
            .chain(a.redefined.iter().filter_map(|r| r.init.clone()))
            .collect(),
        _ => vec![],
    }
}

/// Rewrites the reads of every function. (Not an initializer's, which runs once, or per object.)
fn rewrite(cx: &mut Ctx, read: &mut Read) {
    for d in cx.unit_fns() {
        let Some(hir::Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        visit::exprs_mut(&mut f.body.block, &mut |e: &mut Expr| read.at(e));
        cx.defs[d.0 as usize] = Some(hir::Def::Fn(f));
    }
}

/// How often each global is used, and how often only a part of it is read.
#[derive(Default)]
struct Uses {
    by: FxHashMap<DefId, Counts>,
}

#[derive(Clone, Copy, Default)]
struct Counts {
    all: i32,
    read: i32,
}

impl Uses {
    fn at(&mut self, cx: &Ctx, e: &Expr) {
        match &e.kind {
            E::Global(d) => self.by.entry(*d).or_default().all += 1,
            E::Field { mode, .. } if *mode != UseMode::BorrowMut && reads_part(cx, e.ty) => {
                if let Some(d) = root(e) {
                    self.by.entry(d).or_default().read += 1;
                }
            }
            // The place is visited as a read too.
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let Some(d) = root(place) {
                    self.by.entry(d).or_default().all += 1;
                }
            }
            _ => {}
        }
    }
}

/// Is `t` the type of a part whose read leaves the constant alone: a number, a string, a boolean or
/// a function?
fn reads_part(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Literal(_) => true,
        _ => matches!(cx.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)),
    }
}

/// The global that the fields `e` reads one after the other start from.
fn root(e: &Expr) -> Option<DefId> {
    match &e.kind {
        E::Field { base, .. } => match &base.kind {
            E::Global(d) => Some(*d),
            _ => root(base),
        },
        _ => None,
    }
}

/// Puts the literals in the place of their reads.
struct Read {
    inits: FxHashMap<DefId, Expr>,
}

impl Read {
    /// What the initializer has where `e` reads.
    fn part(&self, e: &Expr) -> Option<&Expr> {
        let E::Field { base, index, .. } = &e.kind else {
            return None;
        };
        let object = match &base.kind {
            E::Global(d) => self.inits.get(d)?,
            _ => self.part(base)?,
        };
        match &object.kind {
            E::AdtLit {
                fields,
                spread: None,
                ..
            } => fields.get(*index as usize),
            _ => None,
        }
    }
}

impl Read {
    fn at(&mut self, e: &mut Expr) {
        if let E::Call {
            callee: Callee::Indirect(f),
            ..
        } = &mut e.kind
        {
            let made = self.part(f).filter(|p| p.ty == f.ty);
            if let Some(p) = made.filter(|p| matches!(p.kind, E::Closure(_) | E::FnRef(..))) {
                f.kind = p.kind.clone();
            }
        }
        let Some(p) = self.part(e).filter(|p| p.ty == e.ty && literal(p)) else {
            return;
        };
        e.kind = p.kind.clone();
    }
}

fn literal(e: &Expr) -> bool {
    match &e.kind {
        E::Lit(Lit::Int(_) | Lit::Float(_) | Lit::Bool(_) | Lit::Str(_)) => true,
        E::Unary {
            op: UnOp::Neg,
            expr,
        } => literal(expr),
        _ => false,
    }
}
