//! What the checks of values handed to a task read of a literal's value, for an edit of literals alone
//! (`crate::kept_literals`), which doesn't run them again: `c.id = 1` is no change where that is the
//! value `id` has (`super::flow`'s `same`), and `c.id = 2` is one.

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnDef};

use super::super::changes::in_library;
use super::flow::{own_values, sets_field_of, starts_differ};
use super::handed_over::hands_over;

/// Function `d` was `was` and is `now`, with other literals alone: may a check of what the program
/// hands to a task answer differently? `cx`: the program's bodies as they are now. `edited`: the
/// functions edited with it, by either version's body.
pub(crate) fn literals_tell<'b>(
    cx: &Ctx,
    d: DefId,
    (was, now): (&FnDef, &FnDef),
    mut edited: impl Iterator<Item = (DefId, &'b FnDef)>,
) -> bool {
    let (was, now) = (&was.body.block, &now.body.block);
    let bodies = || {
        (0..cx.defs.len()).filter_map(|i| {
            let of = DefId(i as u32);
            match (&cx.defs[i], in_library(cx, of)) {
                (Some(Def::Fn(f)), false) => Some((of, &f.body.block)),
                _ => None,
            }
        })
    };
    let others = bodies().filter(|(of, _)| *of != d).map(|(_, b)| b);
    let ctor = cx
        .try_fn(d)
        .is_some_and(|f| f.kind == crate::defs::FnKind::Ctor);
    let differ = own_values(cx, d, was) != own_values(cx, d, now)
        || ctor
            // Both sides of a comparison may be others: which were equal isn't asked.
            && (edited.any(|(of, f)| of != d && sets_field_of(cx, d, &f.body.block))
                || starts_differ(cx, d, (was, now), others));
    // Last: it reads the whole program.
    differ && bodies().any(|(_, b)| hands_over(cx, b))
}
