//! May an object that live code prints hold itself (`<ref *1>`, `[Circular *1]`)? What a value of a type
//! holds that printing shows.

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// How deep [`reaches_back`] looks before it answers yes (a generic type can expand to a new
/// type at every level).
const CYCLE_DEPTH: u32 = 32;

/// Can a value of a live type hold itself, so that printing it must track cycles (`<ref *1>`,
/// `[Circular *1]`)? Yes when a live type reaches itself through what it holds (fields, elements,
/// entries, union members, for a class each live subclass, and for an `any` or an interface value
/// what live code puts into one). A type parameter holds what its instances hold, and those are
/// live types of their own; a generic subclass met through its base is each of its live
/// instantiations, or anything where generic code has one with its own parameters (lowering makes
/// it per instance, which sema doesn't see). The types found closed are remembered while the live
/// classes, what goes into an `any`, the live instantiations of generic subclasses and the
/// implementations of interfaces don't change.
pub(super) fn may_cycle(cx: &mut Ctx) -> bool {
    let mut types: Vec<TyId> = cx.lazy.live.types.iter().copied().collect();
    let mut insts = live_insts(cx, &types);
    let seen = (
        (cx.lazy.live.adts.len(), cx.lazy.dyn_held.len()),
        (cx.lazy.dyn_generic, cx.lazy.dyn_array),
        (insts.values().map(|e| e.0.len()).sum(), cx.impls.len()),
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
    for v in insts.values_mut() {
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

/// The live instantiations of each generic subclass (a class with a base and type parameters), and
/// whether one has a type parameter in it.
pub(super) type Insts = rustc_hash::FxHashMap<DefId, (Vec<TyId>, bool)>;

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
                let e = insts.entry(*d).or_default();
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
    path: rustc_hash::FxHashMap<TyId, u32>,
    /// The types visited whose component isn't complete, with their positions in `stack`.
    at: rustc_hash::FxHashMap<TyId, usize>,
    stack: Vec<TyId>,
    /// The types that reach no cycle with a tracked object.
    closed: rustc_hash::FxHashSet<TyId>,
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

/// Are `a` (an implementation's type, generic) and `b` (a live type) the same kind of type: the
/// same class or struct, or both arrays, maps, tuples, strings and so on?
fn same_head(cx: &Ctx, a: TyId, b: TyId) -> bool {
    match (cx.ty.kind(a), cx.ty.kind(b)) {
        (TyKind::Adt(x, _), TyKind::Adt(y, _)) => x == y,
        (TyKind::Param(_), _) => true,
        (x, y) => std::mem::discriminant(x) == std::mem::discriminant(y),
    }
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
            let held: Vec<TyId> = cx.lazy.dyn_held.iter().copied().collect();
            (held.into_iter())
                .filter(|&h| {
                    matches!(cx.ty.kind(h), TyKind::Dyn(..))
                        || (cx.impls.iter()).any(|x| x.iface == i && same_head(cx, x.ty, h))
                })
                .collect()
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
                match (cx.adt(s), insts.get(&s)) {
                    (Some(sa), _) if sa.generics.names.is_empty() => {
                        parts.push(cx.ty.intern(TyKind::Adt(s, vec![])))
                    }
                    (Some(_), Some((_, true))) => return None,
                    (Some(_), Some((ts, false))) => parts.extend(ts),
                    _ => {}
                }
            }
            parts
        }
        // Scalars, functions (printed by name) and type parameters (their instances are live
        // types of their own).
        _ => vec![],
    })
}
