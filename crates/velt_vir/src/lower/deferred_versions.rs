//! View loops versioned once the counted types are complete (`lower_program`).
//!
//! A facts-only pass leaves a function's view loops unversioned (view_unswitch.rs): versioning
//! finds no shares, and it was most of a pass's time in large programs with array views. When
//! the pass that finds no more counted types is done, its functions are the program's but for
//! those versions, so each such function is finished then from the state its `finish` kept: its
//! loops are versioned and its sections placed, exactly as that `finish` would have.
//!
//! That is the same function, because nothing a version does reaches another function:
//! - Versioning reads the counted types (complete and the same then) and the function's own
//!   blocks and locals, and adds blocks and locals of its own.
//! - What it adds to the program is the declaration of `velt_rt_array_view_cold`, and for
//!   tuple views the instance of `tupleViewsLive`: `finish` asks for them when the loops it chose
//!   will call them, so they get the ids they would have.
//! - The function's sections (epoch_sections.rs) are placed after versioning, as in `finish`;
//!   the `pin` and `unpin` functions they call were asked for there, so they have their ids.
//! - Other functions read a finished function only for its calls: the tuple-copy analysis
//!   (boxing/tuples.rs `callee_writes`) follows the call graph of the functions built so far.
//!   A version adds calls of nothing but `velt_rt_array_view_cold`, which calls nothing back,
//!   and `tupleViewsLive` (in the stand-in too), and keeps every call the loop had, so the
//!   analysis sees the same callees either way.
//!   Meanwhile the function stands in the program as just those calls (each block that ends in
//!   one, and the calls its sections will make): its state is kept once, not also as a body.
//! - Poll functions are always versioned in `finish`: their state layout (async_fn/spill) is
//!   computed from the versioned body.
//! - A shared instance (shape/) is rewritten after it is versioned, here as in a whole pass.
//!   Until then its stand-in is rewritten with the kept locals (`rewrite_stand_in`): that adds to
//!   its dictionaries the entries its calls need, in the order the body would, and makes the calls
//!   the ones the analysis can follow. Versions copy calls, so they add no entry.

use super::epoch_sections::{PIN, UNPIN};
use super::rt::Rt;
use super::view_unswitch::ViewLoops;
use super::{ice, Cx, FnLower, LkMode};
use crate::vir::{self, BasicBlock, BlockId, FuncId, LocalDecl, SrcLoc};
use velt_sema::hir::TyId;

/// A function's locals, its live blocks renumbered, and their locations.
pub(super) type Parts = (Vec<LocalDecl>, Vec<BasicBlock>, Vec<Vec<Option<SrcLoc>>>);

/// What a function's `finish` kept to version its view loops later: its state before them.
pub(super) struct Deferred {
    symbol: String,
    params: usize,
    targs: Vec<TyId>,
    mode: LkMode,
    ref_loads: bool,
    epoch_exempt: bool,
    locals: Vec<LocalDecl>,
    blocks: Vec<(Vec<vir::Stmt>, Option<vir::Terminator>)>,
    block_locs: Vec<(Vec<Option<SrcLoc>>, Option<SrcLoc>)>,
    live: Vec<bool>,
    view_loops: ViewLoops,
}

impl FnLower<'_, '_> {
    /// Keep this function's state to version its view loops once the counted types are
    /// complete (a facts-only pass), and declare what the versions will call. Returns the blocks
    /// the function stands as meanwhile (its calls), or `None` when it has no loop to version.
    pub(super) fn defer_versions(
        &mut self,
        symbol: &str,
        params: usize,
    ) -> Option<Vec<BasicBlock>> {
        let versions = self.view_loop_versions();
        if versions.is_empty() {
            return None;
        }
        // A loop versioned for a box calls `velt_rt_array_view_cold` (view_unswitch.rs
        // `version`): declared here, it has the id it would have had.
        let tuples = versions.iter().any(|v| !v.tests.tuples.is_empty());
        if tuples || versions.iter().any(|v| !v.boxes.is_empty()) {
            self.cx.rt(Rt::ArrayViewCold);
        }
        // A loop versioned for tuple views calls `tupleViewsLive` before it and after its calls
        // that may run code: asked for here, as the version would, and among the calls below.
        let live = tuples.then(|| self.tuple_views_live_fn());
        // The calls the function makes: those of its live blocks, and those its sections will
        // make (epoch_sections.rs, which asks for `unpin` and then `pin` whatever it places).
        let calls = |t: &Option<vir::Terminator>| matches!(t, Some(vir::Terminator::Call { .. }));
        let mut stands: Vec<BasicBlock> = (self.blocks.iter().zip(&self.live))
            .filter(|((_, t), &live)| live && calls(t))
            .map(|((_, t), _)| BasicBlock {
                stmts: vec![],
                term: t
                    .clone()
                    .unwrap_or_else(|| ice("a call without its terminator")),
            })
            .collect();
        if let Some(f) = live {
            stands.push(BasicBlock {
                stmts: vec![],
                term: vir::Terminator::Call {
                    callee: vir::Callee::Func(f),
                    args: vec![],
                    dest: None,
                    next: BlockId(0),
                    unwind: None,
                },
            });
        }
        if self.ref_loads && !self.epoch_exempt {
            let returns = (self.blocks.iter().zip(&self.live))
                .any(|((_, t), &live)| live && matches!(t, Some(vir::Terminator::Return(_))));
            let unpin = self.epoch_fn(UNPIN);
            let pin = self.epoch_fn(PIN);
            let call = |f| BasicBlock {
                stmts: vec![],
                term: vir::Terminator::Call {
                    callee: vir::Callee::Func(f),
                    args: vec![],
                    dest: None,
                    next: BlockId(0),
                    unwind: None,
                },
            };
            if returns {
                stands.push(call(unpin));
            }
            stands.push(call(pin));
        }
        // The state waits for the rest of the pass: keep it without the room its vectors grew.
        self.locals.shrink_to_fit();
        self.blocks.shrink_to_fit();
        self.block_locs.shrink_to_fit();
        self.live.shrink_to_fit();
        for ((stmts, _), (locs, _)) in self.blocks.iter_mut().zip(self.block_locs.iter_mut()) {
            stmts.shrink_to_fit();
            locs.shrink_to_fit();
        }
        let d = Deferred {
            symbol: symbol.to_string(),
            params,
            targs: self.targs.clone(),
            mode: self.mode,
            ref_loads: self.ref_loads,
            epoch_exempt: self.epoch_exempt,
            locals: std::mem::take(&mut self.locals),
            blocks: std::mem::take(&mut self.blocks),
            block_locs: std::mem::take(&mut self.block_locs),
            live: std::mem::take(&mut self.live),
            view_loops: std::mem::take(&mut self.view_loops),
        };
        self.cx.deferred_new.push(d);
        Some(stands)
    }
}

impl Cx<'_> {
    /// Shared instance `inst`'s stand-in `func`, whose `finish` kept the last state, rewritten:
    /// the rewrite reads the types of the calls' arguments from the kept locals. The locals it
    /// adds, for loads whose statements a stand-in does not keep, are dropped.
    pub(super) fn rewrite_stand_in(&mut self, inst: FuncId, func: &mut vir::Function) {
        let d =
            (self.deferred_new.last_mut()).unwrap_or_else(|| ice("a stand-in without its state"));
        func.locals = std::mem::take(&mut d.locals);
        let kept = func.locals.len();
        self.shape_rewrite(inst, func);
        func.locals.truncate(kept);
        let d =
            (self.deferred_new.last_mut()).unwrap_or_else(|| ice("a stand-in without its state"));
        d.locals = std::mem::take(&mut func.locals);
    }

    /// The function `fid` was built: the state its `finish` kept (since `mark`) is its own.
    pub(super) fn claim_deferred(&mut self, fid: FuncId, mark: usize) {
        let mut mine = self.deferred_new.split_off(mark);
        match mine.len() {
            // A function built again (any_iface.rs) may not defer this time.
            0 => {
                self.deferred.remove(&fid);
            }
            1 => {
                self.deferred.insert(fid, mine.remove(0));
            }
            _ => ice("one build kept the state of two functions to version"),
        }
    }

    /// Version the view loops of the functions that left them (module docs).
    pub(super) fn version_deferred(&mut self) {
        if !self.deferred_new.is_empty() {
            ice("a function kept its state to version outside a build");
        }
        let mut all: Vec<(FuncId, Deferred)> =
            std::mem::take(&mut self.deferred).into_iter().collect();
        all.sort_by_key(|(f, _)| f.0);
        for (fid, d) in all {
            let mut lw = FnLower::bare(self, d.targs);
            lw.mode = d.mode;
            lw.ref_loads = d.ref_loads;
            lw.epoch_exempt = d.epoch_exempt;
            lw.locals = d.locals;
            lw.blocks = d.blocks;
            lw.block_locs = d.block_locs;
            lw.live = d.live;
            lw.view_loops = d.view_loops;
            lw.cur = BlockId(0);
            lw.loc = None;
            lw.cx.versioned += 1;
            lw.version_view_loops(d.params);
            lw.place_sections();
            let (locals, blocks, locs) = lw.into_parts(&d.symbol);
            let f = self.funcs[fid.0 as usize]
                .as_mut()
                .unwrap_or_else(|| ice("a deferred function was not built"));
            if !f.symbol.starts_with(&d.symbol) {
                ice(format_args!(
                    "deferred `{}` stands for `{}`",
                    d.symbol, f.symbol
                ));
            }
            f.locals = locals;
            f.blocks = blocks;
            f.locs = locs;
            if self.is_shared_inst(fid) {
                let slot = &mut self.funcs[fid.0 as usize];
                let mut func = slot.take().unwrap_or_else(|| ice("a shared body taken"));
                self.shape_rewrite(fid, &mut func);
                self.funcs[fid.0 as usize] = Some(func);
            }
        }
    }
}
