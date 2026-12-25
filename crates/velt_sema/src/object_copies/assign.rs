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

#[cfg(test)]
mod tests {
    use super::Copy;
    use crate::hir::TyId;
    use crate::units::codec::{Codec, Reader, Writer};
    use velt_common::{FileId, Span};

    fn copy(assign: bool) -> Copy {
        Copy {
            from: TyId(11),
            to: TyId(12),
            fields: vec!["a".into(), "b".into()],
            absent: vec!["c".into()],
            span: Span::new(FileId(3), 4, 9),
            source: Some("o".into()),
            fresh: false,
            in_order: true,
            generic: true,
            record: false,
            assign,
            literal: !assign,
            callees: vec![],
        }
    }

    /// An `Object.assign` copy (`assign: true`, which std's unit never holds) and an ordinary one
    /// come back from a unit as they were: the flag, and every field after it.
    #[test]
    fn an_assign_copy_reads_back_from_a_unit() {
        let copies = [copy(true), copy(false)];
        let mut w = Writer::new();
        for c in &copies {
            c.enc(&mut w);
        }
        let (bytes, files) = w.finish();
        let mut r = Reader::new(&bytes, &files);
        for want in &copies {
            let got = Copy::dec(&mut r);
            assert_eq!((got.assign, got.literal), (want.assign, want.literal));
            assert_eq!((got.from, got.to), (want.from, want.to));
            assert_eq!((&got.fields, &got.absent), (&want.fields, &want.absent));
            assert_eq!((got.span, &got.source), (want.span, &want.source));
            assert_eq!(
                (got.fresh, got.in_order, got.generic, got.record),
                (want.fresh, want.in_order, want.generic, want.record)
            );
        }
        assert!(r.done(), "every byte read");
        // The flag is in the bytes (a field left out of `codec.rs`'s list doesn't build).
        let bytes_of = |c: &Copy| {
            let mut w = Writer::new();
            c.enc(&mut w);
            w.finish().0
        };
        assert_ne!(bytes_of(&copies[0]), bytes_of(&copies[1]));
    }
}
