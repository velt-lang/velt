//! The methods a value can run without a direct call: those reached by dynamic dispatch through
//! an interface (`Program::impls`) or a base class (vtable slots). The instantiation checks
//! (`record_keys`, `json`) propagate a generic function's requirements to its callers through
//! `Callee::Def` type arguments; a dispatched method has no such call, so its requirements are
//! instantiated wherever its class type is mentioned with concrete arguments instead (an interface
//! implementation's only when a value is converted through it: [`Converted`]).
//!
//! Those checks are fixed points over the functions ([`Rounds`]), and their work is counted
//! ([`instantiation_work`]) so a test can tell that it grows linearly with the program.

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::types::{children, collect_params};

/// A method and the type arguments it runs with (its owner's, for a class method; the
/// interface's followed by the implementor, for an interface's default method).
pub(crate) type Target = (DefId, Vec<TyId>);

/// What makes an interface implementation's methods reachable by dynamic dispatch, for a check
/// that counts only those ([`Dispatch::converted`]). An interface method runs without a direct
/// call only on an interface value, and an interface value of a class or struct is made by
/// converting one (`ToDyn` with the implementation's index; an interface value converted to
/// another interface keeps the first one's methods). A method called through a type parameter's
/// bound (`Callee::ParamMethod`), or by name on a value converted to `any`, is no dispatch: the
/// check resolves it where the type is concrete.
#[derive(Clone, Default)]
pub(crate) struct Converted {
    /// The implementations some value is converted to (`ToDyn`).
    pub impls: FxHashSet<u32>,
}

/// [`Dispatch::targets`] per type, memoized.
#[derive(Default)]
pub(crate) struct Dispatch {
    memo: FxHashMap<TyId, Vec<Target>>,
    /// When set, an implementation's methods are targets only when [`Converted`] reaches them;
    /// the hooks lowering calls from glue (`toString`, `toJSON`, inspect) always are.
    pub(crate) converted: Option<Converted>,
    /// Indices into `Ctx::impls` per implementing struct or class, built on first use.
    impls_by_adt: Option<FxHashMap<DefId, Vec<usize>>>,
    /// Vtable entries and impls examined: see [`instantiation_work`].
    pub(crate) work: u64,
}

impl Dispatch {
    /// Every dynamically dispatchable method of a struct or class type `t` mentions (also
    /// nested, as in `G<i64>[]`), instantiated with that type's arguments.
    pub(crate) fn targets(&mut self, cx: &mut Ctx, t: TyId) -> Vec<Target> {
        if let Some(ts) = self.memo.get(&t) {
            return ts.clone();
        }
        let mut out = vec![];
        if let TyKind::Adt(d, args) = cx.ty.kind(t).clone() {
            self.adt_targets(cx, d, args, &mut out);
        }
        for c in children(&cx.ty.kind(t).clone()) {
            for x in self.targets(cx, c) {
                if !out.contains(&x) {
                    out.push(x);
                }
            }
        }
        self.memo.insert(t, out.clone());
        out
    }

    /// The vtable entries and interface implementations of `Adt(d, args)` and its base classes.
    fn adt_targets(&mut self, cx: &mut Ctx, d: DefId, args: Vec<TyId>, out: &mut Vec<Target>) {
        let chain = class_chain(cx, d, args);
        let Some(vtable) = cx.vtable_of(d).map(<[DefId]>::to_vec) else {
            return;
        };
        self.work += vtable.len() as u64;
        for m in vtable {
            if let Some(a) = owner_args(cx, &chain, m) {
                push(out, (m, a));
            }
        }
        let by_adt = self.impls_by_adt.get_or_insert_with(|| impls_by_adt(cx));
        // The impls of every class in the chain, in program order.
        let mut impls: Vec<usize> = chain
            .iter()
            .flat_map(|(c, _)| by_adt.get(c).into_iter().flatten().copied())
            .collect();
        impls.sort_unstable();
        impls.dedup();
        self.work += impls.len() as u64;
        for i in impls {
            let reached = self
                .converted
                .as_ref()
                .is_none_or(|c| c.impls.contains(&(i as u32)));
            let (ty, iface_args, methods) = {
                let imp = &cx.impls[i];
                (imp.ty, imp.iface_args.clone(), imp.methods.clone())
            };
            let TyKind::Adt(c, _) = *cx.ty.kind(ty) else {
                continue;
            };
            let Some((_, cargs)) = chain.iter().find(|(x, _)| *x == c).cloned() else {
                continue;
            };
            for m in methods {
                if !reached && !is_hook(cx, m) {
                    continue;
                }
                let a = if cx.iface(owner(cx, m)).is_some() {
                    let mut a: Vec<TyId> =
                        iface_args.iter().map(|t| cx.subst(*t, &cargs)).collect();
                    a.push(cx.ty.intern(TyKind::Adt(c, cargs.clone())));
                    Some(a)
                } else {
                    owner_args(cx, &chain, m)
                };
                if let Some(a) = a {
                    push(out, (m, a));
                }
            }
        }
    }
}

/// A requirement `need` of a method (in terms of its type params) instantiated with `args`;
/// `None` if it mentions the method's own type params (those are only instantiated by direct,
/// generic calls).
pub(crate) fn instantiate(cx: &mut Ctx, need: TyId, args: &[TyId]) -> Option<TyId> {
    let mut ps = vec![];
    collect_params(&cx.ty, need, &mut ps);
    ps.iter()
        .all(|p| (*p as usize) < args.len())
        .then(|| cx.subst(need, args))
}

/// `Ctx::impls` indices per implementing struct or class.
fn impls_by_adt(cx: &Ctx) -> FxHashMap<DefId, Vec<usize>> {
    let mut by_adt: FxHashMap<DefId, Vec<usize>> = FxHashMap::default();
    for (i, imp) in cx.impls.iter().enumerate() {
        if let TyKind::Adt(c, _) = *cx.ty.kind(imp.ty) {
            by_adt.entry(c).or_default().push(i);
        }
    }
    by_adt
}

fn push(out: &mut Vec<Target>, t: Target) {
    if !out.contains(&t) {
        out.push(t);
    }
}

/// Is `m` a method lowering calls from glue when it formats or serializes a value of its class
/// (`crate::hooks::NAMES`), reachable whatever the program converts?
fn is_hook(cx: &Ctx, m: DefId) -> bool {
    let crate::defs::DefInfo::Fn(f) = &cx.info[m.0 as usize] else {
        return false;
    };
    // By suffix: the inspect hook's key has dots of its own (`nodejs.util.inspect.custom`).
    crate::hooks::NAMES.iter().any(|n| {
        f.name.len() > n.len()
            && f.name.ends_with(n)
            && f.name[..f.name.len() - n.len()].ends_with('.')
    })
}

/// `(d, args)` followed by its base classes with their (substituted) arguments.
pub(crate) fn class_chain(cx: &mut Ctx, d: DefId, args: Vec<TyId>) -> Vec<(DefId, Vec<TyId>)> {
    let mut chain = vec![(d, args)];
    while chain.len() < 64 {
        let (c, a) = chain
            .last()
            .cloned()
            .expect("ICE: class chain is never empty");
        let Some(base) = cx.adt(c).and_then(|x| x.base) else {
            break;
        };
        let base = cx.subst(base, &a);
        let Some(next) = cx.class_of(base) else { break };
        chain.push(next);
    }
    chain
}

fn owner(cx: &Ctx, m: DefId) -> DefId {
    match &cx.info[m.0 as usize] {
        crate::defs::DefInfo::Fn(f) => f.owner.unwrap_or(m),
        _ => m,
    }
}

/// The arguments of method `m`'s owning class in `chain`.
fn owner_args(cx: &Ctx, chain: &[(DefId, Vec<TyId>)], m: DefId) -> Option<Vec<TyId>> {
    let o = owner(cx, m);
    chain.iter().find(|(c, _)| *c == o).map(|(_, a)| a.clone())
}

/// A fixed point over the functions of a program (`0..n`, in definition order): the same
/// sequence of visits as rounds that each visit every function in order until a round changes
/// nothing, minus the visits that could not change anything, those of functions none of whose
/// inputs changed since their last visit. A change made while visiting function `i` is seen by
/// its readers after `i` in the same round and by the others in the next round, as in a full
/// round, so the checks find the same requirements in the same order.
pub(crate) struct Rounds {
    current: BTreeSet<usize>,
    next: BTreeSet<usize>,
    /// The function being visited.
    at: usize,
    /// The functions that read each def's requirements. A set: every function of a program may read one
    /// method of std.
    readers: FxHashMap<DefId, FxHashSet<Reader>>,
}

/// A function by its index in [`Rounds`]. The tests count how often one is compared with another.
#[derive(Clone, Copy, Eq)]
struct Reader(usize);

impl Hash for Reader {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl PartialEq for Reader {
    fn eq(&self, other: &Reader) -> bool {
        #[cfg(test)]
        tests::COMPARED.set(tests::COMPARED.get() + 1);
        self.0 == other.0
    }
}

impl Rounds {
    /// Every function is visited in the first round; `reads`: (function, def it reads).
    pub(crate) fn new(n: usize, reads: impl IntoIterator<Item = (usize, DefId)>) -> Rounds {
        let mut readers: FxHashMap<DefId, FxHashSet<Reader>> = FxHashMap::default();
        for (f, d) in reads {
            readers.entry(d).or_default().insert(Reader(f));
        }
        Rounds {
            current: (0..n).collect(),
            next: BTreeSet::new(),
            at: 0,
            readers,
        }
    }

    /// The next function to visit.
    pub(crate) fn pop(&mut self) -> Option<usize> {
        if self.current.is_empty() {
            std::mem::swap(&mut self.current, &mut self.next);
        }
        self.at = self.current.pop_first()?;
        Some(self.at)
    }

    /// Every one of the `n` functions is visited again: what they all read has changed.
    pub(crate) fn all_again(&mut self, n: usize) {
        self.next.extend(0..n);
    }

    /// The function at `reader` reads `d`'s requirements too (a dependency found during a
    /// visit: `inst_sites::resolve_param_calls`).
    pub(crate) fn read(&mut self, reader: usize, d: DefId) {
        self.readers.entry(d).or_default().insert(Reader(reader));
    }

    /// The functions that read `d`'s requirements, in no order.
    pub(crate) fn readers(&self, d: DefId) -> impl Iterator<Item = usize> + '_ {
        self.readers.get(&d).into_iter().flatten().map(|r| r.0)
    }

    /// The requirements of `d` grew while visiting the current function.
    pub(crate) fn changed(&mut self, d: DefId) {
        for &Reader(r) in self.readers.get(&d).into_iter().flatten() {
            if r > self.at {
                self.current.insert(r);
            } else {
                self.next.insert(r);
            }
        }
    }
}

/// The instantiation checks whose work [`instantiation_work`] counts.
#[derive(Clone, Copy)]
pub(crate) enum Pass {
    RecordKeys,
    Json,
    PromiseCopies,
    StructTuples,
}

static WORK: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Adds `n` units of work to `pass`'s counter.
pub(crate) fn add_work(pass: Pass, n: u64) {
    WORK[pass as usize].fetch_add(n, Ordering::Relaxed);
}

/// The work the instantiation checks did in this process so far (all checks on all threads): per
/// function visit the call sites, closures and types it evaluated, plus the vtable entries and
/// impls examined for dynamic dispatch. A deterministic cost measure: tests compare it between
/// program sizes to tell that each check grows linearly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstantiationWork {
    pub record_keys: u64,
    pub json: u64,
    pub promise_copies: u64,
    pub struct_tuples: u64,
}

/// See [`InstantiationWork`].
pub fn instantiation_work() -> InstantiationWork {
    let get = |p: Pass| WORK[p as usize].load(Ordering::Relaxed);
    InstantiationWork {
        record_keys: get(Pass::RecordKeys),
        json: get(Pass::Json),
        promise_copies: get(Pass::PromiseCopies),
        struct_tuples: get(Pass::StructTuples),
    }
}

// The encoding of a finished unit (`crate::units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Converted {
        impls,
    }
}

#[cfg(test)]
mod tests;
