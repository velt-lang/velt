//! `[k, v]` of a pair whose value may be none of its type (`kept_lists.rs`). Lowering binds `v` to what
//! the pair has then, converted where the function first reads it (velt_vir lower/lazy_parts.rs). An
//! arrow that holds `v` may run later, or never read it, so it holds the `any` and each read there
//! converts:
//!
//! ```text
//! for (const [k, v] of Object.entries(o)) fs.push(() => { if (k === "n") show(v); });
//!                                                     //  the arrow's v: any, show(v as number)
//! ```
//!
//! Done to the checked bodies once such a list is found, and only to the names bound straight from one
//! of its pairs. A name that is written is one variable for the function and the arrow: it stays what it
//! is.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{
    self, Callee, Def, DefId, ExprKind as H, Intrinsic, LocalId, PassMode, Pat, PatKind, TyId,
    TyKind, UseMode,
};
use crate::visit::VisitMut;

/// The types of the pairs of the lists found to have keys their object's type lacks.
fn pairs(cx: &Ctx) -> FxHashSet<TyId> {
    (super::found_entries(cx))
        .filter_map(|out| match cx.ty.kind(out) {
            TyKind::Array(pair) => Some(*pair),
            _ => None,
        })
        .collect()
}

/// What the body of a function has of such names.
struct Bound<'a> {
    pairs: &'a FxHashSet<TyId>,
    /// Those bound straight from such a pair.
    names: Vec<LocalId>,
    /// The locals it writes, and the closures it makes.
    written: Vec<LocalId>,
    closures: Vec<DefId>,
}

impl<'a> Bound<'a> {
    fn of(f: &hir::FnDef, pairs: &'a FxHashSet<TyId>) -> Self {
        let mut v = Bound {
            pairs,
            names: vec![],
            written: vec![],
            closures: vec![],
        };
        crate::visit_ref::block(&f.body.block, &mut v);
        v
    }

    /// Does the body, or a closure in it, give `l` another value?
    fn writes(&self, cx: &Ctx, l: LocalId) -> bool {
        self.written.contains(&l)
            || self.closures.iter().any(|c| {
                let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
                    return true;
                };
                (f.captures.iter().filter(|cap| cap.outer == l))
                    .any(|cap| Bound::of(f, self.pairs).writes(cx, cap.inner))
            })
    }
}

impl crate::visit_ref::Visit for Bound<'_> {
    fn expr(&mut self, e: &hir::Expr) {
        match &e.kind {
            H::Closure(c) => self.closures.push(*c),
            H::Assign { place, .. } | H::CompoundAssign { place, .. } => {
                if let H::Local(l, _) = place.kind {
                    self.written.push(l);
                }
            }
            _ => {}
        }
    }

    fn pat(&mut self, p: &Pat) {
        let PatKind::Tuple(ps) = &p.kind else { return };
        if self.pairs.contains(&p.ty) {
            // (The first is the name, a string whatever the object is.)
            let names = ps.iter().skip(1).filter_map(|p| match p.kind {
                PatKind::Binding(l, _) => Some(l),
                _ => None,
            });
            self.names.extend(names);
        }
    }
}

/// The names function `d` binds straight from such a pair that arrows in it hold as their type, not
/// done yet: none that is written, which is a cell the function and the arrow share.
fn bound(cx: &Ctx, d: DefId, pairs: &FxHashSet<TyId>) -> Vec<LocalId> {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return vec![];
    };
    let b = Bound::of(f, pairs);
    let held = |l: LocalId| {
        b.closures.iter().any(|c| match &cx.defs[c.0 as usize] {
            Some(Def::Fn(f)) => (f.captures.iter().filter(|cap| cap.outer == l))
                .any(|cap| cx.dynamic(f.body.locals[cap.inner.0 as usize].ty).is_none()),
            _ => false,
        })
    };
    let holds = |l: &LocalId| {
        let local = &f.body.locals[l.0 as usize];
        !local.boxed && cx.dynamic(local.ty).is_none() && held(*l) && !b.writes(cx, *l)
    };
    b.names.iter().copied().filter(holds).collect()
}

/// The program's functions that bind such a name, with those names.
fn found(cx: &Ctx) -> Vec<(DefId, Vec<LocalId>)> {
    let pairs = pairs(cx);
    // An arrow in a program that makes no such object keeps the value itself, which costs less.
    let made = cx.prelude_adt("Proxy").is_some() || crate::body::lazy_std::takes_dynamic(cx);
    if pairs.is_empty() || !made {
        return vec![];
    }
    let own = |d: &&DefId| !cx.modules[cx.fn_info(**d).module].is_std;
    (cx.fn_defs.iter().filter(own))
        .map(|&d| (d, bound(cx, d, &pairs)))
        .filter(|(_, l)| !l.is_empty())
        .collect()
}

/// Would [`loosen`] change the bodies as they are now?
pub(super) fn differ(cx: &Ctx) -> bool {
    !found(cx).is_empty()
}

/// Has each arrow hold such a name as an `any` that its reads convert (module docs); the functions
/// changed.
pub(super) fn loosen(cx: &mut Ctx) -> Vec<DefId> {
    let Some(any) = cx.any_type() else {
        return vec![];
    };
    let mut changed = vec![];
    // The names as the function around an arrow has them, and whether that is an arrow that holds
    // them as `any`s itself.
    let mut work: Vec<_> = (found(cx).into_iter())
        .map(|(d, names)| (d, names, false))
        .collect();
    while let Some((d, names, held)) = work.pop() {
        let Some(Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut v = Loosen {
            any,
            names: &names,
            held,
            closures: vec![],
        };
        crate::visit::block(&mut f.body.block, &mut v);
        let closures = v.closures;
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        changed.push(d);
        for c in closures {
            let inner = capture(cx, c, &names, any);
            if !inner.is_empty() {
                work.push((c, inner, true));
            }
        }
    }
    changed
}

/// Closure `c` captures `names` of the function around it as `any`s: their names in it.
fn capture(cx: &mut Ctx, c: DefId, names: &[LocalId], any: TyId) -> Vec<LocalId> {
    let Some(Def::Fn(f)) = &mut cx.defs[c.0 as usize] else {
        return vec![];
    };
    let mut inner = vec![];
    for cap in f.captures.iter_mut().filter(|c| names.contains(&c.outer)) {
        // A number was copied: a closure keeps a share of the `any`. What a closure changes is the
        // object it holds.
        cap.mode = match cap.mode {
            PassMode::Copy | PassMode::Owned => PassMode::Owned,
            PassMode::Borrow | PassMode::BorrowMut => PassMode::Borrow,
        };
        // It takes a share of its own whatever it held before, so the name stays what it is for what
        // follows.
        cap.share |= cap.mode == PassMode::Owned;
        for p in f.params.iter_mut().filter(|p| p.local == cap.inner) {
            (p.ty, p.mode) = (any, cap.mode);
        }
        let local = &mut f.body.locals[cap.inner.0 as usize];
        (local.ty, local.mutable) = (any, false);
        inner.push(cap.inner);
    }
    inner
}

struct Loosen<'a> {
    any: TyId,
    names: &'a [LocalId],
    /// The body is an arrow's that holds them.
    held: bool,
    /// The closures the body makes.
    closures: Vec<DefId>,
}

impl VisitMut for Loosen<'_> {
    fn expr(&mut self, e: &mut hir::Expr) {
        match e.kind {
            H::Closure(c) => self.closures.push(c),
            H::Local(l, _) if self.held && e.ty != self.any && self.names.contains(&l) => {
                let (any, span) = (self.any, e.span);
                let read = hir::Expr {
                    kind: H::Local(l, UseMode::Borrow),
                    ty: any,
                    span,
                };
                let call = |i, arg| H::Call {
                    callee: Callee::Intrinsic(i),
                    args: vec![arg],
                };
                let share = hir::Expr {
                    kind: call(Intrinsic::Share, read),
                    ty: any,
                    span,
                };
                e.kind = call(Intrinsic::AnyTo, share);
            }
            _ => {}
        }
    }

    /// The name stays one of its type; the pattern says that an arrow needs the `any`.
    fn pat(&mut self, p: &mut Pat) {
        if matches!(p.kind, PatKind::Binding(l, _) if !self.held && self.names.contains(&l)) {
            p.ty = self.any;
        }
    }
}
