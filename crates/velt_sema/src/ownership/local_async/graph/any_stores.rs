//! Which fields of a function type a store in a member of an `any` (`x.key = f`) may be one of.
//!
//! By the name, as far as it is known, and by the object: where the graph shows every conversion
//! into a dynamic type that `x` comes from (`const x: any = k`, `put(k, "a", f)` of a `put(o: any,
//! …)`), it is an object of one of the types converted there, and a class's object has the fields of
//! its class and of those below it. Where anything on the way isn't shown (an element, a member of
//! another `any`, a parameter an unknown call feeds), it may be any object.

use rustc_hash::{FxHashMap, FxHashSet};

use super::dynamic::{is_param, untraced_seed};
use super::fn_fields::never_called;
use super::{field_key, FieldKey, Graph, Node};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// What a store in a member of an `any` puts where.
pub(super) struct Stored {
    /// The value's node.
    pub value: usize,
    name: Option<String>,
    /// The objects it may be stored in; `None`: any at all.
    into: Option<Objects>,
}

#[derive(Default)]
struct Objects {
    /// The fields the classes among them have.
    fields: FxHashSet<FieldKey>,
    /// One may be of an object type.
    plain: bool,
}

impl Stored {
    /// May it be a store in any object with a field of that name?
    pub(super) fn in_any_object(&self) -> bool {
        self.into.is_none()
    }

    /// May it be a store in the field `key`? Always, by the name alone, in one of an object type: an
    /// object of a class may be seen as one.
    pub(super) fn may_be(&self, key: &FieldKey) -> bool {
        let named = self.name.as_ref().is_none_or(|n| n == key.name());
        let in_class = |o: &Objects| o.plain || o.fields.contains(key);
        named && (matches!(key, FieldKey::Name(_)) || self.into.as_ref().is_none_or(in_class))
    }
}

/// The program's stores in members of an `any`; `below`: the classes right below each.
pub(super) fn stored(cx: &Ctx, g: &Graph, below: &FxHashMap<DefId, Vec<DefId>>) -> Vec<Stored> {
    (g.any_stores.iter())
        .map(|s| Stored {
            value: s.value,
            name: s.key.clone(),
            into: objects(cx, g, below, s.object),
        })
        .collect()
}

/// The objects node `n`, of a dynamic type, may be; `None` where the graph doesn't show it.
fn objects(cx: &Ctx, g: &Graph, below: &FxHashMap<DefId, Vec<DefId>>, n: usize) -> Option<Objects> {
    let (mut out, mut of) = (Objects::default(), FxHashSet::default());
    let (mut seen, mut work) = (FxHashSet::default(), vec![n]);
    while let Some(m) = work.pop() {
        if !seen.insert(m) {
            continue;
        }
        if let Node::Dyn(k) = g.nodes[m] {
            let d = class_or_object(cx, g.dynamic[k as usize].from)?;
            match &cx.info[d.0 as usize] {
                DefInfo::Adt(a) if a.kind == AdtKind::Class => {
                    let mut classes = vec![d];
                    while let Some(d) = classes.pop() {
                        if of.insert(d) {
                            out.fields.extend(fields_of(cx, d));
                            classes.extend(below.get(&d).into_iter().flatten());
                        }
                    }
                }
                _ => out.plain = true,
            }
            continue;
        }
        let shown = match g.nodes[m] {
            Node::Local(d, l) if is_param(cx, d, l) => {
                // No object is in a parameter of a function nothing calls.
                if never_called(cx, g, &g.nodes[m]) {
                    continue;
                }
                called_by_name(cx, g, d)
            }
            Node::Local(..) => true,
            Node::Ret(d) => called_by_name(cx, g, d),
            Node::UntypedCallee(_) => true,
            _ => false,
        };
        if !shown || g.unknown[m] || g.std_given.contains(&m) || untraced_seed(cx, g, m) {
            return None;
        }
        work.extend(g.srcs[m].iter().map(|&(s, _)| s));
    }
    Some(out)
}

/// Is `d` a function of its own that is called by name, each call with its arguments and its result shown
/// (`Held::direct`; one used as a value is told by [`untraced_seed`])? A method may be called through an
/// interface, a base class or an `any`, a closure wherever it goes.
fn called_by_name(cx: &Ctx, g: &Graph, d: DefId) -> bool {
    let free = cx.try_fn(d).is_some_and(|f| f.kind == FnKind::Free);
    free && g.held.direct.get(&d) == Some(&true)
}

/// The class, struct or object type `t` is, or `T | null` or a `shared` handle of one.
fn class_or_object(cx: &Ctx, mut t: TyId) -> Option<DefId> {
    loop {
        match cx.ty.kind(t) {
            TyKind::Option(x, _) | TyKind::Shared(x) => t = *x,
            TyKind::Adt(d, _) => return Some(*d),
            _ => return None,
        }
    }
}

/// The fields of class `d`, its bases' too.
fn fields_of(cx: &Ctx, d: DefId) -> Vec<FieldKey> {
    let n = cx.adt(d).map_or(0, |a| a.fields.len() as u32);
    (0..n).filter_map(|i| field_key(cx, d, i)).collect()
}
