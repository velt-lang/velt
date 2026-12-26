//! The encoding of this module's types in a finished unit (`units::codec`): every field and
//! variant, so a new one fails to build.

use super::left_out::{Apart, LeftOut};
use super::record_views::RecordViews;
use super::repeated::Ends;
use super::*;

crate::units::codec::structs! {
    Copies {
        copies, writes, seen, in_keys, in_optional, null_literals, record_writes, view_casts,
        view_pairs, proxies, dyn_sources, dyn_looks, makes_proxies, trap_proxies, dynamic_records, frozen,
        spread_after, record_views, left_out, defines,
        type_spreads,
    }
    Ends {
        may, ended, known, told,
    }
    RecordViews {
        assumed, found,
    }
    LeftOut {
        apart, made, shown, written, rooms, refused, lost,
    }
    Apart {
        at, written, off, given_up, written_off,
    }
    Copy {
        from, to, fields, absent, span, source, fresh, in_order, generic, record, assign, literal, callees,
    }
    Write {
        ty, name, span, dynamic, checkable, view, iface, holder,
    }
    ViewCast {
        span, from, to, lost,
    }
    Frozen {
        from, to, span, existing, place,
    }
}
crate::units::codec::enums! {
    @fielded Holder {
        0 => Local(f0, f1),
        1 => Global(f0),
    }
    Seen {
        0 => Printed,
        1 => Serialized,
        2 => Keys,
        3 => Identity,
        4 => Spread(f0),
        5 => In(f0),
        6 => FromDynamic,
        7 => Dynamic(f0),
        8 => Key,
        9 => InAny,
        10 => Read(f0),
        11 => ReadAny,
    }
}

/// `Holder` is listed `@fielded`: it ends from zeros, so damaged input ends in it.
#[cfg(test)]
#[test]
fn a_holder_ends_on_damaged_input() {
    assert!(crate::units::codec::ends_from_zeros::<Holder>());
}
