//! A copy that is copied again, to a type with a field the first left out (#7055): `A { a?, b? }` given
//! as a `B { b? }`, which is given as a `C { b?, a? }`. Node hands on the one object, and `c.a` is there;
//! the second copy finds no `a` in what it copies. Nothing else shows it: the field is optional in `C`,
//! so it reads as `undefined`.
//!
//! The value is followed ([`way::follow`]), from the copy that leaves the field out into the constant or the
//! parameter it is given to, and on from there, only over what runs each time the function does. It is an
//! error where the program reads the field of what the last copy made, prints it, serializes it or lists its
//! keys. Where the way can't be followed (into a field, an array, a branch), nothing is said: the types alone
//! can't tell whether the values meet. Nor where the program takes the field away from an object of the first
//! type, or writes it on the way.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use super::{derived, one_type, with_notes, Copy, Seen, Write};
use crate::ctx::Ctx;
use crate::hir::TyId;

mod way;
use way::Missed;

/// Reports the copies some of whose fields a later one misses. `views`: the conversions that are views of
/// the one object by now, by place and type; `flagged`: those reported already.
pub(super) fn check(
    cx: &mut Ctx,
    copies: &[Copy],
    (views, flagged): (&FxHashSet<(Span, TyId)>, &mut [bool]),
    (seen, writes): (&[(TyId, Span, Seen)], &[Write]),
) {
    // Few conversions leave an optional field absent that their source lacks.
    let later: FxHashSet<&String> = (copies.iter().filter(|c| !c.record))
        .flat_map(|c| &c.absent)
        .collect();
    if later.is_empty() {
        return;
    }
    let mut lost = vec![vec![]; copies.len()];
    for (i, c) in copies.iter().enumerate() {
        if !c.record && !c.literal && !flagged[i] && c.span != Span::DUMMY {
            lost[i] = derived::lost_fields(cx, c);
            lost[i].retain(|f| later.contains(f));
        }
    }
    let missed = way::missed(cx, copies, (&lost, views), seen);
    if missed.is_empty() {
        return;
    }
    let taken = way::taken_away(cx);
    for m in missed {
        let written = |cx: &mut Ctx, w: &Write| {
            let of = |cx: &mut Ctx, t: TyId| w.ty.is_none_or(|w| one_type(cx, w, t, None));
            (w.name == m.field || w.name.is_empty()) && m.held.iter().any(|&t| of(cx, t))
        };
        // The object may not have the field any more when it sets out.
        let from = copies[m.first].from;
        let gone = (taken.iter()).any(|(f, t)| *f == m.field && one_type(cx, *t, from, None));
        if !flagged[m.first] && !gone && !writes.iter().any(|w| written(cx, w)) {
            flagged[m.first] = true;
            report(cx, &copies[m.first], &copies[m.last], &m);
        }
    }
}

fn report(cx: &mut Ctx, c: &Copy, last: &Copy, m: &Missed) {
    cx.object_copies.left_out.note_refused(c);
    let (from, to, then) = (cx.display(c.from), cx.display(c.to), cx.display(last.to));
    let field = cx.shown_name(&m.field).to_string();
    let d = Diagnostic::error(
        format!(
            "a value of type `{from}` converts to `{to}` by copying its fields, which leaves out `{field}`; it is converted to `{then}` later, and `{field}` is used there: Node would find it"
        ),
        c.span,
    )
    .with_label(last.span, format!("`{field}` is `undefined` from here on"));
    let d = with_notes(cx, d, c).with_note(format!(
        "or declare `{field}` in `{to}` as optional, so that the copy keeps it"
    ));
    let d = cx.with_layout_note(d, c.to);
    cx.error(d);
}
