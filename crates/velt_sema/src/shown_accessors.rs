//! The accessor properties `console.log("%o", x)` shows for a class instance
//! (`hir::AdtDef::accessors`): Node's `showHidden` lists the accessors of a non-builtin prototype
//! chain after the object's own properties, `[f]: [Getter/Setter]`. The class's own come first,
//! then each base class's, each class's in declaration order, a name once, from the nearest
//! [`PROTOTYPE_LEVELS`] classes, as Node walks no further. A std class is a
//! builtin there, as Node leaves out the accessors of its own prototypes (`length` of a
//! `Uint8Array`); static, `#` and abstract accessors are no prototype properties. An accessor
//! named like one of the instance's fields (its class's or a base class's) is left out, as Node
//! skips a prototype's key the object already shows.

use crate::ctx::Ctx;
use crate::hir::{AccessorDef, AdtKind, DefId, TyKind};

/// How many prototypes Node's `showHidden` lists the accessors of (`addPrototypeProperties` in
/// lib/internal/util/inspect.js): a class's, its base's and that one's base's.
const PROTOTYPE_LEVELS: usize = 3;

/// The accessors a `%o` of a class `d` value lists.
pub(crate) fn shown_accessors(cx: &Ctx, d: DefId) -> Vec<AccessorDef> {
    let mut out: Vec<AccessorDef> = vec![];
    // The instance's own keys: every field, the base classes' first.
    let fields: Vec<&str> = cx.adt(d).map_or(vec![], |a| {
        (a.fields.iter().map(|f| f.name.as_str()))
            .filter(|n| !n.starts_with('#'))
            .collect()
    });
    let mut at = Some(d);
    for _ in 0..PROTOTYPE_LEVELS {
        let Some(c) = at else {
            break;
        };
        let Some(a) = cx.adt(c) else {
            break;
        };
        if a.kind != AdtKind::Class || cx.scopes[a.module].is_std {
            break;
        }
        let before = out.len();
        let decl = a.decl.get();
        let members = decl.iter().flat_map(|decl| decl.methods.iter());
        for m in members.filter(|m| !m.is_static && !m.is_abstract) {
            if !(m.is_getter || m.is_setter) {
                continue;
            }
            let name = &m.decl.sig.name.name;
            let shown = out[..before].iter().any(|x| x.name == *name);
            if name.starts_with('#') || shown || fields.contains(&name.as_str()) {
                continue;
            }
            match out[before..].iter_mut().find(|x| x.name == *name) {
                Some(x) => {
                    x.get |= m.is_getter;
                    x.set |= m.is_setter;
                }
                None => out.push(AccessorDef {
                    name: name.clone(),
                    get: m.is_getter,
                    set: m.is_setter,
                }),
            }
        }
        at = a.base.and_then(|b| match cx.ty.kind(b) {
            TyKind::Adt(bd, _) => Some(*bd),
            _ => None,
        });
    }
    out
}
