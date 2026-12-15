//! What tells one copy from its original ([`verdict`]): a write or a look the program makes,
//! among all of them, or among those inside the bodies a call may run while a copy that only
//! lives during it exists (`super::call_local`).

use rustc_hash::FxHashSet;

use velt_common::Span;

use super::{assigned, compared, record_widen, sees, Copy, Dynamic, Seen, Write};
use crate::ctx::Ctx;
use crate::hir::TyId;

/// The program's writes and looks, as `super::check` collected them.
pub(super) struct Facts<'a> {
    pub record_writes: &'a [(TyId, Span)],
    pub writes: &'a [Write],
    pub seen: &'a [(TyId, Span, Seen)],
    pub in_keys: &'a [String],
    pub looks: &'a Dynamic<'a>,
}

/// What tells a copy from its original, to report.
pub(super) enum Verdict<'a> {
    /// A write to a record a record copy would differ from.
    RecordWrite(Span),
    /// An identity test of a record copy's type: of a record's entries (`of_record`), or of an
    /// object's fields.
    RecordIdentity(TyId, Span, Seen),
    RecordSeen(TyId, Span, Seen),
    /// A write to one of the copied fields.
    Write(&'a Write),
    /// A look at the copy's type.
    Seen(TyId, Span, Seen),
}

/// What tells `c` from its original, if anything does. With `during` (the bodies the call a
/// copy that only lives during it may run), only what runs there, and no identity test.
pub(super) fn verdict<'a>(
    cx: &mut Ctx,
    (c, ci): (&Copy, usize),
    f: &Facts<'a>,
    during: Option<&[Span]>,
) -> Option<Verdict<'a>> {
    let runs = |at: Span| during.is_none_or(|b| super::call_local::inside(at, b));
    // A fresh copy (`moved_copies`) is the one record the program holds: no write or
    // comparison can tell it from an original nothing sees again.
    if c.record && !c.fresh {
        let ws = (f.record_writes, f.writes);
        if let Some(at) = record_widen::written(cx, (c, ci), ws, f.looks, &runs) {
            return Some(Verdict::RecordWrite(at));
        }
        // Identity: the record is another object, which a dynamic value may hold.
        let shown = (f.seen.iter()).filter(|_| during.is_none()).find(|s| {
            matches!(s.2, Seen::Identity | Seen::Key)
                && compared(cx, s.0, &mut FxHashSet::default())
                    .into_iter()
                    .any(|m| cx.dynamic(m).is_some() || record_widen::related_base(cx, m, c.to))
        });
        if let Some(&(t, span, how)) = shown {
            return Some(match record_widen::of_record(cx, c) {
                true => Verdict::RecordIdentity(t, span, how),
                false => Verdict::RecordSeen(t, span, how),
            });
        }
    }
    match during {
        None => {
            if let Some(w) = assigned(cx, (c, ci), f.writes, f.looks) {
                return Some(Verdict::Write(w));
            }
        }
        Some(_) => {
            let at: Vec<usize> = (0..f.writes.len())
                .filter(|&i| runs(f.writes[i].span))
                .collect();
            let kept: Vec<Write> = at.iter().map(|&i| f.writes[i].clone()).collect();
            if let Some(w) = assigned(cx, (c, ci), &kept, f.looks) {
                let i = kept
                    .iter()
                    .position(|k| std::ptr::eq(k, w))
                    .map_or(0, |p| at[p]);
                return Some(Verdict::Write(&f.writes[i]));
            }
        }
    }
    let identity = |s: &&(TyId, Span, Seen)| matches!(s.2, Seen::Identity | Seen::Key);
    (f.seen.iter())
        .filter(|s| during.is_none() || (runs(s.1) && !identity(s)))
        .find(|s| sees(cx, (c, ci), s.0, s.2, f.in_keys, f.looks))
        .map(|&(t, span, how)| Verdict::Seen(t, span, how))
}
