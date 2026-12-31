//! A kept check (docs/internals/design/dev-warm-front-end.md step 3, "C2"): a clone of a check's
//! context, made before the finishing steps consume it, together with everything it borrows,
//! for the dev host to keep between saves and check edited bodies again in.
//!
//! A `Ctx<'m>` borrows the modules it checks for `'m`: the driver's parsed modules, or the
//! source rewrites' copy of them (`check_timed`), the modules generators made during the check, and
//! the std modules loaded on demand, which the driver's `StdLoads` holds. A kept check owns all of
//! them. The check hands over the clone, the rewritten modules it borrows and the generated ones
//! (`Generator::into_modules`) as a [`PendingKept`]; the driver then gives it its parsed
//! modules and its `StdLoads` ([`PendingKept::adopt`]), which checks, by their heap addresses,
//! that they are the very ones the clone borrows, and only then is there a [`KeptCheck`].
//!
//! The clone shares no generator and loads no std module (`gen.generate` and `loads` are taken
//! out): a body checked again that would generate code or load std falls back to the cold
//! check. A check that checked another copy of the modules than the driver's (a script whose
//! variables `script_locals` moved into `main`) keeps nothing.
//!
//! Safety, in one place: the clone's `'m` is erased to `'static`. That is sound because
//! everything it borrows is owned by the same value and kept at the same heap address (the
//! buffers of `Vec`s and the contents of `Box`es move with their owner without moving), and
//! the clone is dropped first ([`Owned`]'s `Drop`). Dropping a `Ctx` reads nothing through its
//! borrows (they are plain references and the maps hold them as keys), so dropping a
//! `PendingKept` that was never adopted, after the driver's modules are gone, is sound too. A
//! kept check crosses from sema's thread to the driver's: every `Rc` in the clone is shared only
//! with the context it was cloned from, which is dropped on sema's thread before the thread is
//! joined (the join orders that drop before any use on the driver's side).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnSource};
use crate::generated::Slots;
use crate::hir::DefId;
use crate::kept_again::{check_again, reaches_more};
use crate::kept_c::CRead;
use crate::kept_copies::{Copies, Shallow};
use crate::kept_literals::{self, GpuCode, Reloaded};
use crate::kept_owned::{Ends, Late, Loader, Owned};
use crate::kept_probe::{probe, Probed};
use crate::kept_reload::{
    code_at, find_edited, find_fn, others_stay, same_at, same_nested_items, same_source, Code,
};
use crate::kept_versions::{Version, Versions};
use crate::std_load::StdLoads;
use crate::SourceModule;

/// The heap address and length of a module slice: what a kept check checks the driver's
/// modules against.
type Place = (usize, usize);

fn place(modules: &[SourceModule]) -> Place {
    match modules.len() {
        // An empty slice's address means nothing: every empty one is the same place.
        0 => (0, 0),
        n => (modules.as_ptr() as usize, n),
    }
}

thread_local! {
    /// The check's context after its bodies were checked (`crate::analyze`), the last round's.
    static STASH: RefCell<Option<Detached>> = const { RefCell::new(None) };
    /// Set on sema's thread for one check: keep the check of exactly these modules.
    static REQUEST: Cell<Option<Place>> = const { Cell::new(None) };
    /// What the check kept, for [`take`].
    static OFFER: RefCell<Option<PendingKept>> = const { RefCell::new(None) };
}

/// Keep a clone of `cx`, whose bodies are checked and whose later passes are yet to run, for a
/// reload to check edited bodies again from (the latest round's replaces an earlier one's).
pub(crate) fn stash(cx: &mut Ctx<'_>) {
    let copy = crate::kept_copies::to_keep(cx);
    STASH.with(|s| *s.borrow_mut() = Some(detach(copy)));
}

/// Ask the check about to run on this thread to keep itself, if it checks `modules`. The
/// request lasts while the guard returned lives: a check that panics leaves none behind.
pub(crate) fn request(modules: &[SourceModule]) -> Request {
    REQUEST.with(|r| r.set(Some(place(modules))));
    OFFER.with(|o| o.borrow_mut().take());
    STASH.with(|s| s.borrow_mut().take());
    Request
}

/// Clears this thread's request when dropped ([`request`]).
pub(crate) struct Request;

impl Drop for Request {
    fn drop(&mut self) {
        REQUEST.with(|r| r.set(None));
    }
}

/// What the check kept, and the request cleared.
pub(crate) fn take() -> Option<PendingKept> {
    REQUEST.with(|r| r.set(None));
    STASH.with(|s| s.borrow_mut().take());
    OFFER.with(|o| o.borrow_mut().take())
}

/// Does the check of `modules` keep itself?
pub(crate) fn wanted(modules: &[SourceModule]) -> bool {
    REQUEST.with(|r| r.get()) == Some(place(modules))
}

/// A clone whose borrows are no longer tracked: [`offer`] gives it the owners of what it
/// borrows, at the end of the check; dropped instead, it reads nothing through them.
pub(crate) struct Detached(Ctx<'static>);

/// The clone `cx` detached from the lifetime of what it borrows (module docs).
pub(crate) fn detach(cx: Ctx<'_>) -> Detached {
    // SAFETY: module docs. `offer` moves the owners of what it borrows into the same value, at
    // stable addresses; until then it is only dropped, which reads nothing through them.
    Detached(unsafe { std::mem::transmute::<Ctx<'_>, Ctx<'static>>(cx) })
}

/// A rewrite's modules, where the clone may borrow them: their address (if any) and their
/// owner, boxed.
pub(crate) type Stage = (Option<*const SourceModule>, Box<dyn Any>);

/// Offer the clone `cx` of the check of `input` and the generated `sources` given with it (and those
/// a generator `made` during it, which the kept check takes over), whose final modules are at
/// `checked`, and whose last round began with `assumed`: of the rewrite `stages`, the one holding
/// them is kept (none
/// when `checked` is `input`). `loads`: the id of the driver's `StdLoads` the check borrowed
/// from, if any.
pub(crate) fn offer(
    Detached(mut cx): Detached,
    input: &[SourceModule],
    (sources, made): (&[SourceModule], Slots),
    checked: (*const SourceModule, usize),
    stages: Vec<Stage>,
    loads: Option<usize>,
    assumed: Assumed,
) {
    let (checked, checked_len) = checked;
    cx.loads = None;
    cx.gen.generate = None;
    let stage = match checked == input.as_ptr() {
        true => None,
        false => match stages.into_iter().find(|(at, _)| *at == Some(checked)) {
            Some((_, owner)) => Some(owner),
            // ICE-free: a check whose modules nothing here owns keeps nothing.
            None => return,
        },
    };
    let ends = Ends {
        diags: std::mem::take(&mut cx.diags),
        rounds_warned: cx.for_reload.rounds_warned,
        modules: cx.modules.clone(),
        definitions: cx.defs.len(),
    };
    let stashed = STASH.with(|s| s.borrow_mut().take());
    let before_passes = stashed.is_some();
    let ctx = match stashed {
        Some(Detached(mut b)) => {
            // What the passes made of the context is a third of a kept check, and nobody's to read.
            drop(cx);
            b.loads = None;
            b.gen.generate = None;
            b.note_late_classes(&assumed);
            crate::kept_copies::share(&mut b);
            b
        }
        None => cx,
    };
    let pending = PendingKept {
        owned: Owned {
            ctx: ManuallyDrop::new(Box::new(ctx)),
            before_passes,
            ends,
            stage,
            made,
            input: None,
            sources: None,
            loads: None,
            assumed,
        },
        input: place(input),
        sources: place(sources),
        checked: (checked as usize, checked_len),
        loads,
    };
    OFFER.with(|o| *o.borrow_mut() = Some(pending));
}

/// A kept check that still borrows the driver's modules and std loads: [`PendingKept::adopt`]
/// takes them over.
pub struct PendingKept {
    owned: Owned,
    input: Place,
    sources: Place,
    /// Where the rewrites' copy the context checked is (in `owned.stage`, when it is one).
    checked: Place,
    loads: Option<usize>,
}

// SAFETY: module docs (the clone's `Rc`s were shared only with a context dropped before the
// check's thread was joined).
unsafe impl Send for PendingKept {}

impl PendingKept {
    /// The kept check, owning the modules the check was given (`input`, the driver's parsed
    /// modules or its copy of them), the generated `sources` given with them, and the std
    /// `loads`, if they are at the heap addresses the check borrowed; otherwise they come back.
    ///
    /// # Safety
    ///
    /// `input`, `sources` and `loads` must be the very values whose slices (and `StdLoads`) the
    /// check that made this was given, alive and unchanged since: not other values that happen to
    /// be at the same addresses, which the check can't tell apart (a vector dropped and another
    /// allocated in its place). The kept check reads through borrows into them.
    pub unsafe fn adopt(
        mut self,
        input: Vec<SourceModule>,
        sources: Vec<SourceModule>,
        loads: Option<StdLoads>,
    ) -> Result<KeptCheck, Box<Refused>> {
        let same_loads = match (self.loads, &loads) {
            (None, _) => true,
            (Some(id), Some(l)) => l.id() == id,
            (Some(_), None) => false,
        };
        if place(&input) != self.input || place(&sources) != self.sources || !same_loads {
            // Boxed: `Refused` holds three vectors' worth of values (over clippy's
            // `result_large_err` limit on some targets), and refusing is the rare path.
            return Err(Box::new(Refused {
                input,
                sources,
                loads,
            }));
        }
        // Kept even when the context checked the source rewrites' copy (each rewrite copies every
        // module): a reload starts from these modules (`KeptCheck::reload_reparsed`).
        self.owned.input = Some(input);
        self.owned.sources = Some(sources);
        self.owned.loads = loads.map(Box::new);
        if let (true, Some(loads)) = (self.owned.before_passes, &self.owned.loads) {
            // SAFETY: at a stable address, and dropped after the context (`Owned::drop`) and its
            // copies, which read nothing through it once their reload is over.
            let served = Some(unsafe { &*std::ptr::from_ref(loads.as_ref()) });
            self.owned.ctx.for_reload.served = served;
        }
        Ok(KeptCheck {
            copies: Copies::default(),
            owned: self.owned,
            versions: RefCell::default(),
            gpu: Default::default(),
            checked: self.checked,
            load_said: vec![],
            library_files: vec![],
            later: RefCell::default(),
            std_files: vec![],
            c: CRead::default(),
            scans: Default::default(),
        })
    }
}

/// What [`PendingKept::adopt`] gives back when they are not what the check borrowed.
pub struct Refused {
    pub input: Vec<SourceModule>,
    pub sources: Vec<SourceModule>,
    pub loads: Option<StdLoads>,
}

/// A check kept by the dev host: the checking context of the running version, before its
/// finishing steps, with everything it borrows (module docs).
pub struct KeptCheck {
    pub(crate) copies: Copies,
    pub(crate) owned: Owned,
    /// What the last version was made from, for a save that changes literals alone.
    pub(crate) versions: RefCell<Versions>,
    /// What it asks of the kept check, found once.
    pub(crate) gpu: std::sync::OnceLock<GpuCode>,
    /// Where the rewrites' copy the context checked is, when `owned.stage` holds it.
    checked: Place,
    /// What the load of the program's files reported (warnings), before the check: the driver's to
    /// set, for a reload that reads only the edited files.
    pub load_said: velt_common::Diagnostics,
    /// Every file of std's that was read for the check, also for a round before the last, which may
    /// use modules the last one doesn't (they are in no module of the context's): the driver's to
    /// set, for a reload to tell them from the program's own.
    pub std_files: Vec<velt_common::FileId>,
    /// The std files of the modules the check called in `velt dev`'s hook library and so didn't
    /// load, as the driver's entries of what they were: the driver's to set and to read.
    pub library_files: Vec<String>,
    /// What the driver goes on loading std modules with, for a reload that is the first to need one: the
    /// driver's to set and to read.
    pub later: RefCell<Option<Box<dyn std::any::Any>>>,
    c: CRead,
    /// What the source rewrites and scans of its last reload found in each module.
    scans: std::sync::Mutex<crate::kept_scans::Scans>,
}

// SAFETY: as for `PendingKept`.
unsafe impl Send for KeptCheck {}

impl KeptCheck {
    pub(crate) fn cx(&self) -> &Ctx<'static> {
        &self.owned.ctx
    }

    /// Keeps the values the driver gave the C constants of `program`, this check's, for the
    /// programs of its reloads: no body declares one. `inputs`: the files they came from.
    pub fn keep_c(&mut self, program: &crate::hir::Program, inputs: Vec<String>) {
        self.c = CRead::of(program, inputs);
    }

    /// The files the C constants' values came from ([`Self::keep_c`]).
    pub fn c_inputs(&self) -> &[String] {
        self.c.inputs()
    }

    /// Does the context borrow the source rewrites' copy of the modules (which the kept check
    /// owns), rather than the driver's modules themselves?
    pub fn owns_rewritten_modules(&self) -> bool {
        self.owned.stage.is_some()
    }

    /// Does every module the context reads lie in a buffer this kept check owns: the modules
    /// it was given, the generated ones, the rewrites' copy it holds, or a std batch? A
    /// deterministic check of what the module docs argue (a kept check that lost an owner fails
    /// it, where reading through the dangling borrows may still seem to work).
    pub fn borrows_only_what_it_owns(&self) -> bool {
        let size = std::mem::size_of::<SourceModule>();
        let mut owned: Vec<Place> = vec![];
        owned.extend(self.owned.input.as_deref().map(place));
        owned.extend(self.owned.sources.as_deref().map(place));
        owned.extend(self.owned.stage.is_some().then_some(self.checked));
        let made = self.owned.made.iter().filter_map(|m| m.get());
        owned.extend(made.map(|m| place(std::slice::from_ref(m))));
        owned.extend(
            self.owned
                .loads
                .as_ref()
                .map_or(vec![], |l| l.module_places()),
        );
        let inside =
            |at: usize| (owned.iter()).any(|&(start, n)| at >= start && at < start + n * size);
        (self.modules().iter())
            .chain(&self.cx().modules)
            .all(|m| inside(*m as *const SourceModule as usize))
    }

    /// The program again, with the bodies of the functions named `names` checked again (as
    /// they were: the fast path's reload of an edit, before it has edits), from the context kept
    /// after the bodies' check: those bodies' first checks undone (`recheck::forget`), checked
    /// again, and the passes after the bodies' check run (`crate::reanalyze`). `Err` says why a
    /// reload would take the cold check instead. With the program: what is another in the bodies than in the kept
    /// check, if anything is, for which no first edit of theirs would be one of literals alone ([`Versions::edit`]).
    pub fn reload_unchanged(
        &self,
        names: &[String],
        opts: crate::CheckOptions,
    ) -> Result<(Box<crate::hir::Program>, Option<String>), String> {
        struct Shared<'a>(&'a Ctx<'static>, &'a Assumed);
        // SAFETY: the clone is made, used and dropped on sema's thread while this thread waits
        // for it; nothing else uses the kept context meanwhile (`&self`), so the `Rc`s it
        // shares with the clone are never touched from two threads at once.
        unsafe impl Sync for Shared<'_> {}
        impl Shared<'_> {
            // A method, so that the closure captures the wrapper, not the field.
            fn get(&self) -> (&Ctx<'static>, &Assumed) {
                (self.0, self.1)
            }
        }
        let Some(before) = self.owned.before() else {
            return Err("no context kept from before the passes".into());
        };
        let shared = Shared(before, &self.owned.assumed);
        crate::generating::on_sema_thread(|_| {
            let (kept, assumed) = shared.get();
            let mut cx: Ctx<'static> = kept.clone();
            let defs = (names.iter())
                .map(|name| find_fn(&cx, name))
                .collect::<Result<Vec<_>, String>>()?;
            crate::timings::start();
            let from = check_again(&mut cx, &defs, |_, _| Ok(()))?;
            let other = kept_literals::bodies(&cx, defs.iter().copied()).and_then(|again| {
                let (was, gpu) = (Version::default(), GpuCode::of(kept));
                Versions::edit(kept, &cx, &was, &again, &gpu).err()
            });
            reaches_more(&mut cx, &defs)?;
            finish(cx, opts, from, assumed.clone()).map(|(p, _)| (p, other))
        })
    }

    /// The parsed module `index` the check was given, if it is kept.
    pub fn parsed_module(&self, index: usize) -> Option<&SourceModule> {
        self.owned.input.as_deref()?.get(index)
    }

    /// The parsed modules the check was given, if they are kept.
    pub fn parsed_modules(&self) -> Option<&[SourceModule]> {
        self.owned.input.as_deref()
    }

    /// [`Self::reload`] of the modules the check was given, those of `replaced` with their new
    /// text parsed (`(index, module)`; a body edit leaves the rest of a module, its imports
    /// included, as it was): no module is loaded or parsed again.
    pub fn reload_reparsed(
        &self,
        replaced: Vec<(usize, velt_syntax::ast::Module)>,
        root: usize,
        edited: &[(String, String)],
        (opts, load, std_before): (crate::CheckOptions, Option<Late>, &[String]),
        literals: bool,
    ) -> Result<Reloaded, String> {
        let Some(input) = self.owned.input.as_deref() else {
            return Err("the parsed modules are not kept".into());
        };
        let mut modules = Shallow {
            modules: Vec::with_capacity(input.len()),
            fresh: vec![],
        };
        for m in input {
            // SAFETY: a bitwise copy that is never dropped (`Shallow`); `input` outlives it and
            // is not changed meanwhile.
            modules.modules.push(unsafe { std::ptr::read(m) });
        }
        for (i, ast) in replaced {
            let old = input.get(i).ok_or("no such module")?;
            let new = old.with_ast(ast);
            std::mem::forget(std::mem::replace(&mut modules.modules[i], new));
            modules.fresh.push(i);
        }
        let with = (opts, load, std_before);
        self.reload_as(&modules.modules, root, edited, with, literals)
    }

    /// The program after an edit of function bodies alone (dev-warm-front-end.md step 3 "C3"):
    /// `modules` is the edited program as the loader gives it (root module `root`), and `edited`
    /// names the functions whose bodies changed. From the context kept after the bodies' check,
    /// each one's first check is undone, it is given its body from `modules`, checked again, and
    /// the passes after the bodies' check run (`crate::reanalyze`). `Err` says why the edit needs
    /// the cold check: a module that moved, another one the source rewrites change, a function that
    /// isn't a declaration or wasn't recorded, or what `reanalyze` refuses. With the program come its
    /// diagnostics, as the cold check gives them: the warnings of the code the edit left alone
    /// (an edited body that reports anything is refused).
    pub fn reload(
        &self,
        modules: &[SourceModule],
        root: usize,
        edited: &[(String, String)],
        (opts, std_before): (crate::CheckOptions, &[String]),
    ) -> Result<(Box<crate::hir::Program>, velt_common::Diagnostics), String> {
        match self.reload_as(modules, root, edited, (opts, None, std_before), false)? {
            Reloaded::Program(p, diags) => Ok((p, diags)),
            Reloaded::Literals(..) => Err("ICE: literals not asked for".into()),
        }
    }

    /// [`Self::reload`]; with `literals`, an edit of literals alone gives what it changes of the
    /// last version's finished program instead of a program. `load`: the driver's, for a std module that
    /// the edit is the first to need. `std_before`: [`crate::Loads::std_before`].
    fn reload_as(
        &self,
        modules: &[SourceModule],
        root: usize,
        edited: &[(String, String)],
        (opts, load, std_before): (crate::CheckOptions, Option<Late>, &[String]),
        literals: bool,
    ) -> Result<Reloaded, String> {
        struct Shared<'a>(
            &'a Ctx<'static>,
            &'a [SourceModule],
            &'a Assumed,
            &'a Copies,
            &'a std::sync::Mutex<crate::kept_scans::Scans>,
            &'a std::sync::OnceLock<GpuCode>,
            Option<&'a [SourceModule]>,
            Option<Loader<'a>>,
            &'a [String],
        );
        // SAFETY: as in `reload_unchanged`; the edited modules are only read, and the copies are
        // only taken and put on sema's thread, while this thread waits for it.
        unsafe impl Sync for Shared<'_> {}
        impl<'a> Shared<'a> {
            // A method, so that the closure captures the wrapper, not its fields.
            fn get(&self) -> &Self {
                self
            }
        }
        let Some(before) = self.owned.before() else {
            return Err("no context kept from before the passes".into());
        };
        if self.owned.ends.rounds_warned {
            return Err("a warning of the whole check".into());
        }
        let kept_said = &self.owned.ends.diags;
        let shared = Shared(
            before,
            modules,
            &self.owned.assumed,
            &self.copies,
            &self.scans,
            &self.gpu,
            self.owned.input.as_deref().filter(|_| literals),
            load.zip(self.owned.loads.as_deref())
                .map(|(late, kept)| Loader { late, kept }),
            std_before,
        );
        let last = self.versions.borrow().last.clone();
        {
            let mut versions = self.versions.borrow_mut();
            versions.next = None;
            versions.next_numbers = Default::default();
        }
        let (mut out, next, why, over_all, left) = crate::generating::on_sema_thread(|_| {
            let &Shared(kept, modules, assumed, copies, scans, gpu, input, loader, std_before) =
                shared.get();
            // `VELT_SEMA_TIMINGS`: the steps and passes of the reload.
            crate::timings::start();
            // Before the clone, which borrows its modules: dropped after it.
            let probed;
            let mut cx: Ctx<'static> = crate::timings::pass("kept: copy", || copies.take(kept));
            // What the kept check itself could not load (it had no loader) it went on without.
            cx.std_missed = false;
            crate::body::lazy_std::used_before(&mut cx, std_before);
            if let Some(loader) = loader {
                // SAFETY: `cx` is dropped before this returns, but for the literals' way, which takes them out.
                unsafe { loader.give(&mut cx) };
                for path in loader.late.globals {
                    cx.demand_std(path);
                }
            }
            let (found, edited_modules) = find_edited(&cx, modules, edited)?;
            // What the source rewrites and scans find of the program: the same as the kept
            // check's, but for the edited modules' own trees, which are checked as the rewrites
            // leave them, as the kept context's were.
            // Where only texts and numbers that name nothing are others, they find the same, if it
            // has no place in an edited file, which the edit moves.
            let known = crate::timings::pass("kept: alike", || {
                let placed = &cx.for_reload.source_facts.as_ref()?.files;
                let globals = !cx.global_props.is_empty();
                let made = |&m: &usize| {
                    let (old, new) = (input?.get(m)?, modules.get(m)?);
                    if placed.contains(&old.file.0) {
                        return None;
                    }
                    Some((
                        m,
                        crate::kept_alike::rewritten(old, new, cx.modules[m], globals)?,
                    ))
                };
                // (A save of a comment moves code of a file and names no code of it.)
                let mut others = (input?.iter().zip(modules).enumerate())
                    .filter(|(m, _)| !edited_modules.contains(m));
                if !others.all(|(_, (old, new))| std::sync::Arc::ptr_eq(&old.ast, &new.ast)) {
                    return None;
                }
                let modules: Vec<_> = edited_modules.iter().map(made).collect::<Option<_>>()?;
                let facts = cx.for_reload.source_facts.clone()?;
                Some(Probed {
                    facts,
                    modules,
                    groups: None,
                })
            });
            let ask = || {
                crate::timings::pass("kept: probe", || {
                    probe(modules, root, opts, &edited_modules, scans)
                })
            };
            #[cfg(debug_assertions)]
            if let Some(known) = &known {
                let differs = match ask() {
                    Some(asked) => asked.differs(known),
                    None => Some("nothing is found".into()),
                };
                assert!(
                    differs.is_none(),
                    "ICE: the rewrites make another program of an edited value: {differs:?}"
                );
            }
            let (Some(kept_facts), Some(answer)) =
                (&cx.for_reload.source_facts, known.or_else(ask))
            else {
                return Err("the source rewrites and scans were not kept".into());
            };
            probed = answer;
            let facts = &probed.facts;
            if facts.rest != kept_facts.rest || facts.modules.len() != kept_facts.modules.len() {
                return Err("the edit changes what the source rewrites or scans find".into());
            }
            let differs = (0..facts.modules.len()).find(|i| {
                !edited_modules.contains(i) && facts.modules[*i] != kept_facts.modules[*i]
            });
            if let Some(i) = differs {
                let path = modules.get(i).map_or("", |m| m.path.as_str());
                return Err(format!("the source rewrites change `{path}`"));
            }
            for (m, new) in &probed.modules {
                let at: Vec<_> = (found.iter().filter(|d| d.1 == *m)).map(|d| d.2).collect();
                if !others_stay(&cx.modules[*m].ast, &new.ast, &at) {
                    let path = &new.path;
                    return Err(format!("the edit moves other definitions in `{path}`"));
                }
            }
            let decided = assumed.places();
            let mut defs: Vec<(DefId, Code)> = vec![];
            // Where the edited code was, and where it is.
            let (mut were, mut are) = (vec![], vec![]);
            for (def, m, at) in found {
                let new = probed.modules.iter().find(|(i, _)| *i == m);
                let code = new.and_then(|(_, new)| code_at(&new.ast, at));
                let code = code.ok_or("not found in the edited module")?;
                let old = code_at(&cx.modules[m].ast, at).ok_or("not found in its module")?;
                if !same_nested_items(old, code) {
                    return Err("the edit changes or moves a declaration in the body".into());
                }
                let at = old.span();
                let inside =
                    |p: &&velt_common::Span| p.file == at.file && at.lo <= p.lo && p.hi <= at.hi;
                if (decided.iter().filter(inside)).any(|p| !same_at(old, code, *p)) {
                    return Err("the edit changes what an earlier round decided of".into());
                }
                were.push(at);
                are.push(code.span());
                defs.push((def, code));
                // A static method is one more definition in each class that inherits it.
                let Code::Fn(old) = old else { continue };
                for copy in same_source(&cx, old) {
                    let copy = copy.ok_or("a copy of an edited method")?;
                    if copy != def {
                        defs.push((copy, code));
                    }
                }
            }
            for (m, new) in &probed.modules {
                // The module is the edited one from here on: what a body's check reads of its
                // module (the names its function literals take, `ast::Module::fn_names`) is the
                // new text's. Its other definitions keep their old declarations, which are where
                // the new ones are (`others_stay`) and only their bodies set apart from them.
                // SAFETY: the clone, and every definition it makes from this module, lives only
                // until this closure returns, and is dropped before `probed`, which is not
                // changed from here on.
                let old = cx.modules[*m];
                cx.modules[*m] = unsafe { &*(new as *const SourceModule) };
                crate::kept_imports::bind_again(&mut cx, *m, old)?;
                // Found by place in the module's text.
                cx.decorator_scopes.borrow_mut().remove(m);
            }
            // (The program's own come first, `ctx.set_closure_groups`.)
            for (had, now) in (cx.closure_groups.iter_mut()).zip(probed.groups.iter().flatten()) {
                had.arrows.clone_from(&now.arrows);
            }
            // Bodies that aren't checked again go by the answers there were.
            crate::source_answers::ask_again(&mut cx, &probed.modules)?;
            for (m, new) in &probed.modules {
                let of = |places: &[velt_common::Span]| -> Vec<_> {
                    (places.iter().copied())
                        .filter(|p| p.file == new.file)
                        .collect()
                };
                if !crate::body::arrays_written_again(&mut cx, *m, &of(&were), &of(&are)) {
                    return Err("the edit changes which array literals hold any value".into());
                }
            }
            let ids: Vec<DefId> = defs.iter().map(|d| d.0).collect();
            let again = std::time::Instant::now();
            let from = check_again(&mut cx, &ids, |cx, def| {
                match (defs.iter().find(|d| d.0 == def)).map(|d| d.1) {
                    // SAFETY: as for the module above, in both.
                    Some(Code::Fn(decl)) => cx
                        .fn_info_mut(def)
                        .set_source(Some(FnSource::Decl(unsafe { &*(decl as *const _) }))),
                    Some(Code::Init(e)) => {
                        if let DefInfo::Global(g) = &mut cx.info[def.0 as usize] {
                            g.src.init = Some(unsafe { &*(e as *const _) });
                        }
                    }
                    None => {}
                }
                Ok(())
            })?;
            crate::timings::record("kept: bodies again", again.elapsed());
            let next = kept_literals::bodies(&cx, ids.iter().copied());
            let mut why = None;
            // (Those the check of the bodies asked for. What the walk of what they reach loads comes after, and
            // no number in them is of that.)
            let loads = cx.loads_added[kept.loads_added.len()..].to_vec();
            // Did the walk reach more of std than the kept check has? It says so once.
            let mut more = None;
            if let (true, Some(last), Some(next)) = (literals, &last, &next) {
                let said = last.said.as_ref().unwrap_or(kept_said);
                if cx.diags.len() != from || kept_literals::said_in(said, &were) {
                    why = Some("something is reported of the edited code".to_string());
                } else if last.loads != loads {
                    why = Some("the edited code needs other modules of std".to_string());
                } else {
                    let edit = crate::timings::pass("kept: versions compared", || {
                        let gpu = gpu.get_or_init(|| GpuCode::of(kept));
                        Versions::edit(kept, &cx, last, next, gpu)
                    });
                    match edit {
                        Ok(edit) => {
                            let names = edit.may_name();
                            if names || cfg!(debug_assertions) {
                                let now = reaches_more(&mut cx, &ids);
                                assert!(
                                    names || now == Ok(last.more_of_std),
                                    "ICE: a value reaches something new"
                                );
                                more = Some(now?);
                            }
                            // (The finished program of the last version has the std code that one reached.)
                            if names && (last.more_of_std || more == Some(true)) {
                                why = Some("a value may name other code of std".to_string());
                            } else {
                                crate::timings::finish();
                                let reached = last.more_of_std;
                                let next = Version::of(&cx, next.clone(), (loads, reached), said);
                                cx.loads = None;
                                copies.drop_later(cx);
                                return Ok((
                                    Reloaded::Literals(Box::new(edit), said.clone()),
                                    Some(next),
                                    None,
                                    None,
                                    (None, None, None, None),
                                ));
                            }
                        }
                        Err(what) => why = Some(what),
                    }
                }
            }
            let more = match more {
                Some(more) => more,
                None => reaches_more(&mut cx, &ids)?,
            };
            if let Some(rules) = copies.answers.found() {
                cx.rules = crate::kept_rules::Asked::By(rules, ids);
            }
            let next = next.map(|bodies| Version::of(&cx, bodies, (loads, more), &[]));
            let (program, diags) = finish(cx, opts, from, assumed.clone())?;
            let next = next.map(|v| v.with_said(&diags));
            Ok((
                Reloaded::Program(program, diags),
                next,
                why,
                crate::kept_rules::left(),
                (
                    crate::kept_calls::left(),
                    crate::kept_block::left(),
                    crate::ownership::libraries_left(),
                    crate::ownership::captures_left(),
                ),
            ))
        })?;
        let mut versions = self.versions.borrow_mut();
        versions.next = next;
        (versions.more_than_literals, versions.over_all) = (why, over_all);
        (
            versions.calls_over_all,
            versions.block_over_all,
            versions.libraries_walked,
            versions.captures_over_all,
        ) = left;
        drop(versions);
        match &mut out {
            Reloaded::Program(program, _) => self.c.give(program),
            Reloaded::Literals(edit, _) => {
                let mut versions = self.versions.borrow_mut();
                edit.number(&versions.numbers.defs);
                versions.next_numbers = versions.numbers.clone();
            }
        }
        Ok(out)
    }

    /// Gives `program`, the last reload's, whose edits are in `files`, the numbers of `before`, the version it is
    /// made after (`crate::kept_numbers`), or leaves it its own, and says why. `types`: `before`'s, and after them
    /// those its lowering made.
    pub fn align(
        &self,
        (before, types): (&crate::hir::Program, &crate::hir::TyTable),
        program: &mut crate::hir::Program,
        files: &[velt_common::FileId],
    ) -> Result<crate::Aligned, String> {
        let mut versions = self.versions.borrow_mut();
        let (numbers, done) = crate::kept_numbers::align((before, types), program, files)?;
        versions.next_numbers = numbers;
        Ok(done)
    }
}

/// The passes after the bodies' check, on a context whose edited bodies were checked again;
/// any diagnostic past the first `from` refuses the reload. The program and its diagnostics.
fn finish(
    cx: Ctx<'static>,
    opts: crate::CheckOptions,
    from: usize,
    assumed: Assumed,
) -> Result<(Box<crate::hir::Program>, velt_common::Diagnostics), String> {
    let r = crate::kept_reload::reanalyze(cx, opts, from, assumed);
    crate::timings::finish();
    if let Some(why) = crate::kept_rules::mistrusted() {
        return Err(why.into());
    }
    r.map(|(program, diags)| (Box::new(program), diags))
        .map_err(|why| format!("the cold check: {why}"))
}
