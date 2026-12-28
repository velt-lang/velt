//! The checks after the mode inference in a kept check's reload (`crate::kept`), by the answers the
//! kept check gave.
//!
//! *Other* is a definition that is not as in the kept check where these checks begin, in its body or
//! its record: a function edited, or one a pass before left otherwise. *Reach* is the functions other,
//! and all that reach one, however far (`ownership::reach`). A function that isn't in reach has
//! everything below it as in the kept check: its body, those it names, those they name. So what a check
//! finds of it from these is what the kept check found, and it isn't asked again.
//!
//! What a check goes by beside that is said where it is made again or compared
//! (`ownership::exclusive::again`). Where any of it is another, the check goes over the whole program:
//! a class, a variable, a type or an implementation that is other; a function in reach that runs
//! without being named (a hook, a generator).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, TyId};
use crate::kept_rules::{differing, written, Written};
use crate::module_state::{says_of_locks, OF_LOCKS};
use crate::ownership::exclusive::again as exclusive;
use crate::ownership::reach::{outer, Reach};
use crate::ownership::WeakCrossings;
use crate::units::codec::content_of;

/// What the kept check answered.
pub(crate) struct Kept {
    /// What the passes before had written of the definitions, over what a reload shares with it.
    before: (Written, Written),
    surroundings: [u64; 3],
    /// How many types there were at first.
    types: usize,
    reach: Reach,
    /// The functions that run without being named: hooks, generators.
    unnamed: FxHashSet<DefId>,
    exclusive: exclusive::Kept,
}

/// What the checks read of the program beside its definitions: its types from `types` on, the
/// implementations, the functions used as values.
fn surroundings(cx: &Ctx, types: usize) -> [u64; 3] {
    let table = &cx.ty.table;
    let types: Vec<u64> = (types..table.len())
        .map(|t| content_of(table.kind(TyId(t as u32))))
        .collect();
    let values: Vec<DefId> = cx.fn_values.iter().map(|v| v.0).collect();
    [
        content_of(&types),
        content_of(&cx.impls),
        content_of(&values),
    ]
}

fn before(cx: &Ctx) -> (Written, Written) {
    (written(&cx.defs, |_| false), written(&cx.info, |_| false))
}

impl Kept {
    /// Runs `check_exclusive` over the whole program and keeps its answers. `None` where a reload can't
    /// go by them.
    pub(crate) fn of(cx: &mut Ctx, types: usize) -> Option<Kept> {
        let before = before(cx);
        let surroundings = surroundings(cx, types);
        let reach = Reach::of(cx);
        let unnamed = unnamed(cx);
        let exclusive = exclusive::Kept::of(cx)?;
        Some(Kept {
            before,
            surroundings,
            types,
            reach,
            unnamed,
            exclusive,
        })
    }

    /// The functions of a reload's `cx`, before the checks, that are other than in the kept check.
    /// `Err`: more than functions is.
    pub(crate) fn other(&self, cx: &Ctx) -> Result<Vec<DefId>, String> {
        let now = before(cx);
        let mut other = differing(&cx.defs, (&self.before.0, &now.0));
        other.extend(differing(&cx.info, (&self.before.1, &now.1)));
        other.sort_unstable();
        other.dedup();
        let is_fn = |d: &DefId| {
            let i = d.0 as usize;
            matches!(
                (&cx.defs[i], &cx.info[i]),
                (Some(Def::Fn(_)), DefInfo::Fn(_))
            )
        };
        if let Some(d) = other.iter().find(|d| !is_fn(d)) {
            let name = crate::kept_rules::name(cx, d.0 as usize);
            return Err(format!("`{name}` is another"));
        }
        if surroundings(cx, self.types) != self.surroundings {
            return Err("other types, implementations or function values".into());
        }
        Ok(other)
    }

    /// `check_exclusive` of a reload in which `other` are the functions that are other. `Err`, and `cx`
    /// as it was: over the whole program, and why.
    pub(crate) fn check_exclusive(&self, cx: &mut Ctx, other: &[DefId]) -> Result<(), String> {
        let mut reach = self.reach.up(cx, other);
        let fns = cx.unit_fns();
        if (fns.iter()).any(|d| self.unnamed.contains(d) && reach.contains(&outer(cx, *d))) {
            return Err("the edit reaches a hook or a generator".into());
        }
        reach.extend(self.exclusive.around.iter().map(|d| outer(cx, *d)));
        let reach: Vec<DefId> = (fns.into_iter())
            .filter(|d| reach.contains(&outer(cx, *d)))
            .collect();
        crate::timings::say(|| format!("kept: {} other, {} asked again", other.len(), reach.len()));
        (self.exclusive.again(cx, other, &reach)).map_err(String::from)
    }
}

/// The functions of the program that run without being named.
fn unnamed(cx: &Ctx) -> FxHashSet<DefId> {
    let mut out = FxHashSet::default();
    for info in cx.info.iter() {
        if let DefInfo::Adt(a) = info {
            let hooks = crate::ownership::exclusive::hooks_of(a);
            out.extend(hooks);
        }
    }
    let generators = cx
        .unit_fns()
        .into_iter()
        .filter(|d| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.is_generator));
    out.extend(generators);
    out
}

/// What the kept check found in the two checks of what runs under a lock (`ownership::check_locked`,
/// `module_state::check_locked_access`).
///
/// They look downwards: at the callbacks of `with`, `read` and `write` and all that runs below them.
/// Where none of that is other, and the functions that are say of locks what the program said
/// ([`says_of_locks`]), all they look at is as in the kept check, and so is what they find: a function
/// that runs under a lock now and didn't before is named by one below a lock, which would be other, or
/// given to one that takes a function there, which `says_of_locks` tells.
pub(crate) struct Locks {
    below: FxHashSet<DefId>,
    said: FxHashMap<DefId, Box<[u64]>>,
    /// By what is said: how many functions say it.
    by: FxHashMap<u64, u32>,
    weak: WeakCrossings,
    /// The functions `check_locked` changed, as it left them.
    changed: Vec<(DefId, Def)>,
    lock_free: FxHashSet<DefId>,
    viewless: FxHashSet<DefId>,
    refused: Vec<DefId>,
}

/// [`Locks`] between the two checks.
pub(crate) struct LockDraft {
    said: FxHashMap<DefId, Box<[u64]>>,
    weak: WeakCrossings,
    changed: Vec<(DefId, Def)>,
    clean: bool,
}

impl LockDraft {
    /// Runs `check_locked` over the whole program.
    pub(crate) fn of(cx: &mut Ctx) -> (WeakCrossings, LockDraft) {
        let fns = cx.unit_fns();
        let said = fns.iter().map(|d| (*d, says_of_locks(cx, *d))).collect();
        let hashed = |cx: &Ctx| -> Vec<u64> {
            let of = |d: &DefId| content_of(&cx.defs[d.0 as usize]);
            fns.iter().map(of).collect()
        };
        let (before, reported) = (hashed(cx), cx.diags.len());
        let weak = crate::ownership::check_locked(cx);
        let clean = cx.diags.len() == reported;
        let changed = (fns.iter().zip(before).zip(hashed(cx)))
            .filter(|((_, was), is)| was != is)
            .filter_map(|((d, _), _)| Some((*d, cx.defs[d.0 as usize].clone()?)))
            .collect();
        let draft = LockDraft {
            said,
            weak: weak.clone(),
            changed,
            clean,
        };
        (weak, draft)
    }

    /// `check_locked_access` ran too: `below` the callbacks it found these; `refused`: so many
    /// variables were refused before.
    pub(crate) fn done(self, cx: &Ctx, below: FxHashSet<DefId>, refused: usize) -> Option<Locks> {
        let mut by: FxHashMap<u64, u32> = FxHashMap::default();
        for s in self.said.values().flat_map(|s| s.iter()) {
            *by.entry(*s).or_default() += 1;
        }
        self.clean.then(|| Locks {
            below,
            by,
            said: self.said,
            weak: self.weak,
            changed: self.changed,
            lock_free: cx.lock_free_callbacks.clone(),
            viewless: cx.viewless_callbacks.clone(),
            refused: cx.state_refused[refused..].to_vec(),
        })
    }
}

impl Locks {
    /// Where the functions `other` are other: why they don't hold, if they don't.
    pub(crate) fn refused(&self, cx: &mut Ctx, other: &[DefId]) -> Option<&'static str> {
        if other.iter().any(|d| self.below.contains(d)) {
            return Some("what runs under a lock");
        }
        // How many more functions say each thing now.
        let mut more: FxHashMap<u64, i64> = FxHashMap::default();
        for d in other {
            let Some(was) = self.said.get(d) else {
                return Some("a function that wasn't there");
            };
            was.iter().for_each(|s| *more.entry(*s).or_default() -= 1);
            let now = says_of_locks(cx, *d);
            now.iter().for_each(|s| *more.entry(*s).or_default() += 1);
        }
        let changed = more.iter().find(|(s, more)| {
            let was = self.by.get(s).map_or(0, |n| i64::from(*n));
            (was == 0) != (was + **more == 0)
        });
        changed.map(|(s, _)| OF_LOCKS[(s >> 61) as usize])
    }

    pub(crate) fn check_locked(&self, cx: &mut Ctx) -> WeakCrossings {
        for (d, def) in &self.changed {
            cx.defs[d.0 as usize] = Some(def.clone());
        }
        self.weak.clone()
    }

    pub(crate) fn check_locked_access(&self, cx: &mut Ctx) {
        cx.lock_free_callbacks = self.lock_free.clone();
        cx.viewless_callbacks = self.viewless.clone();
        cx.state_refused.extend(&self.refused);
    }
}
