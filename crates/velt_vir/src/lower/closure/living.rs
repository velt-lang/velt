//! How many values of each closure live, which only `velt dev` counts: a swap leaves those whose
//! function captures something else now with their old code (velt_sema `ClosureNames::left`), and
//! the program restarts when they stay (veltc `dev/swap/stale.rs`). Each closure of the program has
//! a word, by its name in the source, which one session's versions share as they do a static atomic's.
//!
//! The body of an async or generator closure goes on when the value it was called by is gone: each of its states
//! counts too, from where it is made until it is finished.
//!
//! An environment counts from where it is made, or copied, until its memory is given back; one in a
//! frame until the scope it is made in ends. A value without an environment is copied without a word
//! of it, so that one was made is all there is to say ([`LIVING_UNCOUNTED`]). What isn't given back in the way of
//! all others counts for too long, never for too short: that is a restart too much.

use std::rc::Rc;

use velt_sema::hir::DefId;

use super::closure_name;
use super::fn_wrappers::Wrapper;
use crate::atomic::{AtomicCall, Order, Rmw};
use crate::lower::{cint, Cx, FnLower};
use crate::tls::{living_word, LIVING_UNCOUNTED};
use crate::vir::{Const, Operand, StaticData, StaticId, Ty};

impl Cx<'_> {
    /// The word of closure `def`, if this program counts it. Memoized under a key no content has
    /// (alignment 0).
    fn living_word(&mut self, def: DefId) -> Option<StaticId> {
        if !self.jit {
            return None;
        }
        let name = closure_name(self.hir, def);
        if name.starts_with("std/") {
            return None;
        }
        let key = (format!("living {name}").into_bytes(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return Some(id);
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            relocs: vec![],
            mutable: Some(living_word(&name)),
            ..Default::default()
        });
        self.static_map.insert(key, id);
        Some(id)
    }
}

impl Cx<'_> {
    /// [`Self::living_word`] of `def` for its states, if it is a closure whose calls make some.
    pub(in crate::lower) fn living_state(&mut self, def: DefId) -> Option<StaticId> {
        let f = self.fn_def(def);
        let has = (f.is_async || f.is_generator) && self.is_closure_literal(def);
        has.then(|| self.living_word(def)).flatten()
    }

    /// What the symbol of the function that gives back the environments of closure `def` starts with: for `velt
    /// dev` that of a wrapper says where it holds the function it wraps, so that what is asked of the one can be
    /// asked of the other (velt_codegen_cl `dev/outdated.rs`).
    pub(in crate::lower) fn env_drop_prefix(&mut self, def: DefId) -> String {
        let wraps = self.jit
            && matches!(
                self.fn_wrapper(def),
                Some(Wrapper::Captured | Wrapper::Rest)
            );
        match wraps {
            true => {
                let ea = self.env_agg(def, &[]);
                let at = self.aggs[ea.0 as usize].fields[self.env_header(def) as usize].1;
                format!("{}{at}_", crate::ENV_DROP_WRAPPER)
            }
            false => "_Genv_drop".into(),
        }
    }
}

impl FnLower<'_, '_> {
    fn count_living(&mut self, word: StaticId, op: Rmw) {
        let word = Operand::Const(Const::Static(word), Ty::Ptr);
        let call = AtomicCall::Rmw {
            op,
            bits: 64,
            order: Order::Relaxed,
        };
        self.atomic_call(call, vec![word, cint(1, Ty::U64)]);
    }

    /// An environment of closure `def` that its drop function gives back is made here.
    pub(in crate::lower) fn note_env_made(&mut self, def: DefId) {
        if let Some(word) = self.cx.living_word(def) {
            self.count_living(word, Rmw::Add);
        }
    }

    /// The memory of an environment of closure `def` is given back here.
    pub(in crate::lower) fn note_env_ended(&mut self, def: DefId) {
        if let Some(word) = self.cx.living_word(def) {
            self.count_living(word, Rmw::Sub);
        }
    }

    /// A state of the async or generator closure `def` is made: its body runs, or can, also after the value it was
    /// called by is gone.
    pub(in crate::lower) fn note_state_made(&mut self, def: DefId) {
        if let Some(word) = self.cx.living_state(def) {
            self.count_living(word, Rmw::Add);
        }
    }

    /// The state this poll function runs is finished: it returned, threw, was cancelled or closed.
    pub(in crate::lower) fn note_state_ended(&mut self) {
        if let Some(word) = self.asyncx.as_ref().and_then(|a| a.living()) {
            self.count_living(word, Rmw::Sub);
        }
    }

    /// A value of closure `def` that nothing outside this frame keeps: it lives until the innermost
    /// scope ends.
    pub(in crate::lower) fn note_living_here(&mut self, def: DefId) {
        let Some(word) = self.cx.living_word(def).filter(|_| !self.dead()) else {
            return;
        };
        self.count_living(word, Rmw::Add);
        let key = self.temp(Ty::Bool);
        let ended = Rc::new(move |lw: &mut FnLower<'_, '_>| lw.count_living(word, Rmw::Sub));
        self.own_run(key, ended.clone(), ended);
    }

    /// A value of closure `def` without an environment is made.
    pub(in crate::lower) fn note_made_uncounted(&mut self, def: DefId) {
        if let Some(word) = self.cx.living_word(def) {
            let word = Operand::Const(Const::Static(word), Ty::Ptr);
            // (Twice, so that a state that ends after this leaves enough.)
            let store = AtomicCall::Store {
                bits: 64,
                order: Order::Relaxed,
            };
            self.atomic_call(
                store,
                vec![word, cint(i128::from(LIVING_UNCOUNTED) * 2, Ty::U64)],
            );
        }
    }
}
