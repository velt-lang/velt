//! Does the finished set of counted types hold what the program needs? A build may count more than
//! that: what an earlier pass asked for and the last one doesn't, or what the last build's types
//! brought (seed.rs). So two builds of a program can count different types and both be right. What
//! proves a set is the last pass, whose code is the program's: all that its facts ask for, closed
//! from nothing, lies in the set. A debug compiler asks that of every lowering.

use velt_sema::hir::{DefId, TyId};

use super::{Boxing, Set};
use crate::refusing::Refusal;
use crate::lower::{ice, record, Cx};
#[cfg(test)]
use crate::lower::{CYCLE_EDGES, LEFT_OUT, WALK_ANSWERS};

const NOT_COUNTED: &str = "is not in the counted set";

/// Did a lowering stop for its counted types being too few ([`Cx::check_needed`])?
pub(crate) fn not_counted(stopped: &Refusal) -> bool {
    stopped.0.contains(NOT_COUNTED)
}

/// One of the sets.
type SetOf<T> = fn(&Boxing) -> &Set<T>;

impl Cx<'_> {
    /// In a debug compiler: `b`, the finished set, holds what this pass's facts need.
    pub(in crate::lower) fn check_needed(&mut self, b: &Boxing) {
        if !cfg!(debug_assertions) {
            return;
        }
        let needs = self.needed();
        #[cfg(test)]
        let b = &self.without_left_out(b);
        if let Some((set, name)) = self.lacking(b, &needs) {
            ice(format_args!(
                "`{name}` {NOT_COUNTED} `{set}`, which this program needs it in"
            ));
        }
    }

    /// TRIAL: what this pass's facts ask for, where `b` has more: the start of a pass that is exact.
    /// With what `b` has more, by field and by name.
    pub(in crate::lower) fn surplus(&mut self, b: &Boxing) -> Option<(Boxing, String)> {
        let mut needs = self.needed();
        needs.env_traced.clone_from(&b.env_traced);
        needs.built_classes.clone_from(&b.built_classes);
        needs.iface_traced.clone_from(&b.iface_traced);
        (needs != *b).then(|| {
            let more = self.found_names(&needs, b).join("; ");
            let more = format!("{}: {more}", needs.changes(b));
            (needs, more)
        })
    }

    /// What this pass's facts ask for by themselves, with values held as the pass held them.
    fn needed(&mut self) -> Boxing {
        // Closing notes more of some facts, and where shares come from for the messages.
        let kept = (
            self.facts.clone(),
            self.shared_locks.clone(),
            self.share_from.clone(),
        );
        // The tests count what a pass asks itself, which this is no part of.
        #[cfg(test)]
        let counts = (WALK_ANSWERS.take(), CYCLE_EDGES.take());
        let needs = self.closed_from(Boxing::initial(self.hir));
        #[cfg(test)]
        {
            WALK_ANSWERS.set(counts.0);
            CYCLE_EDGES.set(counts.1);
        }
        (self.facts, self.shared_locks, self.share_from) = kept;
        needs
    }

    /// The names of the types and class hierarchies this pass needs counted
    /// (`VELT_DEBUG_COUNTED`).
    pub(in crate::lower) fn needed_names(&mut self) -> Vec<String> {
        let (needs, o) = (self.needed(), record::between());
        let types = needs.boxes.all(o).map(|&t| self.type_key(t));
        let classes = (needs.roots.all(o)).map(|&d| format!("class {}", self.def_name(d)));
        let mut names: Vec<String> = types.chain(classes).collect();
        names.sort();
        names
    }

    /// Something of `needs` that `has` lacks: the set, and its name.
    fn lacking(&self, has: &Boxing, needs: &Boxing) -> Option<(&'static str, String)> {
        let o = record::between();
        let types: [(&'static str, SetOf<TyId>); 11] = [
            ("boxes", |b| &b.boxes),
            ("interior", |b| &b.interior),
            ("identity_dyns", |b| &b.identity_dyns),
            ("transferred", |b| &b.transferred),
            ("weak", |b| &b.weak),
            ("array_views", |b| &b.array_views),
            ("record_views", |b| &b.record_views),
            ("tuple_views", |b| &b.tuple_views),
            ("frozen_arrays", |b| &b.frozen_arrays),
            ("lock_boxes", |b| &b.lock_boxes),
            ("lock_builds", |b| &b.lock_builds),
        ];
        for (name, of) in types {
            let has = of(has);
            if let Some(&t) = of(needs).all(o).find(|t| !has.contains(t)) {
                return Some((name, self.type_key(t)));
            }
        }
        let classes: [(&'static str, SetOf<DefId>); 6] = [
            ("roots", |b| &b.roots),
            ("recursive", |b| &b.recursive),
            ("weak_roots", |b| &b.weak_roots),
            ("lock_roots", |b| &b.lock_roots),
            ("dyn_to_any", |b| &b.dyn_to_any),
            ("gens_ask", |b| &b.gens_ask),
        ];
        for (name, of) in classes {
            let has = of(has);
            if let Some(&d) = of(needs).all(o).find(|d| !has.contains(d)) {
                return Some((name, self.def_name(d)));
            }
        }
        None
    }

    /// `b` without the type or class a test left out ([`LEFT_OUT`]).
    #[cfg(test)]
    fn without_left_out(&self, b: &Boxing) -> Boxing {
        let (mut b, o) = (b.clone(), record::between());
        LEFT_OUT.with_borrow(|out| {
            let Some(out) = out else { return };
            let types = b.boxes.all(o).copied();
            let types: Vec<TyId> = types.filter(|&t| self.type_key(t) != *out).collect();
            let name = |d: DefId| format!("class {}", self.def_name(d));
            let classes = b.roots.all(o).copied();
            let classes: Vec<DefId> = classes.filter(|&d| name(d) != *out).collect();
            b.boxes = Set::default();
            b.boxes.extend(types);
            b.roots = Set::default();
            b.roots.extend(classes);
            let builds = b.lock_builds.all(o).copied();
            let name = |t: TyId| format!("lock_builds {}", self.type_key(t));
            let builds: Vec<TyId> = builds.filter(|&t| name(t) != *out).collect();
            let name = |d: DefId| format!("gens_ask {}", self.def_name(d));
            let gens = b.gens_ask.all(o).copied();
            let gens: Vec<DefId> = gens.filter(|&d| name(d) != *out).collect();
            b.lock_builds = Set::default();
            b.lock_builds.extend(builds);
            b.gens_ask = Set::default();
            b.gens_ask.extend(gens);
        });
        b
    }
}
