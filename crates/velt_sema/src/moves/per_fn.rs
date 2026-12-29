//! One function's move check ([`check_fn`]), apart from the `Ctx`: `check_all` gathers what it
//! reads on the checking thread and runs it for every function on several (`crate::par`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use super::going;
use super::state::State;
use super::{creates_escaping, Moves, Writers, Writes};
use crate::hir::{Capture, DefId, LocalId, TyId};

/// What [`check_fn`] reads of one function, gathered from the `Ctx` on the checking thread.
pub(super) struct FnInput<'a> {
    pub(super) def: DefId,
    pub(super) f: &'a crate::hir::FnDef,
    pub(super) soft: FxHashSet<Span>,
    pub(super) using: Vec<bool>,
    pub(super) held: FxHashMap<LocalId, DefId>,
    pub(super) late: Vec<bool>,
    pub(super) written: Writes,
}

/// Per function (its definition's index), something of each of its locals.
pub(super) type PerLocal = FxHashMap<usize, Vec<bool>>;

/// The tables of the whole program every function's check reads.
pub(super) struct Tables<'a> {
    pub(super) captures: &'a FxHashMap<DefId, Vec<Capture>>,
    pub(super) escaping: &'a FxHashSet<DefId>,
    pub(super) writers: &'a Writers,
    pub(super) kept: &'a FxHashMap<DefId, FxHashSet<LocalId>>,
    /// The variables that are cells anyway (`rerun_cells`).
    pub(super) cells: &'a FxHashMap<DefId, FxHashSet<LocalId>>,
    pub(super) generators: &'a FxHashMap<DefId, bool>,
    pub(super) async_captured: &'a FxHashSet<(DefId, LocalId)>,
    pub(super) shared: &'a PerLocal,
    pub(super) copy: &'a PerLocal,
    pub(super) promise: &'a PerLocal,
    pub(super) never: TyId,
    pub(super) plain: [TyId; 7],
}

/// What one function's check found.
pub(super) struct FnChecked {
    pub(super) errors: Vec<Diagnostic>,
    pub(super) nested: Vec<(String, Span)>,
    pub(super) reused: FxHashSet<(Span, LocalId)>,
    pub(super) boxed: FxHashSet<LocalId>,
    /// A closure it makes that has no entry in [`Tables::captures`].
    pub(super) unlisted: Option<DefId>,
    pub(super) going: going::Going,
}

/// The move check of one function: no `Ctx`, so it may run on any thread (`crate::par`).
pub(super) fn check_fn(t: &Tables, input: &FnInput) -> FnChecked {
    let (def, f) = (input.def, input.f);
    let i = def.0 as usize;
    let mut m = Moves {
        locals: &f.body.locals,
        using: input.using.clone(),
        captures: t.captures,
        escaping: t.escaping,
        held: input.held.clone(),
        heads: vec![],
        holder: None,
        open: vec![],
        ahead: FxHashSet::default(),
        never: t.never,
        boxable: t.shared[&i]
            .iter()
            .zip(&t.copy[&i])
            .enumerate()
            .map(|(l, (s, c))| (*s || *c) && !t.async_captured.contains(&(def, LocalId(l as u32))))
            .collect(),
        threaded: (0..f.body.locals.len())
            .map(|l| t.async_captured.contains(&(def, LocalId(l as u32))))
            .collect(),
        nested: vec![],
        shared: t.shared[&i].clone(),
        copy: t.copy[&i].clone(),
        promise: t.promise[&i].clone(),
        writers: t.writers,
        kept: t.kept,
        generators: t.generators,
        boxed: t.cells.get(&def).cloned().unwrap_or_default(),
        own_captures: match f.is_async && !f.is_generator && !f.shares_captures {
            true => FxHashSet::default(),
            false => f.captures.iter().map(|c| c.inner).collect(),
        },
        tries: vec![],
        walked: FxHashMap::default(),
        taken: vec![],
        late: input.late.clone(),
        written: input.written.clone(),
        capturing: false,
        late_reported: FxHashSet::default(),
        body: &f.body.block,
        pinned: None,
        params: f.params.len(),
        let_go: vec![],
        spawned: FxHashSet::default(),
        names: vec![],
        known_cells: FxHashSet::default(),
        plain: t.plain,
        report: false,
        errors: vec![],
        loops: vec![],
        soft: input.soft.clone(),
        reused: FxHashSet::default(),
        unlisted: None,
    };
    // A silent pass first (only bodies creating an escaping closure can need a cell): a
    // variable found to need a shared cell late in the body is no move error earlier either.
    if creates_escaping(&f.body.block, t.escaping) {
        m.report = false;
        m.block(&f.body.block, &mut Some(State::new(f.body.locals.len())));
    }
    m.report = true;
    m.known_cells.clone_from(&m.boxed);
    // What a statement does to those, the walk before didn't know.
    m.walked.clear();
    m.block(&f.body.block, &mut Some(State::new(f.body.locals.len())));
    m.let_go.retain(|x| !m.reused.contains(x));
    FnChecked {
        going: going::Going {
            list: m.let_go,
            names: m.names,
            known_cells: m.known_cells,
        },
        errors: m.errors,
        nested: m.nested,
        reused: m.reused,
        boxed: m.boxed,
        unlisted: m.unlisted,
    }
}
