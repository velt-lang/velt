//! Object types intersected with a record (`{ server?: boolean } & Record<string, unknown>`):
//! the record viewed with the object types' members, as an index signature next to named members
//! is (`crate::index_signatures`).

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// `{ server?: boolean } & Record<string, unknown>`: object types and one record
    /// are the record viewed with the object types' members, as `{ server?: boolean; [k: string]:
    /// unknown }` is (`crate::index_signatures`). `None` for other operands. None too where
    /// a member's type is not one of the record's values; an interface's is reported.
    pub(super) fn record_intersection(
        &mut self,
        operands: &[(TyId, Span)],
        module: usize,
        span: Span,
    ) -> Option<TyId> {
        let record = self.prelude_adt("Record")?;
        let is_record = |cx: &Self, t: TyId| {
            matches!(cx.ty.kind(t), TyKind::Adt(d, a) if *d == record
            && a.first() == Some(&cx.ty.str_))
        };
        // A record viewed with members already is its record and those members.
        let mut parts: Vec<TyId> = vec![];
        for &(o, _) in operands {
            match self.record_view(o) {
                Some((base, tag)) => parts.extend([base, tag]),
                None => parts.push(o),
            }
        }
        let (mut records, objects): (Vec<TyId>, Vec<TyId>) =
            parts.into_iter().partition(|&o| is_record(self, o));
        records.dedup();
        let [base] = records[..] else {
            return None;
        };
        if objects.is_empty() || !objects.iter().all(|&o| self.is_object_type(o)) {
            return None;
        }
        let mut tag = objects[0];
        for &o in &objects[1..] {
            tag = self.meet(tag, o, module, 1).ok()?;
        }
        let v = match self.ty.kind(base) {
            TyKind::Adt(_, a) => a[1],
            _ => return None,
        };
        let misfits = self.named_member_misfits(tag, v);
        // An interface's members (`crate::record_interfaces` gives them the span of the whole)
        // must be values of the record (TS2411). TypeScript takes an intersection's as they
        // are, which a record can't hold here.
        if !misfits.is_empty() && operands.iter().all(|(_, s)| *s != span) {
            return None;
        }
        for (name, read) in &misfits {
            let at = self.written_field(tag, name).unwrap_or(span);
            self.named_member_misfit(name, *read, v, at);
        }
        if !misfits.is_empty() {
            return Some(self.ty.error);
        }
        Some(self.record_view_type(base, tag, module, span))
    }
}
