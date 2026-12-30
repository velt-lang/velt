//! Trace glue through function values (docs/internals/design/cycles.md "Compilation"): a
//! closure's heap environment is a counted object that owns its captures, so a weak map value
//! holding a handler closure that captures the key is an ephemeron cycle like any other (#989).
//!
//! A function value's static type does not say which closure's environment it holds, and the
//! environment's header has no room for a trace entry (environments the runtime makes have the
//! same three words: std/lang/hooks/fn_props_env.velt). So the trace glue of a function value of type `F`
//! compares the environment's drop entry, which is per closure instance (`Work::EnvDrop`), with
//! those of the closures made at `F`'s key (`Boxing::env_traced`, cycles_keys.rs), and visits
//! the environment with the matching closure's trace glue (`Work::EnvTrace`). An environment
//! that matches none (one the runtime made, or one whose drop entry a function property
//! replaced) is left out: a leak at worst, never a free of something live, as the weak core
//! requires of every trace glue (rt_abi.md "Weak references").
//!
//! A program that collects cycles looks the drop entry up in the collector's table instead
//! (`Cx::table_envs`, std's `cycleEnvTrace`), a call where the glue comes to a function value:
//! comparisons would be most of the time a collection of a page's handlers takes, and most of
//! this glue's code.
//!
//! Two closures' drop entries can share an address when the linker folds identical functions
//! (`/OPT:ICF` in Windows release links, velt_link). The dispatch stays sound: identical drop
//! code releases the same fields with the same glue, so the environments have the same owned
//! captures at the same offsets, and either closure's trace glue visits exactly what the
//! environment owns.
//!
//! An environment's trace visits what its value captures own and the cells of its captured
//! variables, each a counted `[count][value]` block traced like a weak map box. Borrowed
//! captures belong to the frame that made the closure and are not visited.

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use crate::lower::boxing::{Boxing, CycleKey};
use crate::lower::closure::closure_name;
use crate::lower::hook_calls::{self as hooks, ty, Construct, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, unit, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

use super::Glue;

impl Cx<'_> {
    /// The closures the collector's table has: each with its drop entry and its trace glue, where the
    /// program has them.
    pub(super) fn table_envs(&mut self) -> Vec<(vir::FuncId, vir::FuncId)> {
        let mut all: Vec<(DefId, Vec<TyId>)> = vec![];
        for (_, closures) in self.closures_by_key() {
            all.extend(closures);
        }
        // By name, as the rest of the table: not by the compiler's numbering.
        all.sort_by_cached_key(|(d, targs)| {
            let name = self.instance_symbol(&closure_name(self.hir, *d), targs);
            (name, d.0)
        });
        all.dedup();
        (all.into_iter())
            .filter_map(|(d, targs)| {
                let drop = self.func_made(Work::EnvDrop(d, targs.clone()))?;
                Some((drop, self.func_made(Work::EnvTrace(d, targs))?))
            })
            .collect()
    }

    /// The closures whose environments a function value of type `t` may hold and the trace
    /// glue looks into (`b`: the counted types; `None`: this pass's).
    pub(in crate::lower) fn traced_closures(
        &mut self,
        b: Option<&Boxing>,
        t: TyId,
    ) -> Vec<(DefId, Vec<TyId>)> {
        if !matches!(self.kind(t), TyKind::FnPtr { .. }) {
            return vec![];
        }
        let Some(key) = self.cycle_key(t) else {
            return vec![];
        };
        let bx = b.unwrap_or(&self.boxing);
        let mut closures = bx.env_traced.of(&key).cloned().unwrap_or_default();
        // While a reload lowers its functions, these are still those of the version before (kept.rs
        // `trace_again` takes the new ones): the edit may have taken one out.
        closures.retain(|(d, _)| !matches!(self.hir.def(*d), velt_sema::hir::Def::Absent));
        closures
    }

    /// What the environment of closure `def` at `targs` owns: each capture that is copied or
    /// moved in, as its type and whether it is a captured variable's cell. These are the
    /// captures the environment's drop releases and its trace glue visits (`value_captures`
    /// and `cell_captures` with the same modes); a borrowed capture, cell or not, belongs to
    /// the frame that made the closure. A `weak` variable's capture holds a slot, no edge.
    pub(in crate::lower) fn env_owned(&mut self, def: DefId, targs: &[TyId]) -> Vec<(TyId, bool)> {
        let f = self.fn_def(def);
        self.owned_by(f, targs)
    }

    /// [`Self::env_owned`] of the closure `f`.
    pub(in crate::lower) fn owned_by(
        &mut self,
        f: &hir::FnDef,
        targs: &[TyId],
    ) -> Vec<(TyId, bool)> {
        let caps: Vec<(TyId, bool)> = (f.captures.iter())
            .filter(|c| matches!(c.mode, PassMode::Copy | PassMode::Owned))
            .filter(|c| !f.body.locals[c.inner.0 as usize].weak)
            .map(|c| {
                let l = &f.body.locals[c.inner.0 as usize];
                (l.ty, l.boxed)
            })
            .collect();
        (caps.into_iter())
            .map(|(t, cell)| (self.subst(t, targs), cell))
            .collect()
    }

    /// The closures of the program by the key of the function type they were made at, from
    /// this pass's facts (sorted, so the fixed point compares equal across passes).
    pub(in crate::lower) fn closures_by_key(
        &self,
    ) -> rustc_hash::FxHashMap<CycleKey, Vec<(DefId, Vec<TyId>)>> {
        let mut out: rustc_hash::FxHashMap<CycleKey, Vec<(DefId, Vec<TyId>)>> = Default::default();
        for (key, def, targs) in self.facts.closure_envs.iter() {
            if let Some(k) = key {
                out.entry(k.clone())
                    .or_default()
                    .push((*def, targs.clone()));
            }
        }
        for v in out.values_mut() {
            v.sort_by_key(|(d, targs)| (d.0, targs.iter().map(|t| t.0).collect::<Vec<_>>()));
            v.dedup();
        }
        out
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// [`Work::EnvTrace`] (module docs).
    pub(in crate::lower) fn build_env_trace(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let env = lw.new_local(Ty::Ptr, Some("env".into()));
        let visit = lw.new_local(Ty::Ptr, Some("visit".into()));
        let ctx = lw.new_local(Ty::Ptr, Some("ctx".into()));
        let ea = lw.cx.env_agg(def, targs);
        let base = proj(&Place::local(env), Proj::Deref(Ty::Agg(ea)));
        let tv = (visit, ctx);
        for (field, mode, ty) in lw.value_captures(def) {
            if matches!(mode, PassMode::Copy | PassMode::Owned) {
                lw.trace_part(proj(&base, Proj::Field(field)), ty, tv);
            }
        }
        // The variables of a closure that changes one are asked about when it reaches another
        // task (glue/closure_left.rs), so what holds them is visited whatever they hold.
        let watched = lw.cx.hir.closure_changes().get(&def).is_some();
        for (field, ty) in lw.cell_captures(def) {
            let cell = Operand::Copy(proj(&base, Proj::Field(field)));
            if lw.cx.refers(ty) {
                let glue = cfunc(lw.cx.func(Work::Glue(Glue::WeakBoxTrace, ty)));
                lw.visit_child(cell, glue, tv);
            } else if watched {
                lw.visit_child(cell, cint(0, Ty::Ptr), tv);
            }
        }
        lw.terminate(Terminator::Return(unit()));
        let sym = format!(
            "_Genv_trace_{}",
            lw.cx.instance_symbol(&closure_name(lw.cx.hir, def), targs)
        );
        lw.finish(sym, vec![Ty::Ptr; 3], Ty::Unit)
    }

    /// The function value of type `t` at `place`: visit its environment with the trace glue of
    /// the closure whose drop entry it has (module docs).
    pub(in crate::lower) fn trace_fn_value(
        &mut self,
        place: &Place,
        t: TyId,
        tv: (vir::Local, vir::Local),
    ) {
        let closures = self.cx.referring_closures(t);
        if closures.is_empty() {
            return;
        }
        let (env, _) = self.closure_env(place);
        if self.cx.collects_cycles() && self.has_cycle_roots() {
            // The table names them: each is made here, as the comparisons would.
            for (def, targs) in closures.iter().cloned() {
                self.cx.func(Work::EnvDrop(def, targs.clone()));
                self.cx.func(Work::EnvTrace(def, targs));
            }
            let word = ty::USize::arg(self.as_usize(env.clone()));
            let glue = (hooks::cycle_env_trace(self, Construct::Cycles, word).emit(self)).op();
            let glue = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(glue, Ty::Ptr));
            let done = self.new_block();
            let known = self.non_null(glue.clone());
            self.when(known, done);
            // Not by std: a call by an address there passes pointers, and `visit` takes 64-bit words,
            // which WebAssembly tells apart.
            self.visit_child(env, glue, tv);
            self.goto(done);
            self.switch_to(done);
            return;
        }
        let done = self.new_block();
        let nn = self.non_null(env.clone());
        self.when(nn, done);
        let hdr = self.cx.closure_agg();
        let ep = self.operand_place(env.clone(), Ty::Ptr);
        let drop = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(
                &proj(&ep, Proj::Deref(Ty::Agg(hdr))),
                Proj::Field(0),
            ))),
        );
        for (def, targs) in closures.iter().cloned() {
            let want = cfunc(self.cx.func(Work::EnvDrop(def, targs.clone())));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, drop.clone(), want));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let glue = cfunc(self.cx.func(Work::EnvTrace(def, targs)));
            self.visit_child(env.clone(), glue, tv);
            self.goto(done);
            self.switch_to(no);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// `visit(ctx, child, glue)` (glue/trace.rs `call_visit`).
    fn visit_child(&mut self, child: Operand, glue: Operand, tv: (vir::Local, vir::Local)) {
        self.call_visit(tv, child, glue);
    }
}

impl Cx<'_> {
    /// Does the environment of closure `def` at `targs` own a counted object the trace glue
    /// visits? One that owns none can't be on a path back to a key, so it isn't visited, but for
    /// one that changes what it captured (glue/closure_left.rs).
    pub(in crate::lower) fn env_refers(&mut self, def: DefId, targs: &[TyId]) -> bool {
        let owned = self.env_owned(def, targs);
        self.hir.closure_changes().get(&def).is_some()
            || owned.into_iter().any(|(t, _)| self.refers(t))
    }

    /// The closures a function value of type `t` may hold whose environment the trace glue
    /// visits (`env_refers`), found once per pass.
    pub(in crate::lower) fn referring_closures(
        &mut self,
        t: TyId,
    ) -> std::rc::Rc<[(DefId, Vec<TyId>)]> {
        self.note_reader(crate::lower::kept::About::Traced(t));
        crate::lower::record::answer("referring_closures", t, |_| self.find_referring_closures(t))
    }

    fn find_referring_closures(&mut self, t: TyId) -> std::rc::Rc<[(DefId, Vec<TyId>)]> {
        if let Some(c) = self.refs.closures.get(&t) {
            return c.clone();
        }
        let mut closures = self.traced_closures(None, t);
        closures.retain(|(d, targs)| self.env_refers(*d, targs));
        if self.jit {
            // By name, as in `table_envs`: a save checked from the one before numbers an edited closure
            // otherwise than a build from the start does, and both are to give the same code.
            closures.sort_by_cached_key(|(d, targs)| {
                (
                    self.instance_symbol(&closure_name(self.hir, *d), targs),
                    d.0,
                )
            });
        }
        let closures: std::rc::Rc<[(DefId, Vec<TyId>)]> = closures.into();
        self.refs.closures.insert(t, closures.clone());
        closures
    }
}
