//! Who asked about the types that an edit has values of borrowed inside a counted object, and is lowered again for
//! that (kept.rs).

use super::super::boxing::changes::Grew;
use super::super::boxing::told::News;
use super::super::boxing::Boxing;
use super::super::work_defs::work_def;
use super::super::{Cx, Work};
use super::About;
use crate::vir;
use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId, TyId, TyKind};

impl Cx<'_> {
    /// More types have values borrowed inside a counted object in `next`, which is as the counted types are but
    /// for that. The set answers one question only (`Cx::unique_refs`): who was told that no other reference to a
    /// value of such a type may be is lowered again. Nobody was of a type that is new in the program.
    pub(super) fn build_askers_again(&mut self, next: &Boxing) -> Result<(), String> {
        let mut askers = vec![];
        for t in self.boxing.new_interior(next) {
            for asker in self.readers.remove(&About::Unique(t)).into_iter().flatten() {
                let Some(asker) = asker else {
                    return Err("the edit changes whether references to a value are unique".into());
                };
                askers.push(asker);
            }
        }
        self.boxing.add_interior(next);
        self.counts_more = true;
        if askers.is_empty() {
            return Ok(());
        }
        self.again_as_before(askers)
    }

    /// Builds `of` again, which are other code now: they may tell something new as an edited function may.
    fn again_as_before(&mut self, of: Vec<vir::FuncId>) -> Result<(), String> {
        let once = |cx: &mut Self| (cx.reaches_tasks(), cx.module_sched(), cx.statics_used());
        let was = once(self);
        let sites = self.facts.take_sites();
        let told = self.told(Default::default());
        self.build_readers_again(of)?;
        self.build_fn_tables();
        if once(self) != was {
            return Err("other code for how values are held needs the whole program".into());
        }
        let new_sites = self.facts.take_sites();
        if let News::ForOthers(what) = self.told_since(told) {
            return Err(format!(
                "other code for how values are held tells lowering something new of the program ({what})"
            ));
        }
        self.facts.keep_sites(&sites, &[]);
        self.facts.keep_sites(&new_sites, &[]);
        Ok(())
    }

    /// Counts the object types that came with a save that adds definitions, before anything of it is lowered.
    /// Whether one has to be is known only once all is lowered, and how its values are laid out goes by it. A count
    /// more changes nothing but how much is counted, and the next version goes on from it (boxing/seed.rs).
    pub(super) fn count_new(&mut self) {
        let proxies = self.boxing.has_proxy_types();
        for t in (self.known_types as u32..self.types.len() as u32).map(TyId) {
            if self.mentions_ph(t) || self.mentions_params(t) || self.asking(|cx| cx.canon(t)) != t
            {
                continue;
            }
            let object = matches!(self.raw_kind(t), TyKind::Adt(d, _)
                if matches!(self.hir.def(*d), hir::Def::Adt(a) if a.kind == hir::AdtKind::Anon && !a.is_copy));
            if object && self.copied_object(t) && !self.is_function_object(t) {
                debug_assert!(
                    !self.lay.drop_memo.contains_key(&t),
                    "ICE: {t:?} was asked about"
                );
                self.boxing.count(t, proxies);
                self.counts_more = true;
            }
        }
    }

    /// `next`, what the counted types closed to, with the program counted as it says where it only has more of
    /// types that came with the save: no other function has one, and those the save built are built again, as a
    /// further pass of a whole lowering does. (How many closures of a type the trace glue looks into is left.)
    pub(super) fn grown(&mut self, mut next: Boxing) -> Result<Boxing, String> {
        const PASSES: usize = 8;
        let known = self.known_types;
        for _ in 0..PASSES {
            let Some(grew) = self.boxing.grew_by_new(&next, |t| t.0 as usize >= known) else {
                break;
            };
            self.boxing.take_but_traced(&next);
            let again: Vec<vir::FuncId> = match grew {
                Grew::Nothing => break,
                // One function asks for these, the trace glue of a `Proxy`. (Besides it whether there is one at all
                // is asked, for what values refer to: refs.rs. A `Proxy` itself is one.)
                Grew::ProxyTargets => {
                    let readers = self.readers.get(&About::ProxyTraced).into_iter().flatten();
                    readers.filter_map(|f| *f).collect()
                }
                Grew::Counted => {
                    self.counts_more = true;
                    self.built_log.iter().flatten().copied().collect()
                }
            };
            self.again_as_before(again)?;
            next = self.close_boxing();
        }
        Ok(next)
    }

    /// The definition `work` builds an instance or a part of: a function, or the module-level variable
    /// whose initializer it is.
    pub(super) fn built_of(&self, work: &Work) -> Option<DefId> {
        match work {
            Work::ModuleSlot(i) => {
                let state = self.hir.module_state().filter(|m| !m.is_gone(*i))?;
                state.slots.get(*i as usize).copied()
            }
            Work::Constant(d) => Some(*d),
            w => work_def(w),
        }
    }

    /// Lowers the functions `readers`, whose bodies the edit left alone, again with the answers as they
    /// are now. Not one with a state of its own (async, a generator), which others have too.
    pub(super) fn build_readers_again(&mut self, readers: Vec<vir::FuncId>) -> Result<(), String> {
        if readers.is_empty() {
            return Ok(());
        }
        let wanted: FxHashSet<vir::FuncId> = readers.into_iter().collect();
        let mut again = vec![];
        for (work, &id) in self.work_map.iter().filter(|(_, id)| wanted.contains(id)) {
            let plain = |d: DefId| match self.hir.def(d) {
                hir::Def::Fn(f) => !f.is_async && !f.is_generator,
                _ => true,
            };
            // What was lowered of one that is gone stays, as values of it do.
            let gone = |d| matches!(self.hir.def(d), hir::Def::Absent);
            if self.built_of(work).is_some_and(gone) {
                continue;
            }
            let glue = matches!(work, Work::Glue(..) | Work::EnvTrace(..));
            if !glue && !self.built_of(work).is_some_and(plain) {
                return Err("the edit changes what an async function's callee stores".into());
            }
            again.push((id, work.clone()));
        }
        again.sort_by_key(|(id, _)| id.0);
        for (id, _) in &again {
            self.funcs[id.0 as usize] = None;
            self.building.remove(id);
        }
        for (id, work) in &again {
            self.build_now(*id, work);
        }
        self.drain_splice();
        self.build_iface_glues();
        Ok(())
    }

    /// The trace glue of a function value looks into the closures that `next` has of its type, one more or fewer
    /// (glue/trace_env.rs): lowered again, with the collector's table, which names them too.
    pub(super) fn trace_again(&mut self, next: &Boxing) -> Result<(), String> {
        let others = self.boxing.look_into(next);
        self.refs.closures.clear();
        let asked: Vec<TyId> = (self.readers.keys())
            .filter_map(|about| match about {
                About::Traced(t) => Some(*t),
                _ => None,
            })
            .collect();
        let mut again = FxHashSet::default();
        for t in asked {
            if self.cycle_key(t).is_some_and(|k| others.contains(&k)) {
                let readers = self.readers.get(&About::Traced(t)).into_iter().flatten();
                again.extend(readers.flatten());
            }
        }
        self.build_readers_again(again.into_iter().collect())?;
        self.cycle_table_fill();
        self.drain_splice();
        Ok(())
    }
}
