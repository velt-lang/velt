//! The containers an adapter passes as copies (`iface_adapt`): `unknown[]`, `Map<unknown, unknown>` and
//! `Set<unknown>`.

use crate::any::Dynamic;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// A container parameter type the adapter passes as a copy of boxed elements, written back
/// after the call (std/lang/hooks): `unknown[]`, `Map<unknown, unknown>` and
/// `Set<unknown>`, the shapes of a serializer's handler table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::body::expr) enum Container {
    Array,
    Map,
    Set,
}

impl Container {
    /// The prelude helpers making the copy and writing it back.
    pub(in crate::body::expr) fn helpers(self) -> (&'static str, &'static str) {
        use velt_common::std_hook as h;
        match self {
            Container::Array => (h!(unknown_array_in), h!(unknown_array_out)),
            Container::Map => (h!(unknown_map_in), h!(unknown_map_out)),
            Container::Set => (h!(unknown_set_in), h!(unknown_set_out)),
        }
    }
}

/// Is `t` one of the [`Container`] types?
pub(in crate::body::expr) fn container(cx: &Ctx, t: TyId) -> Option<Container> {
    let unknown = |x: TyId| cx.dynamic(x) == Some(Dynamic::Unknown);
    match cx.ty.kind(t) {
        TyKind::Array(e) if unknown(*e) => Some(Container::Array),
        TyKind::Adt(d, args) => {
            let a = cx.adt(*d)?;
            match (a.qual_name.as_str(), args.as_slice()) {
                (velt_common::std_item!(prelude_map, "Map"), [k, v])
                    if unknown(*k) && unknown(*v) =>
                {
                    Some(Container::Map)
                }
                (velt_common::std_item!(collections_set, "Set"), [e]) if unknown(*e) => {
                    Some(Container::Set)
                }
                _ => None,
            }
        }
        _ => None,
    }
}
