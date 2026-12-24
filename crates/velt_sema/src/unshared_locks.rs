//! The values copied for another task that hold a `Mutex` or `RwLock` not behind a `shared`
//! (#4855), checked on `crate::weak_threads`' crossings: the copy would be a second lock with its
//! own value. Also behind an interface or base-class value some lock-holding type converts to,
//! and a function value that may be a closure capturing such a lock.
//!
//! A function value's type says nothing of what it captures. Where the crossing value is a
//! closure written there, or a local bound once to one (`known`), its captures cross as `TaskFn`
//! crossings of their own and decide. Elsewhere the value may be any closure of its type: it holds
//! a lock when a closure of the program with those parameters and that result captures one (a
//! generic closure fits any type of its arity), unless that closure never leaves its function
//! (`crate::contained_closures`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::body::GenCopy;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, LocalId, TyId, TyKind};
use crate::weak_threads::{captures, Captured};

/// The lock a closure uses: the captured variable's name and where it is captured.
type Use = (String, Span);

/// The values copied for another task (`crate::body::copies_for_task`) that hold a lock not
/// behind a `shared`, also behind an interface or base-class value some lock-holding type
/// converts to (`sources`): each is refused (#4855), once per place. A crossing at a span of
/// `known` passes a closure whose captures are its `TaskFn` crossings.
pub(crate) fn check(
    cx: &mut Ctx,
    concrete: &[(Span, TyId, GenCopy, Option<DefId>)],
    sources: &[(DefId, TyId)],
    known: &FxHashSet<Span>,
) {
    if !concrete
        .iter()
        .any(|(_, _, what, _)| crate::body::copies_for_task(what))
    {
        return;
    }
    // The program's closures, with what they capture: a function value crossing may be one.
    let closures: Vec<(DefId, Vec<Captured>)> = (cx.unit_base..cx.defs.len() as u32)
        .map(DefId)
        .filter(|&d| {
            cx.try_fn(d).is_some_and(|f| {
                f.kind == crate::defs::FnKind::Closure && !cx.scopes[f.module].is_std
            })
        })
        .map(|d| (d, captures(cx, d)))
        .filter(|(_, caps)| !caps.is_empty())
        .collect();
    // Grown together: a closure may capture an interface value or another closure, and an
    // interface's implementation may hold a closure.
    let mut hiding = crate::known_locks::LockHiding::default();
    let mut used: FxHashMap<DefId, Use> = FxHashMap::default();
    // A closure that never becomes a value held elsewhere can't be a function value crossing:
    // it is matched by no type, only by its own crossings.
    let contained = crate::contained_closures::contained(cx);
    loop {
        let mut grew = false;
        for &(d, t) in sources {
            if !hiding.defs.contains(&d) && cx.holds_unshared_lock_with(t, &hiding) {
                hiding.defs.insert(d);
                grew = true;
            }
        }
        for (n, caps) in &closures {
            if hiding.closures.contains(n) {
                continue;
            }
            let Some((t, name, at, _)) =
                (caps.iter()).find(|c| cx.holds_unshared_lock_with(c.0, &hiding))
            else {
                continue;
            };
            // A closure sema made around a function value (an adapter to another function type)
            // uses what the function it holds uses.
            let u = match internal(name) {
                true => fn_lock_use(cx, *t, &used, &contained).unwrap_or((name.clone(), *at)),
                false => (name.clone(), *at),
            };
            used.insert(*n, u);
            hiding.closures.insert(*n);
            match &cx.defs[n.0 as usize] {
                Some(Def::Fn(f)) if !contained.contains(n) => {
                    hiding.sigs.push((written_params(f), f.ret, f.is_async));
                }
                _ => {}
            }
            grew = true;
        }
        if !grew {
            break;
        }
    }
    // A closure written at the crossing is reported by the capture its `TaskFn` names.
    let mut order: Vec<&(Span, TyId, GenCopy, Option<DefId>)> = concrete.iter().collect();
    order.sort_by_key(|(s, _, what, _)| (s.file, s.lo, s.hi, !matches!(what, GenCopy::TaskFn(_))));
    let mut reported = FxHashSet::default();
    for (at, t, what, _) in order {
        let fn_value = matches!(cx.ty.kind(*t), TyKind::FnPtr { .. } | TyKind::Closure(_));
        if !crate::body::copies_for_task(what)
            || (fn_value && !matches!(what, GenCopy::TaskFn(_)) && known.contains(at))
            || !cx.holds_unshared_lock_with(*t, &hiding)
            || !reported.insert(*at)
        {
            continue;
        }
        let u = match what {
            // An adapter's capture: the function it holds.
            GenCopy::TaskFn(name) if internal(name) => fn_lock_use(cx, *t, &used, &contained),
            // A captured function value (a closure calling a closure that uses the lock): the
            // lock it uses, not the function, is named (#4915).
            GenCopy::TaskFn(name) if fn_value => {
                if let Some((lock, lock_at)) = fn_lock_use(cx, *t, &used, &contained) {
                    let known = matches!(cx.ty.kind(*t), TyKind::Closure(_));
                    let d = crate::body::captured_fn_lock_copy_error(
                        (name, known),
                        &lock,
                        lock_at,
                        *at,
                    );
                    cx.error(d);
                    continue;
                }
                None
            }
            GenCopy::TaskFn(_) => None,
            _ => fn_lock_use(cx, *t, &used, &contained),
        };
        let d = match u {
            Some((name, used_at)) => crate::body::fn_lock_copy_error(cx, *t, &name, used_at, *at),
            None => crate::body::lock_copy_error(cx, *t, what, *at),
        };
        cx.error(d);
    }
}

/// A variable sema made (`#adapted4`): no name to show.
fn internal(name: &str) -> bool {
    name.starts_with('#')
}

/// The parameter types closure `f` is called with: its parameters but the captures, which are
/// parameter locals too (`hir::Capture::inner`).
fn written_params(f: &crate::hir::FnDef) -> Vec<TyId> {
    let caps: FxHashSet<LocalId> = f.captures.iter().map(|c| c.inner).collect();
    (f.params.iter())
        .filter(|p| !caps.contains(&p.local))
        .map(|p| p.ty)
        .collect()
}

/// A function value of type `t` crossing: the lock a closure it may be uses (not a `contained`
/// one), and where it is captured.
fn fn_lock_use(
    cx: &Ctx,
    t: TyId,
    used: &FxHashMap<DefId, Use>,
    contained: &FxHashSet<DefId>,
) -> Option<Use> {
    match cx.ty.kind(t) {
        TyKind::Closure(n) => used.get(n).cloned(),
        TyKind::FnPtr { .. } => {
            let mut found: Vec<&Use> = (used.iter())
                .filter(|(n, _)| !contained.contains(n))
                .filter(|(n, _)| {
                    let one = crate::known_locks::LockHiding {
                        sigs: match &cx.defs[n.0 as usize] {
                            Some(Def::Fn(f)) => {
                                vec![(written_params(f), f.ret, f.is_async)]
                            }
                            _ => vec![],
                        },
                        ..Default::default()
                    };
                    one.fits_type(cx, t)
                })
                .map(|(_, u)| u)
                .filter(|(name, _)| !internal(name))
                .collect();
            found.sort_by_key(|(_, s)| (s.file, s.lo));
            found.first().map(|u| (*u).clone())
        }
        _ => None,
    }
}
