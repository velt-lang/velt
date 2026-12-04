//! The orders an object's keys are written in, as sema sees them, for lowering's key order
//! (`hir::Program::key_orders`, #1593): a literal's own order, a spread's keys in their
//! source's order, and the assignments that make a type keep its declaration order.
//!
//! Code a source generator wrote notes none of them: it is checked after the generator model
//! (`generated::model`) took the program's orders, which `JSON.stringify`'s writers follow, so
//! lowering must merge the same ones (std's JSON reader builds a parsed object with a literal in
//! declaration order and assigns its optional fields).

use crate::body::FnCx;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, Intrinsic, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The struct or object type field `h` reads (a spread's read of its source), as
    /// `(type, field index)`.
    pub(super) fn source_field(&self, h: &hir::Expr) -> Option<(DefId, u32)> {
        let h = match &h.kind {
            // A borrowed field is shared (`field_read`).
            H::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            _ => h,
        };
        let H::Field { base, index, .. } = &h.kind else {
            return None;
        };
        let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
            return None;
        };
        let a = self.cx.adt(*d)?;
        (a.kind != AdtKind::Class).then_some((*d, *index))
    }

    /// The order the keys of `{ ...a, ... }` (of type `ty`, keys `names` in the order written)
    /// come in: those a spread added first follow the order of their source's keys, which
    /// lowering knows (`hir::Program::key_orders`, #1593): `[u32::MAX - 1, source, (index in
    /// `ty`, index in the source)...]` per source.
    pub(super) fn note_spread_order(
        &mut self,
        ty: TyId,
        names: &[String],
        first: &[(String, (DefId, u32))],
    ) {
        if self.in_generated_code() {
            return;
        }
        let TyKind::Adt(r, _) = self.cx.ty.kind(ty) else {
            return;
        };
        let r = *r;
        let Some(fields) = self.cx.adt(r).map(|a| a.fields.clone()) else {
            return;
        };
        if fields.len() < 2 || first.is_empty() {
            return;
        }
        let mut by_source: Vec<(DefId, Vec<u32>)> = vec![];
        for name in names {
            let Some((_, (d, j))) = first.iter().find(|(n, _)| n == name) else {
                continue;
            };
            let Some(k) = fields.iter().position(|f| f.name == *name) else {
                continue;
            };
            match by_source.iter_mut().find(|(s, _)| s == d) {
                Some((_, pairs)) => pairs.extend([k as u32, *j]),
                None => by_source.push((*d, vec![k as u32, *j])),
            }
        }
        for (d, pairs) in by_source {
            let mut order = vec![u32::MAX - 1, d.0];
            order.extend(pairs);
            self.cx.key_orders.push((r, order));
        }
    }

    /// A spread into struct or object type `d` (`n` fields): the keys it adds come in its
    /// source's order, so the type keeps its declaration order (`crate::key_order::SPREAD_FILL`).
    pub(super) fn note_spread_fill(&mut self, d: DefId, n: usize) {
        if n > 1 && !self.in_generated_code() {
            let fill = crate::key_order::SPREAD_FILL.to_vec();
            self.cx.key_orders.push((d, fill));
        }
    }

    /// An assignment of an optional field of a struct or object type (`b.p = 2`, a `delete`):
    /// an absent key that becomes present goes last, so the type keeps its declaration order
    /// (`hir::Program::key_orders`, #1593). Code the compiler makes (a spread's presence
    /// writes) builds its assignments without this.
    pub(super) fn note_optional_write(&mut self, place: &hir::Expr) {
        if self.in_generated_code() {
            return;
        }
        let mut p = place;
        // A narrowed or cast place assigns the field under it.
        while let H::UnwrapSome(x, _) | H::UnwrapVariant { expr: x, .. } | H::Downcast(x) = &p.kind
        {
            p = x;
        }
        let H::Field { base, index, .. } = &p.kind else {
            return;
        };
        let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
            return;
        };
        let d = *d;
        let Some(a) = self.cx.adt(d) else {
            return;
        };
        let optional = (a.fields.get(*index as usize)).is_some_and(|f| f.optional);
        if optional && a.kind != AdtKind::Class {
            self.cx.key_orders.push((d, vec![u32::MAX]));
        }
    }

    /// The order a literal of struct or object type `d` (`n` fields) writes its keys in, as
    /// field indices (`written`): lowering lists the type's keys in the order its literals
    /// agree on, and a literal at `at` of a type whose objects carry their own order stores its
    /// own (`hir::Program::literal_orders`) when that is not the declaration order of all `n`.
    pub(super) fn note_literal_order(
        &mut self,
        d: DefId,
        n: usize,
        written: Vec<u32>,
        at: Option<velt_common::Span>,
    ) {
        if n > 1 && !self.in_generated_code() {
            if let Some(at) = at.filter(|_| written.len() < n || !written.is_sorted()) {
                self.cx.literal_orders.push((at, written.clone()));
            }
            self.cx.key_orders.push((d, written));
        }
    }

    /// Is this body a generated module's (module docs)?
    fn in_generated_code(&self) -> bool {
        self.cx.is_generated_module(self.module)
    }
}
