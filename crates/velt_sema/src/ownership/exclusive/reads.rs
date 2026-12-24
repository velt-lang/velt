//! Does a closure only read what it captured? Then nothing changes the object through that
//! capture, whatever else the closure may write (`overlap::share_written`): another variable
//! that is the same object was given with it to a call, which shares one of the two there.
//!
//! Read is a number or text of it, a length, and giving it to a known function that only reads
//! it in turn. Anything else may keep it, give it back or hand it to a writer.

use rustc_hash::FxHashSet;

use super::stores::{primitive, runs_methods, Stores};
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, UseMode};
use crate::visit_ref::{self, Visit};

/// How many calls deep a value is followed; past that it counts as not only read.
const MAX_DEPTH: u32 = 6;

/// Does closure `c` only read its capture of `outer`?
pub(super) fn only_reads(cx: &Ctx, stores: &Stores, c: DefId, outer: LocalId) -> bool {
    closure_reads(cx, stores, c, outer, 0)
}

fn closure_reads(cx: &Ctx, stores: &Stores, c: DefId, outer: LocalId, depth: u32) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return false;
    };
    (f.captures.iter())
        .filter(|k| k.outer == outer)
        .all(|k| body_reads(cx, stores, f, k.inner, depth))
}

/// Does the body of `f` only read its local `inner`?
fn body_reads(cx: &Ctx, stores: &Stores, f: &FnDef, inner: LocalId, depth: u32) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let mut v = Uses {
        cx,
        stores,
        inner,
        depth,
        read: FxHashSet::default(),
        only_reads: true,
    };
    visit_ref::block(&f.body.block, &mut v);
    v.only_reads
}

struct Uses<'a, 'm> {
    cx: &'a Ctx<'m>,
    stores: &'a Stores,
    inner: LocalId,
    depth: u32,
    /// The uses of the local found to be reads.
    read: FxHashSet<*const Expr>,
    only_reads: bool,
}

impl Uses<'_, '_> {
    /// The use of the local that place `e` is, or is a part of, where it is borrowed to be read.
    fn root(&self, e: &Expr) -> Option<*const Expr> {
        let changes = |m: &UseMode| matches!(m, UseMode::BorrowMut | UseMode::Move);
        let mut p = e;
        loop {
            p = match &p.kind {
                E::Local(_, m)
                | E::Field { mode: m, .. }
                | E::Index { mode: m, .. }
                | E::UnwrapSome(_, m)
                | E::UnwrapVariant { mode: m, .. }
                    if changes(m) =>
                {
                    return None
                }
                E::Local(l, _) if *l == self.inner => return Some(p as *const Expr),
                E::Field { base, .. }
                | E::Index { base, .. }
                | E::UnwrapSome(base, _)
                | E::UnwrapVariant { expr: base, .. }
                | E::Downcast(base)
                | E::Upcast(base) => base,
                _ => return None,
            };
        }
    }

    /// Does every one of `callees` only read its argument `i`? A generated function's own body is
    /// empty: the ones generated for its instances run (`JSON.stringify` calls a `toJSON`).
    fn callee_reads(&self, callees: &[DefId], i: usize) -> bool {
        let mut bodies = vec![];
        for d in callees {
            match self.stores.generated.get(d) {
                Some(own) => bodies.extend(own),
                None if self.cx.fn_info(*d).generator.is_some() => return false,
                None => bodies.push(d),
            }
        }
        bodies
            .into_iter()
            .all(|d| match &self.cx.defs[d.0 as usize] {
                Some(Def::Fn(g)) => (g.params.get(g.captures.len() + i))
                    .is_some_and(|p| body_reads(self.cx, self.stores, g, p.local, self.depth + 1)),
                _ => false,
            })
    }
}

impl Visit for Uses<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        if !self.only_reads {
            return;
        }
        let cx = self.cx;
        match &e.kind {
            // A number assigned by index may be the one past the last, which moves the others.
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                self.only_reads = self.root(place).is_none();
            }
            E::Closure(d) => {
                self.only_reads = closure_reads(cx, self.stores, *d, self.inner, self.depth + 1);
            }
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => {
                // What it gives back may be a part of what it is given.
                if primitive(cx, e.ty) && !args.iter().any(|a| runs_methods(cx, *i, a)) {
                    let roots: Vec<_> = args.iter().filter_map(|a| self.root(a)).collect();
                    self.read.extend(roots);
                }
            }
            E::Call { callee, args } => {
                let used: Vec<_> = (args.iter().enumerate())
                    .filter_map(|(i, a)| Some((i, self.root(a)?)))
                    .collect();
                if used.is_empty() {
                    return;
                }
                if let Some(ds) = self.stores.callees(cx, callee, args) {
                    for (i, root) in used {
                        if self.callee_reads(&ds, i) {
                            self.read.insert(root);
                        }
                    }
                }
            }
            E::Field { .. } | E::Index { .. } if primitive(cx, e.ty) => {
                self.read.extend(self.root(e));
            }
            E::Local(l, _) if *l == self.inner && !self.read.contains(&(e as *const Expr)) => {
                self.only_reads = false;
            }
            _ => {}
        }
    }
}
