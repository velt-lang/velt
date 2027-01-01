//! A lowering kept for `velt dev` (docs/internals/design/dev-warm-front-end.md step 3, "E"): the
//! final pass's context of a cold lowering, into which a reload of an edit of function bodies
//! alone lowers the functions of the edited files again, and only those (with what they newly
//! reach), instead of the whole program.
//!
//! The reload's checked program comes from the kept check of the same cold build
//! (`velt_sema::KeptCheck::reload`): its definitions and types keep their ids, and new ones
//! (an added closure) come after them. A splice is refused, and the caller lowers the whole
//! program, when the program differs in anything but those bodies as far as lowering can tell:
//! another type table, an interface that changed (`velt_sema::interface`) other than of a
//! closure of an edited file, types counted otherwise once the functions are lowered again, or a
//! diagnostic. A refused splice leaves no context: the next version is lowered cold and kept.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use velt_common::FileId;
use velt_sema::hir::{self, DefId, TyId};
use velt_sema::interface::Summary;

use super::boxing::told::News;
use super::can_throw::Reached;
use super::std_defs::StdDefs;
use super::whole::Whole;
use super::work_defs::work_def;
use super::{Cx, Work};
use crate::vir;
use crate::LowerOptions;

#[path = "kept_answers.rs"]
mod answers;
#[path = "reread.rs"]
mod reread;
pub(super) use answers::About;

#[path = "kept_places.rs"]
mod places;
use places::Places;
pub(super) use places::{files_of, InFile};

#[path = "kept_askers.rs"]
mod askers;

#[path = "kept_impls.rs"]
mod impls;
#[path = "kept_views.rs"]
mod views;

#[path = "kept_changes.rs"]
mod changes;
use changes::changed_closures;
pub use changes::other_types;

#[path = "delta.rs"]
mod delta;
pub use delta::{Changed, Delta};

#[path = "grown.rs"]
pub(super) mod grown;

#[path = "edited.rs"]
mod edited;
use edited::Edited;

/// The final pass's context of a cold lowering and the checked program it lowered, which it
/// borrows.
pub struct KeptLowering {
    // Dropped before `hir`, which it borrows.
    cx: Option<Box<Cx<'static>>>,
    hir: Option<Box<hir::Program>>,
    /// The counted types the lowering ended with: a splice keeps them.
    seed: super::CountedSeed,
    /// What the next start of `velt dev` on the program begins with.
    start: Option<super::CountedSeed>,
    /// The files each function's code has places of.
    places: Places,
    /// The interfaces of `hir`, when known ([`Self::with_interfaces`]).
    interfaces: Option<Arc<Summary>>,
    /// The program lowered before `hir`, which nothing reads any more ([`Self::settle`]).
    replaced: Option<Box<hir::Program>>,
}

impl Drop for KeptLowering {
    fn drop(&mut self) {
        self.cx = None;
    }
}

// SAFETY: the context and the program it borrows move together, and nothing outside them
// holds what they share (the `Rc`s of the context are its own; the programs `finish_kept`
// makes share nothing with it): a kept lowering is used on one thread at a time.
unsafe impl Send for KeptLowering {}

/// Whether what a save need not ask is asked all the same, and must be what there is: in a debug compiler, and
/// with `VELT_DEV_VERIFY=1`, which compares each version with a cold build.
fn verifies() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(debug_assertions)
        || *ON.get_or_init(|| std::env::var("VELT_DEV_VERIFY").is_ok_and(|v| v == "1"))
}

/// A refused splice: why, and the program handed to it.
pub type Refused = (String, Box<hir::Program>);

impl KeptLowering {
    /// Lower `program` as [`crate::lower_seeded`] does, keeping the final pass's context.
    pub fn lower(
        program: Box<hir::Program>,
        opts: &LowerOptions,
    ) -> Result<(vir::Program, super::CountedSeed, KeptLowering), Vec<velt_common::Diagnostic>>
    {
        // SAFETY: the context lives in the `KeptLowering` that owns `program`, and is dropped
        // first; the box keeps the program's address.
        let hir: &'static hir::Program = unsafe { &*(program.as_ref() as *const hir::Program) };
        let lower = |opts: &LowerOptions| super::lower_program_kept(hir, opts, true, true);
        let (p, diags, seeds, cx) = crate::from_start(opts, lower, |done| done.1.is_empty());
        if !diags.is_empty() {
            return Err(diags);
        }
        // The final pass has already handed the bodies to the program.
        let mut cx = cx.map(Box::new);
        let mut places = Places::default();
        if let Some(cx) = cx.as_mut() {
            // What an edit is compared with ([`Cx::relower`]).
            cx.check_can_throw();
            for (i, f) in (0u32..).zip(&p.funcs) {
                match cx.noted.get_mut(&vir::FuncId(i)) {
                    Some(noted) => places.insert_from(i, std::mem::take(&mut noted.files)),
                    None => places.insert(i, f),
                }
            }
            // A splice hands its few functions over whole.
            cx.packs_after = None;
        }
        let seed = seeds.version.unwrap_or_default();
        let kept = KeptLowering {
            cx,
            hir: Some(program),
            seed: seed.clone(),
            start: seeds.start,
            places,
            interfaces: None,
            replaced: None,
        };
        Ok((p, seed, kept))
    }

    /// How often this lowering solved what can throw (can_throw/): a save that leaves the answers what they were
    /// doesn't.
    pub fn throws_solved(&self) -> usize {
        self.cx.as_ref().map_or(0, |cx| cx.throws_solved)
    }

    /// What the program's next start begins with. `None` where that is nothing, or is taken.
    pub fn take_start(&mut self) -> Option<super::CountedSeed> {
        self.start.take()
    }

    /// Gives it the interfaces of its program (`Summary::of`), for the next splice to compare with.
    pub fn with_interfaces(mut self, of: Option<Arc<Summary>>) -> KeptLowering {
        self.interfaces = of;
        self
    }

    /// The interfaces of `program`, the next version, where they plainly are those of the last.
    pub fn same_interfaces(&self, program: &hir::Program) -> Option<Arc<Summary>> {
        let (known, last) = (self.interfaces.as_ref()?, self.hir.as_deref()?);
        let same = velt_sema::interface::plainly_same(last, program);
        if same && verifies() && **known != Summary::of(program) {
            super::ice("interfaces that plainly are the same differ");
        }
        same.then(|| known.clone())
    }

    /// Drops the program the last splice replaced: the dev host calls this once it has answered
    /// the reload, when nobody waits for it.
    pub fn settle(&mut self) {
        self.replaced = None;
    }

    /// The counted types of the lowering, which a splice keeps (`crate::lower_seeded`'s seed).
    pub fn seed(&self) -> &super::CountedSeed {
        &self.seed
    }

    /// Leaves their numbers to the functions `program`, the last version optimized, has after the
    /// lowering's own: the optimizer added them (the allocator's wrappers), and the functions it
    /// kept call them by number. A function a later splice adds comes after them.
    pub fn leave_numbers(&mut self, program: &vir::Program) {
        let Some(cx) = self.cx.as_mut() else {
            return;
        };
        for f in program.funcs.iter().skip(cx.funcs.len()) {
            cx.funcs.push(Some(vir::Function::new(
                f.symbol.clone(),
                f.params.clone(),
                f.ret,
                f.linkage,
            )));
        }
    }

    /// The checked program lowered last, the context dropped.
    pub fn into_hir(mut self) -> Box<hir::Program> {
        self.cx = None;
        self.hir
            .take()
            .unwrap_or_else(|| super::ice("a kept lowering without its program"))
    }

    /// The checked program lowered last.
    pub fn hir(&self) -> &hir::Program {
        self.hir
            .as_deref()
            .unwrap_or_else(|| super::ice("a kept lowering without its program"))
    }

    /// The types of [`Self::hir`], and after them those lowering made.
    pub fn types(&self) -> &hir::TyTable {
        match &self.cx {
            Some(cx) => &cx.types,
            None => &self.hir().types,
        }
    }

    /// Takes the checked program out to `edit` it in place, which changes nothing but the values
    /// of literals and positions; [`Self::splice`] then takes it back without comparing it with
    /// what it was. `Err`: `edit`'s, which left it alone.
    pub fn edited(
        &mut self,
        edit: impl FnOnce(&mut hir::Program) -> Result<(), String>,
    ) -> Result<Box<hir::Program>, String> {
        // The context borrows the program: nothing reads it there until `splice` gives the
        // context the program again.
        let mut program = self.hir.take().ok_or("no program kept")?;
        match edit(&mut program) {
            Ok(()) => Ok(program),
            Err(why) => {
                self.hir = Some(program);
                Err(why)
            }
        }
    }

    /// Lower `program`, a reload whose edits are in function bodies of `files` alone, into the
    /// kept context: the functions defined in `files` again, and those elsewhere whose code has
    /// places of `files` (a body edit moves the lines and columns after it), with what they newly
    /// reach. `interfaces`: those of `program`, when known. `values`: the save changes values alone, which these
    /// functions and constants hold. Refused, nothing is kept and the program comes back, to be lowered whole.
    pub fn splice(
        mut self,
        program: Box<hir::Program>,
        interfaces: Option<Arc<Summary>>,
        (files, values): (&[FileId], Option<&[DefId]>),
        opts: &LowerOptions,
    ) -> Result<(Delta, KeptLowering), Refused> {
        // Without one, `program` is the kept one with other literals ([`Self::edited`]).
        let literals = self.hir.is_none();
        let mut closures_changed = FxHashSet::default();
        let mut files = files.to_vec();
        if let Some(old) = self.hir.as_deref() {
            files = with_shaders(old, &program, &files);
            let of = |known: Option<Arc<Summary>>, p: &hir::Program| {
                debug_assert!(
                    known.as_ref().is_none_or(|s| **s == Summary::of(p)),
                    "ICE: the interfaces of another program"
                );
                known.unwrap_or_else(|| Arc::new(Summary::of(p)))
            };
            let was = of(self.interfaces.take(), old);
            let is = of(interfaces, &program);
            closures_changed = match changed_closures((old, &was), (&program, &is), &files) {
                Ok(changed) => changed,
                Err(why) => return Err((why, program)),
            };
            self.interfaces = Some(is);
        }
        let files = &files[..];
        let Some(cx) = self.cx.as_mut() else {
            return Err(("no lowering kept".into(), program));
        };
        // SAFETY: as in `lower`; the old program is dropped only once the context no longer
        // borrows it (`std_fns`, `names` and `hook_externs`, whose keys are its definitions'
        // names, are the only other borrows, cleared here).
        cx.hir = Whole::new(unsafe { &*(program.as_ref() as *const hir::Program) });
        cx.known_types = cx.types.len();
        cx.types.add_after(&program.types);
        cx.types.left.stays_in(&program.types.left);
        cx.std_fns = std::cell::OnceCell::new();
        if !literals {
            cx.prelude_defs = std::cell::OnceCell::new();
        }
        debug_assert!(
            (cx.prelude_defs.get())
                .is_none_or(|kept| kept.same(&StdDefs::of(cx.hir, super::record::between()))),
            "ICE: a save of literals names std's definitions otherwise"
        );
        cx.names = std::cell::OnceCell::new();
        cx.name_numbers = std::cell::OnceCell::new();
        // Keyed by this program's types and definitions.
        cx.fn_views = None;
        cx.anon.forget_ops();
        cx.hook_externs = std::cell::OnceCell::new();
        // Before anything is asked of them.
        if (self.hir.as_deref()).is_some_and(|old| old.defs.len() < program.defs.len()) {
            cx.count_new();
        }
        let there = (self.hir.as_deref()).map_or(vec![], |old| cx.there_now(old));
        let again =
            (self.hir.as_deref()).map_or(vec![], |old| reread::others(old, &program, files));
        let moved = (self.hir.as_deref()).map_or(vec![], |old| reread::moved(old, &program));
        let before = (cx.locs.as_deref()).map(|had| edited::lines(had, files));
        self.replaced = self.hir.replace(program);
        cx.locs = opts.source_map.map(|sm| {
            let had = cx.locs.take().and_then(std::rc::Rc::into_inner);
            let new = || super::srcloc::LocMap::new(sm, opts);
            had.map_or_else(new, |l| l.again(sm, opts)).into()
        });
        if let Some(name) = there.first() {
            // Who asked may have told others: the program is lowered whole.
            self.cx = None;
            let program = self.hir.take().unwrap_or_else(|| super::ice("no program"));
            let more = there.len() - 1;
            return Err((
                format!("the edit changes `{name}` and {more} more that code asked about"),
                program,
            ));
        }
        // (Where values are made is said of all functions of a file: that report has them all lowered.)
        let only = match (values, &cx.locs, before, self.hir.as_deref()) {
            (Some(values), Some(now), Some(before), Some(program)) if !cx.report_sites => {
                edited::only(program, files, (&before, now), values)
            }
            _ => None,
        };
        let (only, holds) = match only {
            Some((only, own)) => {
                let lowered = cx.work_map.iter().map(|(w, id)| (id.0, cx.built_of(w)));
                let guests = edited::guests(lowered, (files, &own), &self.places);
                (Some(only), guests)
            }
            None => (None, self.places.of(files)),
        };
        let files = Edited {
            files: files.to_vec(),
            only,
        };
        let old = self.replaced.as_deref();
        match cx.relower(&files, (old, &again, &moved), &holds, literals) {
            Ok(built) => {
                // (The first change copies a seed that is shared.)
                let slots = cx.needed_slots();
                if self.seed.slots != slots {
                    self.seed.slots = slots;
                }
                if std::mem::take(&mut cx.counts_more) {
                    let now = cx.boxing.clone();
                    let now = cx.seed(&now);
                    self.seed.count_as(now);
                }
                let [sources, tagged] = cx.extra_names();
                if self.seed.sources != sources || self.seed.tagged != tagged {
                    (self.seed.sources, self.seed.tagged) = (sources, tagged);
                }
                // A closure in an edited file can be lowered in place. Its new code
                // must still agree with callers and captures from the running version.
                if !closures_changed.is_empty() {
                    self.seed.refresh_closures(cx, &closures_changed);
                }
                self.seed.refresh_passing(cx, &built);
                if old.is_some_and(|old| {
                    old.defs.len() < cx.hir.all_defs(super::record::between()).len()
                }) {
                    self.seed.refresh_declared(cx);
                }
                if let Some(program) = self.hir.as_deref() {
                    self.seed.uses_std(program, None);
                }
                let delta = cx.delta(built.into_iter());
                for (i, f) in &delta.funcs {
                    self.places.insert(*i, f);
                }
                Ok((delta, self))
            }
            Err(why) => {
                self.cx = None;
                let program = self.hir.take().unwrap_or_else(|| super::ice("no program"));
                Err((why, program))
            }
        }
    }
}

/// `files`, and those of functions that hold a shader's text the edit changed: the text of
/// `gpuCode(shade)` is made of the functions `shade` calls, whatever file they are in.
fn with_shaders(old: &hir::Program, new: &hir::Program, files: &[FileId]) -> Vec<FileId> {
    let mut all = files.to_vec();
    let changed = (new.gpu_code.iter()).filter(|code| !old.gpu_code.contains(code));
    all.extend(changed.map(|&(file, _)| file));
    all.sort_unstable_by_key(|f| f.0);
    all.dedup();
    all
}

impl Cx<'_> {
    /// Lower the functions defined in `files` again and those at `holds`, then what they reach that
    /// is not lowered yet, and the functions built from everything else (`velt_main`, the function
    /// tables). `again`: the definitions whose code may be another ([`reread::others`]), and the
    /// numbers that are other functions' now ([`reread::moved`]), of what they were in `old`, the
    /// program before.
    /// `literals`: only values of literals changed.
    fn relower(
        &mut self,
        files: &Edited,
        (old, again, moved): (Option<&hir::Program>, &[DefId], &[DefId]),
        holds: &FxHashSet<u32>,
        literals: bool,
    ) -> Result<Vec<usize>, String> {
        // What is lowered is kept by the function's number: its callers would call the other one.
        let built = |d: DefId| self.work_map.keys().any(|w| self.built_of(w) == Some(d));
        if let Some(&d) = moved.iter().find(|&&d| built(d)) {
            let name = match self.hir.def(d) {
                hir::Def::Fn(f) => f.name.as_str(),
                _ => "a type",
            };
            return Err(format!(
                "the edit gives the number of a function made after the bodies to `{name}`"
            ));
        }
        let of_slots = self.more_slots(old)?;
        let more_state = self.module_desc.is_none();
        let constants = |cx: &Self| -> Vec<DefId> {
            let known = cx.known_calls.iter();
            known.flat_map(|k| k.of_constants()).collect()
        };
        let mut shared: FxHashSet<DefId> = constants(self).into_iter().collect();
        let between = super::record::between();
        let was = self.read_before(old, again, between);
        self.calls_again(again)?;
        shared.extend(constants(self));
        if literals {
            // No value of one that may be another says what throws (velt_sema `kept_literals.rs`).
            self.check_can_throw();
        } else if let Some(known) = self.answers_as_before((old, was), again, &shared, between) {
            // (A closure's answers are asked for again: one another function makes now has its number.)
            let before = self.can_throw.replace(known.clone());
            let closure = |d| before.iter().chain([&known]).any(|c| c.knows_closure(d));
            (self.instances_throw).retain(|(d, _), _| !closure(*d));
            self.check_can_throw();
        } else if let Some(before) = self.can_throw.take() {
            // Callers elsewhere are compiled for what throws.
            self.calm = None;
            let now = self.can_throw(between);
            let mut reached = vec![];
            for (&d, old) in again.iter().zip(old.into_iter().cycle()) {
                match self.reached(d, old, (&before, &now)) {
                    Reached::Before => {}
                    Reached::Newly => reached.push(d),
                    Reached::Otherwise => {
                        let name = &self.fn_def(d).name;
                        return Err(format!(
                            "the edit changes what can throw (`{name}` is back, and otherwise)"
                        ));
                    }
                }
            }
            let p = self.hir.program(between);
            if let Some(of) =
                before.other_answers(&now, (p, &mut self.types), again, &shared, &reached)
            {
                return Err(format!("the edit changes what can throw ({of})"));
            }
            // What was found of a closure's number is another closure's now. (One the edit removed
            // keeps its answer, and so its signature.)
            (self.instances_throw).retain(|(d, _), _| !now.knows_closure(*d));
        } else if let Some(of) = self.calm_still(between) {
            return Err(format!("the edit changes what can throw ({of})"));
        }
        let hir = self.hir;
        let edited = |d: DefId| files.has(hir.program(between), d);
        // What was lowered of one that is gone stays: a program made before may still run it.
        let gone = |d: DefId| matches!(hir.def(d), hir::Def::Absent);
        let edited_constant = |d: DefId| match hir.def(d) {
            hir::Def::Global(g) => files.only.is_none() && files.files.contains(&g.span.file),
            _ => false,
        };
        // Built from everything else: the function tables and the function releasing the
        // static atomics. (`velt_main` is not built again: what it depends on, whether a task
        // is pinned, is checked to stay as it was.)
        let table = |w: &Work| {
            matches!(
                w,
                Work::Glue(
                    super::Glue::FnLength
                        | super::Glue::FnName
                        | super::Glue::FnKind
                        | super::Glue::FnTakesValue
                        | super::Glue::ArrowCode(_),
                    _
                )
            )
        };
        let last = |w: &Work| matches!(w, Work::StaticsDrop) || table(w);
        let mut redo: Vec<(vir::FuncId, Work)> = (self.work_map.iter())
            .filter(|(w, id)| {
                self.built_of(w).is_some_and(|d| {
                    !gone(d) && (edited(d) || edited_constant(d) || holds.contains(&id.0))
                })
                    // Without a function for each initializer, it is all of them.
                    || matches!(w, Work::ModuleInit(..)) && !self.jit
            })
            .map(|(w, &id)| (id, w.clone()))
            .collect();
        redo.extend(of_slots);
        let mut after: Vec<(vir::FuncId, Work)> = (self.work_map.iter())
            .filter(|(w, _)| last(w))
            .map(|(w, &id)| (id, w.clone()))
            .collect();
        redo.sort_by_key(|(id, _)| id.0);
        after.sort_by_key(|(id, _)| id.0);
        for (id, _) in &redo {
            self.funcs[id.0 as usize] = None;
            self.building.remove(id);
        }
        let (works, functions) = (self.work_map.len(), self.funcs.len());
        // `velt_main`, never built again, runs a synchronous `main` as a root task when the
        // program reaches tasks (entry.rs): an edit that first starts one needs it built again.
        let tasks = self.reaches_tasks();
        // Module state's accesses go through the executor's hooks when the program runs on it,
        // and the release of the static atomics is registered when the code uses one holding a
        // reference (module_state.rs, static_atomic.rs): both decided once per program.
        let (sched, statics) = (self.module_sched(), self.statics_used());
        let sites = self.facts.take_sites();
        let (gone, owned) = self.forget_gone(old);
        let told = self.told(owned);
        let types = self.types.len();
        // A table may be another now, whose elements' code reads them where they stand; that code
        // is in one of `files` too.
        self.tables.retain(|d, _| !edited_constant(*d));
        // What lowering memoized of an edited function's body, which callers in other files read
        // when they were lowered: answered again, and compared below.
        let same_callees = self.read_again(old, again, moved)?;
        let more = match old {
            Some(old) => {
                let impls = self.more_impls(old)?.into_iter().map(About::Impls);
                let impls: Vec<About> = impls.collect();
                [impls, self.other_views(old)?, self.other_extras(old)?].concat()
            }
            None => vec![],
        };
        let had = old.map_or(usize::MAX, |old| old.defs.len());
        let asked = self.forget_answers(files, literals, same_callees, (more, had));
        self.built_log = Some(vec![]);
        self.need_loud_slots();
        for (id, work) in &redo {
            self.build_now(*id, work);
        }
        self.drain_splice();
        self.build_iface_glues();
        // The function tables list the functions that are values, with their names: the same with other
        // values of literals, unless one is lowered now that was not.
        if literals && self.work_map.len() == works {
            after.retain(|(_, w)| !table(w));
        }
        for (id, _) in &after {
            self.funcs[id.0 as usize] = None;
            self.building.remove(id);
        }
        for (id, work) in &after {
            self.build_now(*id, work);
        }
        self.drain_splice();
        self.build_iface_glues();
        if self.reaches_tasks() != tasks {
            return Err("the edit starts tasks where the program started none".into());
        }
        if self.module_sched() != sched {
            return Err("the edit makes the program run on the executor".into());
        }
        if self.statics_used() != statics {
            return Err("the edit uses a static atomic holding a reference".into());
        }
        let readers = self.same_answers(asked)?;
        self.build_readers_again(readers)?;
        let others = self.askers_of_held(&told)?;
        self.build_readers_again(others)?;
        let others = self.reached_otherwise(more_state || self.told_of_reach(&told));
        self.build_readers_again(others)?;
        self.build_fn_tables();
        // What lowering learns of the program as it goes (`boxing::Facts`) only grows: the same
        // facts after the edited functions are lowered again mean no other function would be
        // lowered otherwise (its counting, its parameter attributes, the glue it gets).
        let new_sites = self.facts.take_sites();
        let news = self.told_since(told);
        if let News::ForOthers(what) = news {
            return Err(format!(
                "the edit tells lowering something new of the program ({what})"
            ));
        }
        self.facts.keep_sites(&sites, &files.files);
        self.facts.keep_sites(&new_sites, &[]);
        // The counted types are closed over the facts, the declarations and types, and what the bodies
        // capture and hold in variables.
        let as_counted = matches!(news, News::Nothing)
            && !gone
            && self.types.len() == types
            && (literals || old.is_some_and(|old| self.same_parts(old, &files.files)));
        if as_counted && verifies() {
            self.check_closed();
        }
        if !as_counted {
            let mut next = self.close_boxing();
            next = self.grown(next)?;
            if next.looks_into_others(&self.boxing) {
                self.trace_again(&next)?;
                next = self.close_boxing();
            }
            if next != self.boxing && self.boxing.same_but_interior(&next) {
                self.build_askers_again(&next)?;
                next = self.close_boxing();
            }
            if next != self.boxing {
                let changes = self.boxing.changes(&next);
                return Err(format!("the edit counts other types: {changes}"));
            }
        }
        if let Some(name) = self.is_there_twice(functions) {
            return Err(format!("`{name}` is in the program again"));
        }
        self.unfreeze_module_reach();
        self.version_deferred();
        let diags = [
            self.nothing_clash_diagnostics(),
            self.too_large_diagnostics(),
            self.fresh_fn_diagnostics(),
            self.counted_atomic_diagnostics(),
            self.counted_lock_diagnostics(),
            self.atomic_copy_diagnostics(),
            self.unavailable_diagnostics(),
            self.unreduced_diagnostics(),
            self.instance_diagnostics(),
        ];
        if let Some(d) = diags.iter().flatten().next() {
            return Err(format!("lowering reports: {}", d.message));
        }
        if self.funcs.iter().any(Option::is_none) {
            return Err("a function was left unlowered".into());
        }
        if !self.missed.is_empty() {
            return Err("a function throws that was found not to".into());
        }
        if let Some(name) = self.made_otherwise() {
            return Err(format!("the edit changes how `{name}` gives its result"));
        }
        let built = self.built_log.take().unwrap_or_default();
        if let Some(d) = self.wrong_form(Some(&built.iter().copied().collect())) {
            return Err(format!("lowering reports: {}", d.message));
        }
        Ok(built.into_iter().map(|f| f.0 as usize).collect())
    }

    /// The definition `work` builds an instance or a part of: a function, or the module-level variable
    /// whose initializer it is.
    fn built_of(&self, work: &Work) -> Option<DefId> {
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
    fn build_readers_again(&mut self, readers: Vec<vir::FuncId>) -> Result<(), String> {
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
    fn trace_again(&mut self, next: &super::boxing::Boxing) -> Result<(), String> {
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

    /// A function lowered since there were `before` whose symbol one before it has: a part of std that was taken
    /// out, whose definitions have other numbers as it comes back. What was lowered of it first is still there.
    fn is_there_twice(&self, before: usize) -> Option<String> {
        let (old, new) = self.funcs.split_at(before);
        let new: FxHashSet<&str> = (new.iter().flatten()).map(|f| f.symbol.as_str()).collect();
        if new.is_empty() {
            return None;
        }
        let mut old = old.iter().flatten().map(|f| f.symbol.as_str());
        old.find(|s| new.contains(s)).map(crate::mangle::demangle)
    }

    /// The functions `which` as a [`Delta`], with the program's tables.
    fn delta(&mut self, which: impl Iterator<Item = usize>) -> Delta {
        self.fill_registry();
        let mut which: Vec<usize> = which.collect();
        which.sort_unstable();
        which.dedup();
        Delta {
            funcs: self.take_bodies(which.into_iter()),
            len: self.funcs.len(),
            #[cfg(debug_assertions)]
            whole: delta::tables(&self.aggs, &self.statics),
            aggs: self.aggs.take_new(),
            externs: self.externs.clone(),
            statics: self.statics.take_new(),
            files: self
                .locs
                .as_ref()
                .map(|m| m.files.clone())
                .unwrap_or_default(),
            debug_types: self
                .debug
                .as_ref()
                .map(|d| d.types.clone())
                .unwrap_or_default(),
        }
    }

    /// A reload needs only the signatures and attributes of the functions already lowered, and what
    /// is noted of them (noted.rs). Other users of the final context keep the bodies too.
    pub(super) fn kept_functions(&mut self, hand_over: bool) -> Vec<vir::Function> {
        match hand_over {
            true => (0..self.funcs.len())
                .filter_map(|i| self.take_body(i))
                .collect(),
            false => self.funcs.iter().flatten().cloned().collect(),
        }
    }

    /// Function `i` as it was built, for the optimizer. What is left of it here has no body.
    fn take_body(&mut self, i: usize) -> Option<vir::Function> {
        let id = vir::FuncId(i as u32);
        let f = self.funcs.get_mut(i)?.as_mut()?;
        let whole = f.take_body();
        if !whole.is_packed() {
            self.noted.insert(id, super::noted::Noted::of(&whole));
        }
        Some(whole)
    }

    /// Hand over only the bodies built by a splice.
    fn take_bodies(&mut self, which: impl Iterator<Item = usize>) -> Vec<(u32, vir::Function)> {
        which
            .filter_map(|i| Some((i as u32, self.take_body(i)?)))
            .collect()
    }

    /// Build what is queued, the function releasing the static atomics last. (Module state's
    /// accesses are built at once: whether the program runs on the executor is known, and kept,
    /// `module_sched`.)
    fn drain_splice(&mut self) {
        loop {
            while let Some((fid, work)) = self.queue.pop_front() {
                if matches!(work, Work::StaticsDrop) && !self.queue.is_empty() {
                    self.queue.push_back((fid, work));
                    continue;
                }
                self.build_now(fid, &work);
            }
            // Slots of the module state the edited code reads and the program had left out.
            if !self.settle_slots() {
                return;
            }
        }
    }
}
