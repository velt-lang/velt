//! CFG construction primitives. Emission into an unreachable position is silently skipped, so
//! code after `return`/`break`/noreturn calls never materializes; unreachable blocks are pruned
//! and the rest renumbered when the function is finished.

use super::job::Job;
use super::rt::Rt;
use super::{ice, FnLower};
use crate::vir::{
    self, BasicBlock, BlockId, Const, Function, Linkage, Local, LocalDecl, Operand, Place, Rvalue,
};
use crate::vir::{Terminator, Ty};

/// Successor blocks of a terminator.
pub(crate) fn successors(t: &Terminator) -> Successors {
    use smallvec::smallvec;
    match t {
        Terminator::Goto(b) => smallvec![*b],
        Terminator::Branch { then, els, .. } => smallvec![*then, *els],
        Terminator::Switch { cases, default, .. } => cases
            .iter()
            .map(|c| c.1)
            .chain(std::iter::once(*default))
            .collect(),
        Terminator::Call { next, unwind, .. } => match unwind {
            Some(pad) => smallvec![*next, *pad],
            None => smallvec![*next],
        },
        Terminator::Return(_) | Terminator::Unreachable => Successors::new(),
    }
}

/// A terminator's successors ([`successors`]): two kept inline, so asking a block's (lowering
/// does it in every pass over a function's blocks) allocates only for a switch's.
pub(crate) type Successors = smallvec::SmallVec<[BlockId; 2]>;

pub(super) fn remap_term(t: Terminator, map: impl Fn(BlockId) -> BlockId) -> Terminator {
    match t {
        Terminator::Goto(b) => Terminator::Goto(map(b)),
        Terminator::Branch { cond, then, els } => Terminator::Branch {
            cond,
            then: map(then),
            els: map(els),
        },
        Terminator::Switch {
            value,
            cases,
            default,
        } => Terminator::Switch {
            value,
            cases: cases.into_iter().map(|(v, b)| (v, map(b))).collect(),
            default: map(default),
        },
        Terminator::Call {
            callee,
            args,
            dest,
            next,
            unwind,
        } => Terminator::Call {
            callee,
            args,
            dest,
            next: map(next),
            unwind: unwind.map(&map),
        },
        t @ (Terminator::Return(_) | Terminator::Unreachable) => t,
    }
}

impl FnLower<'_, '_> {
    pub(super) fn new_local(&mut self, ty: Ty, name: Option<String>) -> Local {
        if ty == Ty::Unit {
            ice("attempted to create a Unit local");
        }
        self.locals.push(LocalDecl::new(ty, name));
        Local(self.locals.len() as u32 - 1)
    }

    pub(super) fn temp(&mut self, ty: Ty) -> Local {
        self.new_local(ty, None)
    }

    pub(super) fn new_block(&mut self) -> BlockId {
        self.blocks.push((vec![], None));
        self.block_locs.push((vec![], None));
        self.live.push(false);
        BlockId(self.blocks.len() as u32 - 1)
    }

    /// The current position is unreachable (no live predecessor, or already terminated).
    pub(super) fn dead(&self) -> bool {
        let c = self.cur.0 as usize;
        !self.live[c] || self.blocks[c].1.is_some()
    }

    pub(super) fn switch_to(&mut self, b: BlockId) {
        self.cur = b;
    }

    pub(super) fn assign(&mut self, p: Place, rv: Rvalue) {
        self.push_stmt(vir::Stmt::Assign(p, rv));
    }

    /// Append a statement (with the current source location) unless the position is dead.
    pub(super) fn push_stmt(&mut self, s: vir::Stmt) {
        if !self.dead() {
            let b = self.cur.0 as usize;
            self.blocks[b].0.push(s);
            self.block_locs[b].0.push(self.loc);
        }
    }

    pub(super) fn terminate(&mut self, t: Terminator) {
        if self.dead() {
            return;
        }
        for s in successors(&t) {
            self.live[s.0 as usize] = true;
        }
        self.blocks[self.cur.0 as usize].1 = Some(t);
        self.block_locs[self.cur.0 as usize].1 = self.loc;
    }

    pub(super) fn goto(&mut self, b: BlockId) {
        self.terminate(Terminator::Goto(b));
    }

    /// Conditional jump; constant conditions become a plain `goto`.
    pub(super) fn branch(&mut self, cond: Operand, then: BlockId, els: BlockId) {
        match cond {
            Operand::Const(Const::Bool(b), _) => self.goto(if b { then } else { els }),
            cond => self.terminate(Terminator::Branch { cond, then, els }),
        }
    }

    /// Emit a call terminator and continue in a fresh block (`Unreachable` for noreturn callees).
    /// A call of a math operation's runtime function is the operation as a statement instead
    /// (`Rvalue::Intrinsic`, vir.rs invariant 12; the extern stays declared).
    pub(super) fn call(
        &mut self,
        callee: vir::Callee,
        args: Vec<Operand>,
        dest: Option<Place>,
        noreturn: bool,
    ) {
        // A function value called in read mode may write what sema cannot see (boxing/locks.rs),
        // and build what its own code does (boxing/reads_built.rs).
        if !self.dead() && matches!(callee, vir::Callee::Ptr(_)) {
            if self.mode == super::LkMode::Read {
                self.cx.facts.read_indirect.set();
            }
            if matches!(self.mode, super::LkMode::Read | super::LkMode::Deferred) {
                self.cx.facts.read_asks.set();
            }
        }
        self.call_known(callee, args, dest, noreturn);
    }

    /// [`Self::call`] of a function known not to write what sema cannot see.
    pub(super) fn call_known(
        &mut self,
        callee: vir::Callee,
        args: Vec<Operand>,
        dest: Option<Place>,
        noreturn: bool,
    ) {
        if self.dead() {
            return;
        }
        self.note_read_asks(&callee);
        // A call that may hand a callee a counted object makes this body's code depend on the
        // read mode (`lk_needed`, leave_levels.rs `by_mode_done`): the callee may count or drop it
        // by the mode's rules. Not the runtime's functions, a call that never returns (a panic;
        // its cleanup's drops are calls of their own), or one given only scalars and constants:
        // the callee asks the mode itself when it needs it. So does a call through a function
        // value given only scalars besides its env (`() => take()`): a function value's code is
        // always code that asks (work.rs `Work::Checked`, `Work::ByMode`).
        if !noreturn && !matches!(callee, vir::Callee::Extern(_)) {
            let scalar = |o: &Operand| match o {
                Operand::Const(..) => true,
                Operand::Copy(p) => {
                    p.proj.is_empty()
                        && !matches!(self.locals[p.local.0 as usize].ty, Ty::Ptr | Ty::Agg(_))
                }
            };
            let skip = usize::from(matches!(callee, vir::Callee::Ptr(_)));
            if !args.iter().skip(skip).all(scalar) {
                self.lk_needed = true;
            }
        }
        if let (vir::Callee::Extern(id), Some(d)) = (&callee, &dest) {
            let ext = &self.cx.externs[id.0 as usize];
            if let Some(op) = crate::math::MathOp::of_extern(ext) {
                let op = vir::Intrinsic::Math(op);
                return self.assign(d.clone(), Rvalue::Intrinsic(op, args));
            }
        }
        let unwind = self.cleanup_pad(&callee);
        let next = self.new_block();
        self.terminate(Terminator::Call {
            callee,
            args,
            dest,
            next,
            unwind,
        });
        self.switch_to(next);
        if noreturn {
            self.terminate(Terminator::Unreachable);
        }
    }

    /// Calls the allocator or math extern `r` (the executor's jobs are sched.rs `sched_job`).
    pub(super) fn call_rt(&mut self, r: Rt, args: Vec<Operand>, dest: Option<Place>) {
        let id = self.cx.rt(r);
        self.call(vir::Callee::Extern(id), args, dest, r.sig().3);
    }

    /// A panic with message `msg` (a string's address), which never returns: std's `panicRaise`
    /// in a program that calls `catchUnwind` (sema demanded the hook; a catch running may take
    /// it), else `panicExit` (std/lang/hooks/panic.velt), which flushes stdout (except in the
    /// writer's own code, whose panic would flush again), writes `panic: <msg>` and ends the
    /// process with code 101. Nothing where the code is unreachable.
    pub(super) fn panic_call(&mut self, msg: Operand) {
        use super::hook_calls::{self as hooks, ty, Construct, HookTy};
        if self.dead() {
            return;
        }
        let index = velt_common::std_hooks::hook_index::panic_raise;
        if self.cx.demands(index) {
            hooks::panic_raise(self, Construct::CatchUnwind, ty::Str::arg(msg)).emit(self);
        } else {
            let flush = Operand::Const(Const::Bool(!self.in_writer()), Ty::Bool);
            hooks::panic_exit(self, ty::Str::arg(msg), ty::Bool::arg(flush)).emit(self);
        }
        self.terminate(Terminator::Unreachable);
    }

    /// Ends the process with `code` (an `i32`): what stdout holds goes out first (stdout.rs),
    /// then std's `endProcess` (std/lang/hooks/exit.velt). Nothing where the code is unreachable.
    pub(super) fn exit_process(&mut self, code: Operand) {
        use super::hook_calls::{self as hooks, ty, HookTy};
        self.flush_for_exit();
        if self.dead() {
            return;
        }
        hooks::process_exit(self, ty::I32::arg(code)).emit(self);
        self.terminate(Terminator::Unreachable);
    }

    /// The executor's job `r`, whose `u8` result is a flag: whether it is not 0.
    pub(in crate::lower) fn job_u8(&mut self, r: Job, args: Vec<Operand>) -> Operand {
        let d = self.temp(Ty::U8);
        self.sched_job(r, args, Some(Place::local(d)));
        let zero = super::cint(0, Ty::U8);
        self.rvalue_temp(
            Ty::Bool,
            vir::Rvalue::Binary(vir::BinOp::Ne, Operand::Copy(Place::local(d)), zero),
        )
    }

    /// Materialize deferred blocks, prune unreachable ones and build the VIR function.
    pub(super) fn finish(mut self, symbol: String, params: Vec<Ty>, ret: Ty) -> Function {
        if cfg!(debug_assertions) {
            self.check_half_bits(&symbol);
        }
        self.write_key_chains();
        self.build_div_zero_blocks();
        if self.cx.sketches() {
            self.cx.sketched += 1;
            return Function {
                blocks: self.calls_alone(),
                locals: self.locals,
                ..Function::new(symbol, params, ret, Linkage::Internal)
            };
        }
        if !self.cx.facts_only || self.asyncx.is_some() {
            // A poll function's body is analysed for its state (async_fn/spill), which the
            // calls creating it build: it is always whole.
            self.cx.versioned += usize::from(self.has_view_loops());
            self.version_view_loops(params.len());
        } else if self.has_view_loops() {
            if let Some(blocks) = self.defer_versions(&symbol, params.len()) {
                return Function {
                    blocks,
                    inline_calls: self.inline_calls,
                    ..Function::new(symbol, params, ret, Linkage::Internal)
                };
            }
        }
        self.place_sections();
        let inline_calls = std::mem::take(&mut self.inline_calls);
        let (locals, blocks, locs) = self.into_parts(&symbol);
        Function {
            locals,
            blocks,
            locs,
            inline_calls,
            ..Function::new(symbol, params, ret, Linkage::Internal)
        }
    }

    /// The live blocks, renumbered densely, with their locations, and the locals.
    pub(super) fn into_parts(self, symbol: &str) -> super::deferred_versions::Parts {
        let mut remap = vec![None; self.blocks.len()];
        for (n, (i, _)) in self
            .live
            .iter()
            .enumerate()
            .filter(|(_, l)| **l)
            .enumerate()
        {
            remap[i] = Some(BlockId(n as u32));
        }
        let map = |b: BlockId| remap[b.0 as usize].unwrap_or_else(|| ice("jump to a dead block"));
        let with_locs = self.cx.locs.is_some();
        let live = self.live.iter().filter(|l| **l).count();
        // The size growing one by one ends at, without the steps: inlining appends a callee's
        // blocks to these, so a list without room is copied there.
        let room = live.next_power_of_two().max(4);
        let mut blocks = Vec::with_capacity(room);
        let mut locs = Vec::with_capacity(if with_locs { room } else { 0 });
        let pending = self.blocks.into_iter().zip(self.block_locs);
        for (i, ((stmts, term), (mut stmt_locs, term_loc))) in pending.enumerate() {
            if self.live[i] {
                let term = term.unwrap_or_else(|| {
                    ice(format_args!("block bb{i} of {symbol} has no terminator"))
                });
                blocks.push(BasicBlock {
                    stmts,
                    term: remap_term(term, map),
                });
                if with_locs {
                    stmt_locs.push(term_loc);
                    locs.push(stmt_locs);
                }
            }
        }
        (self.locals, blocks, locs)
    }

    /// The live `panic("division by zero at …")` blocks, one per panic location.
    fn build_div_zero_blocks(&mut self) {
        for (at, bb) in std::mem::take(&mut self.div_zero_bbs) {
            if !self.live[bb.0 as usize] {
                continue;
            }
            self.switch_to(bb);
            // A caller-tracking instance called from glue has no caller location to point at,
            // and one that takes its caller's location has it only at run time.
            // (`STD_LOC` is a place to tell, but none of a statement.)
            use super::srcloc::{ARG_LOC, STD_LOC, UNKNOWN_LOC};
            self.loc = at.filter(|l| ![UNKNOWN_LOC, ARG_LOC, STD_LOC].contains(l));
            let caller = self.caller_loc;
            self.caller_loc = at.filter(|l| *l == STD_LOC).or(caller);
            let a = self.panic_text("division by zero");
            self.panic_call(a);
            self.caller_loc = caller;
        }
    }
}
