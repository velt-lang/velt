//! What one body adds to the stores by key ([`super`]): for a reload, which asks whether an edit adds
//! or takes away any (`super::super::says`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId};

use super::super::targets::{held_adts, methods_of, targets_for, Literals};
use super::apply::{Shape, Shapes};
use super::{may_store, prepare, Ev, Run};

/// The functions that may store by key ([`may_store`]), and whether a call that doesn't say which function
/// it runs may run one.
pub(in crate::ownership::local_async) struct Storing {
    may: FxHashSet<DefId>,
    by_value: bool,
    from_any: bool,
}

impl Storing {
    pub(in crate::ownership::local_async) fn of(cx: &mut Ctx, lits: &Literals) -> Storing {
        let may = match lits.stores_by_key() {
            true => may_store(cx, lits),
            false => FxHashSet::default(),
        };
        let by_value = lits.values().iter().any(|g| may.contains(g));
        let methods = !may.is_empty()
            && (held_adts(cx, lits).into_iter())
                .flat_map(|c| methods_of(cx, c))
                .any(|m| may.contains(&m));
        Storing {
            may,
            by_value,
            from_any: by_value || methods,
        }
    }

    /// May function `d`, whose code alone `own` has, store by key? By one step from those that may: one that
    /// begins to is told, and one that no longer does and is only called by itself still counts, which adds no
    /// store.
    fn has(&self, cx: &Ctx, lits: &Literals, own: &Literals) -> bool {
        !own.store_sites.is_empty()
            || own.calls.iter().any(|(_, g)| self.may.contains(g))
            || self.by_value && !own.through_values.is_empty()
            || self.from_any && !own.through_any.is_empty()
            || (own.dispatch.iter()).any(|(_, callee, recv)| {
                let targets = targets_for(cx, lits, callee, *recv);
                targets
                    .into_iter()
                    .flatten()
                    .any(|t| self.may.contains(&t.0))
            })
    }

    /// What function `d`, whose code alone `own` has, does that stores by key, each as a number: the events
    /// [`prepare`] finds in it, but for their places and the calls that store nothing.
    pub(in crate::ownership::local_async) fn said(
        &self,
        cx: &mut Ctx,
        (d, own): (DefId, &Literals),
        lits: &Literals,
    ) -> Vec<u64> {
        if !self.has(cx, lits, own) {
            return vec![];
        }
        let at = d.0 as usize;
        let Some(def) = cx.defs.lift(at) else {
            return vec![];
        };
        let mut out = vec![];
        if let Def::Fn(f) = &def {
            let mut run = Run::new(lits, FxHashSet::default());
            let p = prepare(cx, &mut run, f);
            out.push(hash_of(&(d, &p.params, f.captures.len())));
            let events = p.events.iter();
            out.extend(events.filter_map(|e| self.event(d, e, &run.shapes)));
        }
        cx.defs.give_back(at, def);
        out
    }

    fn event(&self, d: DefId, e: &Ev, shapes: &Shapes) -> Option<u64> {
        let of = |s: &Shape| shapes.get(*s);
        Some(match e {
            Ev::Store {
                target,
                key,
                value,
                site: _,
            } => hash_of(&(d, 0u8, target, key, value)),
            Ev::Call { targets, site: _ } => {
                let mut to = targets
                    .iter()
                    .filter(|t| self.may.contains(&t.0))
                    .peekable();
                to.peek()?;
                hash_of(&(d, 1u8, to.map(|(g, s)| (*g, of(s))).collect::<Vec<_>>()))
            }
            Ev::Value {
                fns,
                actual,
                site: _,
            } => hash_of(&(d, 2u8, fns, of(actual))),
            Ev::Closure { k, caps, site: _ } => self
                .may
                .contains(k)
                .then(|| hash_of(&(d, 3u8, k, of(caps))))?,
            Ev::FromAny {
                want,
                values,
                methods,
                site: _,
            } => hash_of(&(d, 4u8, want, of(values), of(methods))),
        })
    }
}

fn hash_of(x: &impl Hash) -> u64 {
    let mut s = DefaultHasher::new();
    x.hash(&mut s);
    s.finish()
}
