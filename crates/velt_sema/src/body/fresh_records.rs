//! Writes through a local that only ever holds records the function makes (#379). A keyed write
//! `r[k] = v` or `delete r[k]` through a record of `any` or `unknown` values may be a write to an
//! object an `any` held, through a view of it (`expr/record_call.rs` `note_view_write`), and a
//! write `x[k] = v` or `x.f = v` through an `any` reaches whatever object it holds
//! (`expr/dynamic_write.rs`), so an `Object.freeze` result either may reach is refused
//! (`object_views`). A local whose every value is a new record (`{}`, `{ a: 1, ...s }`,
//! `Object.create(null)`, also as an `any`) or `null` / `undefined` reaches only those records.
//! Writes through a local wait on the frame (`Frame::view_writes`) until its body is checked, and
//! only those through other locals count.
//!
//! A local qualifies when it is declared by a plain `let`/`const` in this body (not a parameter,
//! a pattern's binding or a capture), every initializer and assignment of it gives a new record
//! or `null`, and no closure captures it (a closure could assign it, or it could be read there
//! while another function changes what it holds).

use rustc_hash::FxHashSet;

use velt_common::Span;

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, Callee, Def, ExprKind as H, Intrinsic, LocalId, StmtKind as S};
use crate::object_copies::Write;
use crate::visit::{self, VisitMut};

/// The local `obj` reads plainly (also narrowed from `T | null`), if any.
pub(crate) fn plain_local(obj: &hir::Expr) -> Option<LocalId> {
    match &obj.kind {
        H::Local(l, _) => Some(*l),
        H::UnwrapSome(x, _) => match &x.kind {
            H::Local(l, _) => Some(*l),
            _ => None,
        },
        _ => None,
    }
}

impl FnCx<'_, '_> {
    /// The writes through `obj` recorded at `at` since there were `before` writes: they wait on
    /// the frame when `obj` is a local of a body that publishes them (module docs). Others
    /// recorded meanwhile (a write in the key's expression) stay.
    pub(crate) fn defer_writes_through(&mut self, obj: &hir::Expr, before: usize, at: Span) {
        let Some(l) = plain_local(obj).filter(|_| self.f.defers_view_writes) else {
            return;
        };
        let writes = &mut self.cx.object_copies.writes;
        if writes.len() <= before {
            return;
        }
        let (ours, others): (Vec<Write>, Vec<Write>) =
            (writes.split_off(before).into_iter()).partition(|w| w.span == at);
        writes.extend(others);
        self.f.view_writes.extend(ours.into_iter().map(|w| (l, w)));
    }
}

/// Publish the writes `pending` of a body (`block`) to the program's writes, but those through a
/// local holding only new records (module docs).
pub(crate) fn publish(cx: &mut Ctx, block: &mut hir::Block, pending: Vec<(LocalId, Write)>) {
    if pending.is_empty() {
        return;
    }
    let candidates: FxHashSet<LocalId> = pending.iter().map(|(l, _)| *l).collect();
    let fresh = fresh_locals(cx, block, &candidates);
    for (l, w) in pending {
        if !fresh.contains(&l) {
            cx.object_copies.writes.push(w);
        }
    }
}

/// Of `candidates`, the locals of `block` that only ever hold new records (module docs).
fn fresh_locals(
    cx: &Ctx,
    block: &mut hir::Block,
    candidates: &FxHashSet<LocalId>,
) -> FxHashSet<LocalId> {
    let record = cx.prelude_adt("Record");
    let mut walk = Walk {
        cx,
        record,
        candidates,
        declared: FxHashSet::default(),
        spoiled: FxHashSet::default(),
    };
    visit::block(block, &mut walk);
    let Walk {
        declared, spoiled, ..
    } = walk;
    (declared.difference(&spoiled)).copied().collect()
}

struct Walk<'a, 'c> {
    cx: &'a Ctx<'c>,
    record: Option<hir::DefId>,
    candidates: &'a FxHashSet<LocalId>,
    /// Declared by a `let` whose value (if any) is a new record or `null`.
    declared: FxHashSet<LocalId>,
    /// Given another value, declared otherwise, or captured.
    spoiled: FxHashSet<LocalId>,
}

impl Walk<'_, '_> {
    /// Is `e` a new record (a record literal's block, `expr/record_literal.rs`, or the empty
    /// record its temporary starts as) or `null`?
    fn fresh(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            H::Lit(hir::Lit::Null) => true,
            H::WrapSome(x) => self.fresh(x),
            H::New { def, .. } => Some(*def) == self.record,
            // Converted to an `any` (`const o: any = Object.create(null)`): the same record.
            H::ToDyn { expr, .. } => self.fresh(expr),
            H::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo | Intrinsic::Share),
                args,
            } if args.len() == 1 => self.fresh(&args[0]),
            H::Block(b) => {
                let (Some(first), Some(value)) = (b.stmts.first(), &b.value) else {
                    return false;
                };
                let S::Let {
                    local: t,
                    init: Some(init),
                } = &first.kind
                else {
                    return false;
                };
                self.fresh(init) && matches!(&value.kind, H::Local(x, _) if x == t)
            }
            _ => false,
        }
    }

    /// The candidate `place` is, when it is one plainly (not a part of one).
    fn target(&self, place: &hir::Expr) -> Option<LocalId> {
        match &place.kind {
            H::Local(l, _) if self.candidates.contains(l) => Some(*l),
            _ => None,
        }
    }
}

impl VisitMut for Walk<'_, '_> {
    fn stmt(&mut self, s: &mut hir::Stmt) {
        match &s.kind {
            S::Let { local, init } if self.candidates.contains(local) => {
                match init.as_ref().is_none_or(|e| self.fresh(e)) {
                    true => self.declared.insert(*local),
                    false => self.spoiled.insert(*local),
                };
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut hir::Expr) {
        match &e.kind {
            H::Assign { place, value } => {
                if let Some(l) = self.target(place) {
                    if !self.fresh(value) {
                        self.spoiled.insert(l);
                    }
                }
            }
            H::CompoundAssign { place, value, .. } => {
                if let Some(l) = self.target(place) {
                    if !self.fresh(value) {
                        self.spoiled.insert(l);
                    }
                }
            }
            H::Closure(def) => {
                if let Some(Some(Def::Fn(f))) = self.cx.defs.get(def.0 as usize) {
                    for c in &f.captures {
                        if self.candidates.contains(&c.outer) {
                            self.spoiled.insert(c.outer);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn pat(&mut self, p: &mut hir::Pat) {
        // A binding of a pattern is not a plain `let`: never fresh (the walk visits each
        // sub-pattern itself).
        let bound = match &p.kind {
            hir::PatKind::Binding(l, _) => Some(*l),
            hir::PatKind::Array { rest: Some(l), .. } => Some(*l),
            _ => None,
        };
        if let Some(l) = bound.filter(|l| self.candidates.contains(l)) {
            self.spoiled.insert(l);
        }
    }
}
