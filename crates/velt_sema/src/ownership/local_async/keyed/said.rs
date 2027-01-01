//! What one body adds to the stores by key ([`super`]): for a reload, which asks whether an edit adds
//! or takes away any (`super::super::record::says`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId};

use super::super::targets::{held_adts, methods_of, targets_for, Literals};
use super::apply::{Reads, Shape, Shapes};
use super::{prepare, Arg, Ev, Keyed, Run};

/// The functions a call of which may store by key, and whether one that doesn't say which function it runs may.
///
/// What the summaries are is the least that every call adds to, so a call that adds nothing at the end added
/// nothing before, and is as good as not there; and what one adds goes by those of its arguments alone that the
/// summary of what it calls stores into or from, or calls ([`Reads`]).
pub(in crate::ownership::local_async) struct Storing {
    may: FxHashSet<DefId>,
    reads: FxHashMap<DefId, Reads>,
    by_value: bool,
    from_any: bool,
}

impl Storing {
    pub(in crate::ownership::local_async) fn of(
        cx: &mut Ctx,
        lits: &Literals,
        found: Keyed,
    ) -> Storing {
        let by_value = lits.values().iter().any(|g| found.may.contains(g));
        let methods = !found.may.is_empty()
            && (held_adts(cx, lits).into_iter())
                .flat_map(|c| methods_of(cx, c))
                .any(|m| found.may.contains(&m));
        Storing {
            may: found.may,
            reads: found.reads,
            by_value,
            from_any: by_value || methods,
        }
    }

    /// May a call of `g`, or making it, store by key?
    fn stores(&self, g: DefId) -> bool {
        let quiet = self.reads.get(&g) == Some(&Reads::default());
        self.may.contains(&g) && !quiet
    }

    /// What calling `g` with arguments of shape `of` goes by of them, or making it with such captures (`made`);
    /// `None`: it adds nothing.
    fn given(&self, g: DefId, of: &[Vec<Arg>], made: bool) -> Option<Vec<(u32, Vec<Arg>)>> {
        if !self.may.contains(&g) {
            return None;
        }
        let all = (0u32..).zip(of.iter().cloned());
        let Some(Reads { made: m, called }) = self.reads.get(&g) else {
            return Some(all.collect());
        };
        let reads = if made { m } else { called };
        (!reads.is_empty()).then(|| all.filter(|(q, _)| reads.contains(q)).collect())
    }

    /// May function `d`, whose code alone `own` has, store by key? By one step from those that may: one that
    /// begins to is told, and one that no longer does and is only called by itself still counts, which adds no
    /// store.
    fn has(&self, cx: &Ctx, lits: &Literals, own: &Literals) -> bool {
        !own.store_sites.is_empty()
            || own.calls.iter().any(|(_, g)| self.stores(*g))
            || self.by_value && !own.through_values.is_empty()
            || self.from_any && !own.through_any.is_empty()
            || (own.dispatch.iter()).any(|(_, callee, recv)| {
                let targets = targets_for(cx, lits, callee, *recv);
                targets.into_iter().flatten().any(|t| self.stores(t.0))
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
            let events = p.events.iter();
            let mut own = Own {
                captures: f.captures.len() as u32,
                said: FxHashSet::default(),
            };
            out.extend(events.filter_map(|e| self.event(d, e, &run.shapes, &mut own)));
            out.extend((own.said.iter()).map(|&i| {
                let ty = p.params.get(i as usize);
                hash_of(&(d, 5u8, own.number(i), ty))
            }));
        }
        cx.defs.give_back(at, def);
        out
    }

    fn event(&self, d: DefId, e: &Ev, shapes: &Shapes, own: &mut Own) -> Option<u64> {
        let of = |s: &Shape| shapes.get(*s);
        Some(match e {
            Ev::Store {
                target,
                key,
                value,
                site: _,
            } => hash_of(&(d, 0u8, own.all(target), key, own.all(value))),
            Ev::Call { targets, site: _ } => {
                let to: Vec<_> = (targets.iter())
                    .filter_map(|(g, s)| Some((*g, own.given(self.given(*g, &of(s)?, false)?))))
                    .collect();
                (!to.is_empty()).then(|| hash_of(&(d, 1u8, to)))?
            }
            Ev::Value {
                fns,
                actual,
                site: _,
            } => {
                let quiet = |a: &Arg| match a {
                    Arg::Fns(gs) => !gs.iter().any(|g| self.stores(*g)),
                    Arg::Param(_) | Arg::Ty(_) => false,
                    Arg::Own | Arg::New(_) | Arg::Payload(_) | Arg::Other => true,
                };
                if fns.iter().all(quiet) {
                    return None;
                }
                hash_of(&(d, 2u8, own.all(fns), own.shape(of(actual))))
            }
            Ev::Closure { k, caps, site: _ } => {
                let given = own.given(self.given(*k, &of(caps)?, true)?);
                hash_of(&(d, 3u8, k, given))
            }
            Ev::FromAny {
                want,
                values,
                methods,
                site: _,
            } => hash_of(&(d, 4u8, want, own.shape(of(values)), own.shape(of(methods)))),
        })
    }
}

/// The parameters of a function as what it says tells them: its captures by their numbers, and the others by
/// theirs after them, which a capture more doesn't move; and which of them it says something of.
struct Own {
    captures: u32,
    said: FxHashSet<u32>,
}

impl Own {
    fn number(&self, p: u32) -> u32 {
        /// Those after the captures count from here.
        const OTHERS: u32 = 1 << 31;
        p.checked_sub(self.captures).map_or(p, |p| OTHERS | p)
    }

    fn all(&mut self, args: &[Arg]) -> Vec<Arg> {
        let mut one = |a: &Arg| match a {
            Arg::Param(p) => {
                self.said.insert(*p);
                Arg::Param(self.number(*p))
            }
            other => other.clone(),
        };
        args.iter().map(&mut one).collect()
    }

    fn given(&mut self, given: Vec<(u32, Vec<Arg>)>) -> Vec<(u32, Vec<Arg>)> {
        (given.into_iter())
            .map(|(q, args)| (q, self.all(&args)))
            .collect()
    }

    fn shape(&mut self, of: Option<std::rc::Rc<[Vec<Arg>]>>) -> Vec<Vec<Arg>> {
        (of.iter().flat_map(|of| of.iter()))
            .map(|args| self.all(args))
            .collect()
    }
}

fn hash_of(x: &impl Hash) -> u64 {
    let mut s = DefaultHasher::new();
    x.hash(&mut s);
    s.finish()
}
