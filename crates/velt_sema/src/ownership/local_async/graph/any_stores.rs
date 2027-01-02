//! Which fields of a function type a store in a member of an `any` (`x.key = f`) may be one of.
//!
//! By the name, as far as it is known, and by the object: where the graph shows every conversion
//! into a dynamic type that `x` comes from (`const x: any = k`, `put(k, "a", f)` of a `put(o: any,
//! …)`), it is an object of one of the types converted there, and a class's object has the fields of
//! its class and of those below it. Where anything on the way isn't shown (an element, a member of
//! another `any`, a parameter an unknown call feeds), it may be any object.

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::{outermost, types};
use super::dynamic::{is_param, untraced_seed};
use super::fn_fields::never_called;
use super::{field_key, AnyStore, FieldKey, Graph, Node};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{AdtKind, Def, DefId, LocalId, TyId, TyKind};

/// What a store in a member of an `any` puts where.
#[derive(Clone, PartialEq)]
pub(super) struct Stored {
    /// The value's node.
    pub value: usize,
    /// May it store one of the program's functions ([`counts`])?
    counts: bool,
    name: Option<String>,
    /// The objects it may be stored in; `None`: any at all.
    into: Option<Objects>,
}

#[derive(Clone, Default, PartialEq)]
struct Objects {
    /// The fields the classes among them have.
    fields: FxHashSet<FieldKey>,
    /// One may be of an object type.
    plain: bool,
}

impl Stored {
    /// A store of `value` in the field `name` (none: not known) of some object.
    pub(super) fn in_any(name: Option<String>, value: usize) -> Stored {
        Stored {
            value,
            counts: true,
            name,
            into: None,
        }
    }

    /// May it be a store in a field `name`?
    pub(super) fn is_named(&self, name: &str) -> bool {
        self.name.as_ref().is_none_or(|n| n == name)
    }

    /// May it be a store in any object with a field of that name?
    pub(super) fn in_any_object(&self) -> bool {
        self.into.is_none()
    }

    /// May it be a store in the field `key`? Always, by the name alone, in one of an object type: an
    /// object of a class may be seen as one.
    pub(super) fn may_be(&self, key: &FieldKey) -> bool {
        let in_class = |o: &Objects| o.plain || o.fields.contains(key);
        self.counts
            && self.is_named(key.name())
            && (matches!(key, FieldKey::Name(_)) || self.into.as_ref().is_none_or(in_class))
    }
}

/// The program's stores in members of an `any`; `below`: the classes right below each.
///
/// Not those that store none of the program's functions ([`no_function`]).
pub(super) fn stored(cx: &Ctx, g: &Graph, below: &FxHashMap<DefId, Vec<DefId>>) -> Vec<Stored> {
    (g.any_stores.iter())
        .map(|s| Stored {
            counts: counts(cx, g, below, s),
            value: s.value,
            name: s.key.clone(),
            into: objects(cx, g, below, s.object),
        })
        .collect()
}

/// May `s` be a store of one of the program's functions in a field of an object?
fn counts(cx: &Ctx, g: &Graph, below: &FxHashMap<DefId, Vec<DefId>>, s: &AnyStore) -> bool {
    let of = outermost(g, s.at);
    !is_one_of(cx, of, IN_CLASSES) && !no_function(cx, g, below, s.value)
}

/// Is `d` in std's code?
fn in_std(cx: &Ctx, d: DefId) -> bool {
    (cx.try_fn(d)).is_some_and(|f| cx.scopes[f.module].is_std)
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
            // What is stored through a proxy goes to its target.
            if cx.prelude_adt("Proxy") == Some(d) {
                return None;
            }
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
    free && g.held.direct.get(&d) == Some(&true) && !g.fn_fields.is_named_outside(d)
}

/// The functions of std the compiler calls for an operation of the program that is a store in the
/// graph where it stands: a member of an `any` (`walk::any_store`), a field of a typed proxy, a field
/// through a view (`FnFields::viewed`), a value put in a record (`FnFields::in_records`). What it hands
/// them is known there, so their parameters hold what std's own code gives them, and nothing else. A new one is one the check of a build refuses
/// programs for that `velt check` accepts until it is here (crates/veltc/tests/check_as_build.rs).
const COMPILER_CALLS: &[(&str, &str)] = &[
    ("lang/hooks/proxy", "anySetKey"),
    ("lang/hooks/proxy", "anySetSym"),
    ("lang/hooks/any_record", "recordViewSetOne"),
    ("lang/hooks/any_record", "recordViewSetRest"),
    ("lang/hooks/any_record", "recordViewSetRestOrThrow"),
];

/// The functions of std that store by position only, and the length: an element has no name
/// (`fn_field_key`).
const OF_ELEMENTS: &[(&str, &str)] = &[("lang/proxy/array", "arraySet")];

/// What a proxy's `set` is given: each caller of it stores the same value itself, in an object that may
/// be a proxy, which is any object ([`objects`]). A write that can't reach a proxy is told from one that
/// can there, not here.
const TOLD_BY_CALLERS: &[(&str, &str)] = &[(
    "lang/proxy",
    concat!("Proxy.", velt_common::std_key!(proxy_set)),
)];

/// The functions of std that store in a class held as an `any`: a static member is a module's, no
/// field of an object.
const IN_CLASSES: &[(&str, &str)] = &[("lang/proxy/class_descriptor", "classDescriptor")];

/// Is the value stored none of the program's functions (`m[k] = 2`)? Its sources are followed to
/// values that can't hold one, through the parameters of functions called by name alone, and of
/// [`COMPILER_CALLS`], and the fields std reads it from: what is stored in one of that name anywhere, by
/// whatever way (its type, an `any`, a view, a record).
fn no_function(cx: &Ctx, g: &Graph, below: &FxHashMap<DefId, Vec<DefId>>, n: usize) -> bool {
    let (mut seen, mut work) = (FxHashSet::default(), vec![n]);
    while let Some(m) = work.pop() {
        if !seen.insert(m) || !types::carries_fn(cx, g.tys[m]) {
            continue;
        }
        let param = match g.nodes[m] {
            Node::Local(d, l) if is_param(cx, d, l) && !is_capture(cx, d, l) => Some(d),
            _ => None,
        };
        let told = |d| is_one_of(cx, d, OF_ELEMENTS) || is_one_of(cx, d, TOLD_BY_CALLERS);
        if param.is_some_and(told) {
            continue;
        }
        let mut unknown = g.unknown[m];
        let shown = match g.nodes[m] {
            Node::Local(d, _) if param.is_some() => {
                if let (true, Some(Some(fields))) = (unknown, g.std_reads.get(&m)) {
                    unknown = !fields.iter().all(|f| only_literals(cx, g, f.0));
                    work.extend(fields.iter().map(|f| f.1));
                }
                compiler_calls(cx, d) || by_name_alone(cx, g, d)
            }
            // A closure of std's own: what it captured.
            Node::Lit(c) if in_std(cx, c) => {
                let inner = g.captures.get(&m).map_or(&[][..], |c| c);
                work.extend(inner.iter().flat_map(|&n| g.srcs[n].iter().map(|s| s.0)));
                inner
                    .iter()
                    .all(|&n| !g.unknown[n] && !g.srcs[n].is_empty())
            }
            Node::AnyStore(_) | Node::Dyn(_) | Node::Conv(_) => true,
            Node::DynField(_) => !g.opaque[m],
            Node::Local(..) => !g.srcs[m].is_empty(),
            _ => false,
        };
        if !shown || unknown {
            return false;
        }
        // A field std reads from is an object's of no class: not what is stored through an `any` that is
        // known to be of one, or in a class itself.
        let field = matches!(g.nodes[m], Node::DynField(_));
        let elsewhere = |s: usize| match g.nodes[s] {
            Node::AnyStore(k) if field => {
                let store = &g.any_stores[k as usize];
                let into = || objects(cx, g, below, store.object);
                is_one_of(cx, outermost(g, store.at), IN_CLASSES)
                    || into().is_some_and(|o| !o.plain)
            }
            _ => false,
        };
        if let Node::DynField(_) = g.nodes[m] {
            let names = g.dyn_fields.iter().filter(|(_, n)| **n == m);
            for (key, _) in names {
                work.extend(g.fn_fields.stored_through_views(cx, g, key.name()));
            }
        }
        let from = g.srcs[m].iter().map(|&(s, _)| s);
        work.extend(from.filter(|&s| !elsewhere(s)));
    }
    true
}

/// Is the object in variable `n` always one written as a literal, whose fields hold what is stored in one
/// of that name? Not what a function gives (`Reflect.getOwnPropertyDescriptor(o, k)`, whose `value` std
/// read from an object it doesn't know).
fn only_literals(cx: &Ctx, g: &Graph, n: usize) -> bool {
    let (mut seen, mut work) = (FxHashSet::default(), vec![n]);
    while let Some(m) = work.pop() {
        if !seen.insert(m) {
            continue;
        }
        let shown = match g.nodes[m] {
            Node::Local(d, l) if is_param(cx, d, l) => by_name_alone(cx, g, d),
            Node::Local(..) => true,
            _ => false,
        };
        if !shown || g.not_literal.contains(&m) {
            return false;
        }
        work.extend(g.srcs[m].iter().map(|&(s, _)| s));
    }
    true
}

/// Is local `l` what closure `d` captured (which counts among its parameters)?
fn is_capture(cx: &Ctx, d: DefId, l: LocalId) -> bool {
    matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.captures.iter().any(|c| c.inner == l))
}

/// Is `d` one of [`COMPILER_CALLS`]?
fn compiler_calls(cx: &Ctx, d: DefId) -> bool {
    is_one_of(cx, d, COMPILER_CALLS)
}

/// Is `d` the function of std's of one of these names (in the module, by path)?
fn is_one_of(cx: &Ctx, d: DefId, names: &[(&str, &str)]) -> bool {
    let std = |f: &&crate::defs::FnInfo| cx.scopes[f.module].is_std;
    let Some((path, name)) = cx
        .try_fn(d)
        .filter(std)
        .and_then(|f| f.name.rsplit_once("::"))
    else {
        return false;
    };
    (names.iter()).any(|(at, n)| name == *n && path.ends_with(at))
}

/// Is `d` a function that is only called by name, each call with its arguments shown?
fn by_name_alone(cx: &Ctx, g: &Graph, d: DefId) -> bool {
    g.held.direct.get(&d) == Some(&true)
        && !g.held.referenced.contains(&d)
        && !g.fn_fields.is_named_outside(d)
        && cx
            .try_fn(d)
            .is_some_and(|f| super::twins::named_alone(cx, f))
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
