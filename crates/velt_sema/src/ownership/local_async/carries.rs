//! Which values can take a function to another task ([`functions`]). What a task is given is
//! followed back to where it came from, and a value read out of an `any` came from everything the
//! program keeps in one: only a value that can hold a function is worth following. An object of
//! numbers, texts and lists of them holds none, whatever lies beside it in the `any`.
//!
//! An object can be another than its type says: a `Proxy`, whose traps are functions, an object
//! literal with a getter, or a view of an object of another layout. Each is a dynamic value converted
//! to the type. In a program that makes any, a type the program converts such a value to holds
//! functions, and so does all that is read from one ([`Values::hidden`]).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, TyId, TyKind};

use super::graph::{Graph, Node};
use super::types;

/// The classes below each class (`types::subclass_map`).
type Below = FxHashMap<DefId, Vec<DefId>>;

/// Per node of the graph: can a value of its type hold a function?
pub(super) fn functions(cx: &mut Ctx, g: &Graph, below: &Below) -> Vec<bool> {
    let values = Values::new(cx, g, below);
    let mut known = FxHashMap::default();
    (g.nodes.iter().zip(&g.tys).enumerate())
        .map(|(n, (node, &t))| {
            // The graph has `void` for a type it doesn't know: that of what a function without a
            // body gives, and of a value caught in a constant's initializer.
            let untold = match node {
                Node::Ret(d) => !matches!(cx.defs[d.0 as usize], Some(Def::Fn(_))),
                _ => g.caught.contains(&n),
            };
            if untold && t == cx.ty.unit {
                return true;
            }
            *known.entry(t).or_insert_with(|| {
                // (The first asks nothing of the fields, and answers for most types.)
                types::carries_fn(cx, t) && values.holds(cx, t, &mut FxHashSet::default())
            })
        })
        .collect()
}

struct Values<'a> {
    below: &'a Below,
    /// The types whose objects may be another than they say (module docs).
    hidden: FxHashSet<TyId>,
    /// Any object may be: generic code converts to a type of its own.
    all_hidden: bool,
}

impl<'a> Values<'a> {
    fn new(cx: &mut Ctx, g: &Graph, below: &'a Below) -> Self {
        let mut values = Values {
            below,
            hidden: FxHashSet::default(),
            all_hidden: false,
        };
        if g.from_any.is_empty() || !cx.sees_through_objects() {
            return values;
        }
        let mut work: Vec<TyId> = g.from_any.iter().copied().collect();
        while let Some(t) = work.pop() {
            if types::mentions_param(cx, t) {
                values.all_hidden = true;
                return values;
            }
            // A text or a number is what it says.
            let object =
                types::carries_fn(cx, t) || !crate::types::contents(cx.ty.kind(t)).is_empty();
            if object && values.hidden.insert(t) {
                work.extend(values.parts(cx, t));
            }
        }
        values
    }

    /// The types of what a value of type `t` holds, a subclass's fields too.
    fn parts(&self, cx: &mut Ctx, t: TyId) -> Vec<TyId> {
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, args) => {
                let mut parts = match self.std(cx, d) {
                    true => vec![],
                    false => types::adt_parts_below(cx, d, &args, self.subclasses(d)),
                };
                parts.extend(args);
                parts
            }
            k => crate::types::contents(&k),
        }
    }

    fn std(&self, cx: &Ctx, d: DefId) -> bool {
        matches!(&cx.info[d.0 as usize], DefInfo::Adt(a) if cx.scopes[a.module].is_std)
    }

    fn subclasses(&self, d: DefId) -> &'a [DefId] {
        self.below.get(&d).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Can a value of type `t` hold a function, in a field of an object or of one of its subclasses
    /// too? std's objects can (some keep what they are given in memory of their own), but for a
    /// record without accessors and a set that no class extends, which hold what their types say.
    fn holds(&self, cx: &mut Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        if !seen.insert(t) {
            return false;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Array(_) | TyKind::Map(..) | TyKind::Tuple(_) if self.all_hidden => {
                return true;
            }
            TyKind::Array(_) | TyKind::Map(..) | TyKind::Tuple(_) | TyKind::Option(..) => {}
            TyKind::Adt(d, _) => {
                let union = matches!(&cx.info[d.0 as usize], DefInfo::Enum(_));
                let plain = |n: &str| cx.prelude_adt(n) == Some(d);
                let says = plain("Record") && !cx.objects.record_accessors
                    || plain("Set") && self.subclasses(d).is_empty();
                if self.all_hidden && !union || self.std(cx, d) && !says {
                    return true;
                }
                // An object of a subclass is one of this class.
                let below = self.subclasses(d);
                let hidden =
                    |t: &TyId| matches!(cx.ty.kind(*t), TyKind::Adt(s, _) if below.contains(s));
                if !below.is_empty() && self.hidden.iter().any(hidden) {
                    return true;
                }
            }
            _ => return types::carries_fn(cx, t),
        }
        types::is_dynamic(cx, t)
            || self.hidden.contains(&t)
            || (self.parts(cx, t).into_iter()).any(|p| self.holds(cx, p, seen))
    }
}
