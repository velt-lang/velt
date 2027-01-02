//! May an object that live code prints hold itself (`<ref *1>`, `[Circular *1]`)? What a value of a type
//! holds that printing shows.

use std::cell::OnceCell;
use std::mem::{discriminant, Discriminant};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::extra_keys::named;
use crate::hir::{DefId, TyId, TyKind};

/// How deep [`reaches_back`] looks before it answers yes (a generic type can expand to a new
/// type at every level).
const CYCLE_DEPTH: u32 = 32;

/// Can a value of a live type hold itself, so that printing it must track cycles (`<ref *1>`,
/// `[Circular *1]`)? Yes when a live type reaches itself through what it holds (fields, elements,
/// entries, union members, for a class each live subclass, and for an `any` or an interface value
/// what live code puts into one, as an object the program gives keys its type lacks holds under
/// them). A type parameter holds what its instances hold, and those are
/// live types of their own; a generic subclass met through its base is each of its live
/// instantiations, or anything where generic code has one with its own parameters (lowering makes
/// it per instance, which sema doesn't see). The types found closed are remembered while the live
/// classes, what goes into an `any`, the live instantiations of generic subclasses and the
/// implementations of interfaces don't change.
pub(super) fn may_cycle(cx: &mut Ctx) -> bool {
    let mut types: Vec<TyId> = cx.lazy.live.types.iter().copied().collect();
    let mut insts = live_insts(cx, &types);
    let (given, written) = named::objects_so_far(cx);
    (insts.given_keys, insts.written) = (given.into_iter().collect(), written);
    let seen = (
        vec![
            cx.lazy.live.adts.len(),
            cx.lazy.dyn_held.len(),
            insts.generic.values().map(|e| e.0.len()).sum(),
            cx.impls.len(),
            insts.given_keys.len() + insts.written.len(),
        ],
        cx.lazy.dyn_generic,
        cx.lazy.dyn_array,
    );
    if cx.lazy.cycle_seen != seen {
        cx.lazy.cycle_closed.clear();
        cx.lazy.cycle_seen = seen;
    }
    types.retain(|&t| {
        !cx.lazy.cycle_closed.contains(&t) && !matches!(cx.ty.kind(t), TyKind::Dyn(..))
    });
    // A walk starts only where a value can be printed: a type `console.log` refuses (one holding
    // a shared value, a function or an interface value) is printed only as a part of one it takes,
    // or from an `any` it was put into (`dyn_held`), and the walk from there reaches it. Generic
    // code that puts its type parameters' values into an `any` may put anything there.
    if !cx.lazy.dyn_generic {
        types.retain(|&t| cx.lazy.dyn_held.contains(&t) || printable(cx, t));
    }
    types.sort_unstable_by_key(|t| t.0);
    for v in insts.generic.values_mut() {
        v.0.sort_unstable_by_key(|t| t.0);
    }
    let mut walk = CycleWalk {
        closed: std::mem::take(&mut cx.lazy.cycle_closed),
        ..CycleWalk::default()
    };
    // An `any` or interface value at the top holds a value of some live type, checked as such.
    let found =
        (types.into_iter()).any(|t| reaches_back(cx, t, (&mut walk, &insts), (0, 0)).is_none());
    cx.lazy.cycle_closed = walk.closed;
    found
}

/// Does `console.log` take a value of type `t` (`body::printable`)? Remembered for the check.
fn printable(cx: &mut Ctx, t: TyId) -> bool {
    if let Some(&p) = cx.lazy.printable.get(&t) {
        return p;
    }
    let mut known = std::mem::take(&mut cx.lazy.printable);
    crate::body::expr::note_printable(cx, t, &mut known);
    let p = known[&t];
    cx.lazy.printable = known;
    p
}

/// What the types of one question ([`held`]) are looked up in. Made anew for each question: live code
/// and the implementations grow between two.
#[derive(Default)]
pub(super) struct Insts {
    /// The live instantiations of each generic subclass (a class with a base and type parameters),
    /// and whether one has a type parameter in it.
    generic: FxHashMap<DefId, (Vec<TyId>, bool)>,
    /// The types of the objects the program gives keys their type lacks (`o.me = o` of an `o: any`),
    /// whose values are any that live code holds as an `any`. Only [`may_cycle`] asks.
    given_keys: FxHashSet<TyId>,
    /// The keys the program writes in generic code to a value of its type parameters' types: to an object of
    /// any type that lacks one of them.
    written: Vec<String>,
    /// What interface values hold, once one is met.
    held: OnceCell<HeldByHead>,
}

/// The kind of a type, of which an implementation's type (generic) and a live type are both: the same
/// class or struct, or both arrays, maps, tuples, strings and so on.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Head {
    Adt(DefId),
    Kind(Discriminant<TyKind>),
}

impl Head {
    fn of(cx: &Ctx, t: TyId) -> Head {
        match cx.ty.kind(t) {
            TyKind::Adt(d, _) => Head::Adt(*d),
            k => Head::Kind(discriminant(k)),
        }
    }
}

/// What live code puts into an `any` or an interface value (`Lazy::dyn_held`), by its head, with the
/// heads of the types that implement each interface: so that asking what an interface's values hold
/// doesn't go through every type for every implementation of the program.
#[derive(Default)]
struct HeldByHead {
    /// The types of each head, each with its place in `dyn_held`.
    types: FxHashMap<Head, Vec<(usize, TyId)>>,
    /// The interface values among them, which may be of any type.
    dynamic: Vec<(usize, TyId)>,
    /// Of each interface, the heads of its implementations' types.
    heads: FxHashMap<DefId, FxHashSet<Head>>,
    /// The interfaces a type parameter implements: every type does.
    by_all: FxHashSet<DefId>,
}

impl HeldByHead {
    fn new(cx: &Ctx) -> HeldByHead {
        let mut out = HeldByHead::default();
        for (at, &t) in cx.lazy.dyn_held.iter().enumerate() {
            match cx.ty.kind(t) {
                TyKind::Dyn(..) => out.dynamic.push((at, t)),
                _ => (out.types.entry(Head::of(cx, t)).or_default()).push((at, t)),
            }
        }
        for imp in &cx.impls {
            match cx.ty.kind(imp.ty) {
                TyKind::Param(_) => {
                    out.by_all.insert(imp.iface);
                }
                _ => {
                    let heads = out.heads.entry(imp.iface).or_default();
                    heads.insert(Head::of(cx, imp.ty));
                }
            }
        }
        crate::check_work::add_printed_steps(cx.lazy.dyn_held.len() + cx.impls.len());
        out
    }

    /// Those a value of interface `i` may hold, in the order of `dyn_held`.
    fn of(&self, cx: &Ctx, i: DefId) -> Vec<TyId> {
        if self.by_all.contains(&i) {
            crate::check_work::add_printed_steps(cx.lazy.dyn_held.len());
            return cx.lazy.dyn_held.iter().copied().collect();
        }
        let heads = self.heads.get(&i).into_iter().flatten();
        let mut found: Vec<(usize, TyId)> = heads
            .filter_map(|h| self.types.get(h))
            .flatten()
            .chain(&self.dynamic)
            .copied()
            .collect();
        crate::check_work::add_printed_steps(found.len());
        found.sort_unstable_by_key(|&(at, _)| at);
        found.into_iter().map(|(_, t)| t).collect()
    }
}

/// The [`Insts`] among the live types `types`.
pub(super) fn live_insts(cx: &Ctx, types: &[TyId]) -> Insts {
    let mut insts = Insts::default();
    for &t in types {
        if let TyKind::Adt(d, args) = cx.ty.kind(t) {
            if !args.is_empty() && cx.adt(*d).is_some_and(|a| a.base.is_some()) {
                let mut open = false;
                cx.ty.visit(t, &mut |k| {
                    open |= matches!(k, TyKind::Param(_) | TyKind::Op(..))
                });
                let e = insts.generic.entry(*d).or_default();
                e.0.push(t);
                e.1 |= open;
            }
        }
    }
    insts
}

/// The walk of [`may_cycle`], which visits each type once: what a type holds is a graph, and a
/// type reaches itself when it shares a strongly connected component with another, or holds
/// itself (Tarjan's algorithm). Interface values hold one another, so that walking every way
/// through them would take time exponential in their number.
#[derive(Default)]
struct CycleWalk {
    /// The types on the way from a live type, each with how many objects lowering tracks (class
    /// and struct instances, `Map`s, `Set`s and arrays) come before it.
    path: FxHashMap<TyId, u32>,
    /// The types visited whose component isn't complete, with their positions in `stack`.
    at: FxHashMap<TyId, usize>,
    stack: Vec<TyId>,
    /// The types that reach no cycle with a tracked object.
    closed: FxHashSet<TyId>,
}

/// Does `t` (after `tracked` tracked objects on the way) reach a cycle with a tracked object on
/// it? `None` if so. Otherwise the lowest position in `CycleWalk::stack` the walk from `t` met.
fn reaches_back(
    cx: &mut Ctx,
    t: TyId,
    (walk, insts): (&mut CycleWalk, &Insts),
    (depth, tracked): (u32, u32),
) -> Option<usize> {
    if walk.closed.contains(&t) {
        return Some(usize::MAX);
    }
    if walk.path.get(&t).is_some_and(|&before| tracked > before) {
        return None;
    }
    if let Some(&at) = walk.at.get(&t) {
        return Some(at);
    }
    if depth > CYCLE_DEPTH {
        return None;
    }
    let at = walk.stack.len();
    walk.stack.push(t);
    walk.at.insert(t, at);
    walk.path.insert(t, tracked);
    let inner = tracked + is_tracked(cx, t) as u32;
    let mut low = at;
    for p in held(cx, t, insts)? {
        low = low.min(reaches_back(cx, p, (walk, insts), (depth + 1, inner))?);
    }
    walk.path.remove(&t);
    if low == at {
        // The component of `t` is complete.
        let component = walk.stack.split_off(at);
        if component.len() > 1 && component.iter().any(|&c| is_tracked(cx, c)) {
            return None;
        }
        for c in component {
            walk.at.remove(&c);
            walk.closed.insert(c);
        }
    }
    Some(low)
}

/// Does lowering track a value of type `t` for cycles (`format_once`): a class or struct
/// instance, a `Map`, a `Set` or an array? An array of `any`s only where the program puts one
/// into an `any`: std's own code for `any` has some, which hold no cycle.
fn is_tracked(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Map(..) => true,
        TyKind::Array(e) => cx.lazy.dyn_array || !matches!(cx.ty.kind(*e), TyKind::Dyn(..)),
        TyKind::Adt(d, _) => cx.adt(*d).is_some(),
        _ => false,
    }
}

/// The types a value of type `t` holds and printing shows; `None` when it can hold anything.
/// `insts`: the live instantiations of the generic subclasses.
pub(super) fn held(cx: &mut Ctx, t: TyId, insts: &Insts) -> Option<Vec<TyId>> {
    let kind = cx.ty.kind(t).clone();
    Some(match kind {
        // What live code puts into one; anything when the program's generic code puts a type
        // parameter's value into one (its instances are not followed there). std's generic code
        // keeps the `any`s it makes to itself.
        TyKind::Dyn(..) if cx.lazy.dyn_generic => return None,
        // An interface value holds what live code converts to one, of a type implementing it
        // (another interface value may be any of those).
        TyKind::Dyn(i, _) if cx.dynamic(t).is_none() => {
            let by_head = insts.held.get_or_init(|| HeldByHead::new(cx));
            by_head.of(cx, i)
        }
        TyKind::Dyn(..) => cx.lazy.dyn_held.iter().copied().collect(),
        TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => vec![e],
        TyKind::Tuple(es) => es,
        // Of generic code, whose instances are live types of their own: the `Error` it may be
        // rejected with is theirs too, as its value is.
        TyKind::Promise(a, _) if cx.ty.mentions_param(a) => vec![a],
        TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => vec![a, b],
        TyKind::Adt(d, args) => {
            if let Some(members) = cx.union_members(t) {
                return Some(members);
            }
            // A brand, as a record with named members is, holds what its base does.
            if let Some(base) = cx.brand_base(t) {
                return Some(vec![base]);
            }
            if let Some(e) = cx.enum_info(d) {
                let payloads: Vec<TyId> = (e.variants.iter())
                    .flat_map(|v| v.payload.iter().copied())
                    .collect();
                return Some(payloads.into_iter().map(|p| cx.subst(p, &args)).collect());
            }
            let Some(a) = cx.adt(d) else {
                return Some(vec![]);
            };
            let fields: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
            let mut parts: Vec<TyId> = fields.into_iter().map(|f| cx.subst(f, &args)).collect();
            let subclasses = cx.lazy.subclasses.get(&d).cloned().unwrap_or_default();
            for s in subclasses
                .into_iter()
                .filter(|s| cx.lazy.live.adts.contains(s))
            {
                // A generic subclass as each of its live instantiations: its type arguments may
                // be how a value reaches itself. Anything when generic code makes one.
                match (cx.adt(s), insts.generic.get(&s)) {
                    (Some(sa), _) if sa.generics.names.is_empty() => {
                        parts.push(cx.ty.intern(TyKind::Adt(s, vec![])))
                    }
                    (Some(_), Some((_, true))) => return None,
                    (Some(_), Some((ts, false))) => parts.extend(ts),
                    _ => {}
                }
            }
            let given = insts.given_keys.contains(&t);
            if given || (insts.written.iter()).any(|k| named::lacks(cx, d, k)) {
                if cx.lazy.dyn_generic {
                    return None;
                }
                parts.extend(cx.lazy.dyn_held.iter());
            }
            parts
        }
        // Scalars, functions (printed by name) and type parameters (their instances are live
        // types of their own).
        _ => vec![],
    })
}
