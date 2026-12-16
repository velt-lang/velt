//! The looks at the source of an `Object.assign` copy (`Ctx::reduce_assign`, #379) that tell it
//! from Node's object: the copy has fields its source lacks, which Node's source has too.

use super::{Copy, Dynamic, Seen};
use crate::ctx::Ctx;
use crate::hir::TyId;

/// Does look `how` at a value of type `t` show a field of `c`'s source that `c` added: one that
/// shows its fields (printing, serializing, its keys, a spread, a dynamic conversion), or `in`
/// of an added key, of a value that may be the source? `false` for other copies.
pub(super) fn source_seen(
    cx: &mut Ctx,
    c: &Copy,
    t: TyId,
    how: Seen,
    in_keys: &[String],
    looks: &Dynamic,
) -> bool {
    if !crate::generic_spread::adds_fields(c) {
        return false;
    }
    let shows = match how {
        Seen::In(i) | Seen::Read(i) => (cx.public_fields(c.to).iter())
            .any(|f| f.name == in_keys[i as usize] && !c.fields.contains(&f.name)),
        Seen::Identity | Seen::Key | Seen::FromDynamic => false,
        _ => true,
    };
    shows && looks.holds(cx, t, c.from)
}
