//! The orders an object's keys are written in, as sema sees them, for lowering's key order
//! (`hir::Program::key_orders`, #1593): a literal's own order, a spread's keys in their
//! source's order, and the assignments that make a type keep its declaration order.
//!
//! Code a source generator wrote notes none of them: it is checked after the generator model
//! (`generated::model`) took the program's orders, which `JSON.stringify`'s writers follow, so
//! lowering must merge the same ones (std's JSON reader builds a parsed object with a literal in
//! declaration order and assigns its optional fields).

use velt_common::Span;

use crate::body::FnCx;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, Intrinsic, TyId, TyKind};

/// A part of a spread literal, in order ([`FnCx::note_spread_plan`]).
pub(crate) enum PlanItem {
    /// A key written (`k: v`, `k`).
    Key(String),
    /// A source's keys, with the index of the source field each reads.
    Source(DefId, Vec<(String, u32)>),
}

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

    /// The plan's sources a spread's `fields` (key, value, source) read: per source type, its
    /// keys and the index of the source field each reads.
    pub(super) fn plan_sources<T>(&self, fields: &[(String, hir::Expr, T)]) -> Vec<PlanItem> {
        let mut out: Vec<(DefId, Vec<(String, u32)>)> = vec![];
        for (n, h, _) in fields {
            let Some((d, j)) = self.source_field(h) else {
                continue;
            };
            match out.iter_mut().find(|(s, _)| *s == d) {
                Some((_, keys)) => keys.push((n.clone(), j)),
                None => out.push((d, vec![(n.clone(), j)])),
            }
        }
        out.into_iter()
            .map(|(d, k)| PlanItem::Source(d, k))
            .collect()
    }

    /// The order the keys of `{ ...a, k: v }` (of type `ty`, at `span`) are added in, its
    /// `plan`: each source's keys in the order its object lists them, a key written in its
    /// place, a key added again keeping the place it was added at, as in JavaScript (#1593). A
    /// `crate::key_order::SPREAD_PLAN` entry for the type (whose order follows its sources', or
    /// is each object's own when a source's is), and the same for the literal at `span`, from
    /// which lowering builds the word of an object that carries its own.
    pub(super) fn note_spread_plan(&mut self, ty: TyId, plan: &[PlanItem], span: Span) {
        use crate::key_order::{PLAN_SOURCE, SPREAD_PLAN};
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
        if fields.len() < 2 || self.cx.adt(r).is_some_and(|a| a.kind == AdtKind::Class) {
            return;
        }
        let at = |name: &str| fields.iter().position(|f| f.name == name).map(|i| i as u32);
        let mut out = vec![SPREAD_PLAN];
        for item in plan {
            match item {
                PlanItem::Key(n) => out.extend(at(n)),
                PlanItem::Source(d, keys) => {
                    let pairs: Vec<u32> = (keys.iter())
                        .filter_map(|(n, j)| Some([at(n)?, *j]))
                        .flatten()
                        .collect();
                    if !pairs.is_empty() {
                        out.extend([PLAN_SOURCE, d.0, pairs.len() as u32 / 2]);
                        out.extend(pairs);
                    }
                }
            }
        }
        self.cx.literal_orders.push((span, out.clone()));
        self.cx.key_orders.push((r, out));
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
