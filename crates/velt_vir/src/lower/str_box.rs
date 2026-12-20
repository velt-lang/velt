//! Static string boxes (#379 records part 2a): a string literal of the program's own code held
//! as an `any` points at one box per distinct literal, made on its first use, instead of a new
//! heap box per conversion.
//!
//! Each distinct literal has one writable word (a `mutable` static, as a static atomic's: VIR
//! statics are read-only otherwise, and a share writes the box's count), named by the literal's
//! text so that the versions of a `velt dev` session share it. A use loads the word (acquire);
//! when it is 0 (the first use), a box is allocated with the literal's static string in it and
//! the `undefined` array box's immortal count, and published with a compare-and-swap: a thread
//! that loses the race frees its box and takes the winner's. Shares and drops count the box as
//! any shared box (any_borrowed.rs); its count never comes near 1, so no drop frees it and no
//! test takes it as unique (a transfer to another thread copies it). The exit's statics drop
//! frees the boxes (`free_str_boxes`), for the leak counters.
//!
//! Std's own literals keep their boxes (the std cache holds std code built for every program),
//! and so does a program with a lock set, whose boxes are counted per copy (`shared_dyn_box`).

use velt_sema::hir::{self, TyId, TyKind};

use super::glue::VtableKey;
use super::operand::proj;
use super::{cint, Cx, FnLower};
use crate::atomic::{AtomicCall, Order};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Ty};

/// A static box's count: the `undefined` array box's (undefined_array.rs), far from 1 and from
/// every flag bit of a count word.
const IMMORTAL: i128 = 1 << 40;

impl Cx<'_> {
    /// The writable word holding the box of the string literal `s` (0 until its first use).
    fn str_box_word(&mut self, s: &str) -> StaticId {
        self.facts.str_boxes = true;
        if let Some(&id) = self.str_box_words.get(s) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            relocs: vec![],
            mutable: Some(crate::tls::stable_id(&format!("velt.lower.str_box:{s}"))),
            ..Default::default()
        });
        self.str_box_words.insert(s.to_string(), id);
        id
    }

    /// Whether the program made a static string box (the statics drop frees them).
    pub(super) fn str_boxes_used(&self) -> bool {
        !self.str_box_words.is_empty()
    }
}

impl FnLower<'_, '_> {
    /// `ToDyn(e)` through implementation `impl_index` as the interface value `ty`, when `e` is a
    /// string literal of the program's own code that takes a static box (module docs); `None`
    /// otherwise.
    pub(super) fn str_lit_to_dyn(
        &mut self,
        e: &hir::Expr,
        impl_index: u32,
        ty: TyId,
    ) -> Option<Operand> {
        let hir::ExprKind::Lit(hir::Lit::Str(s)) = &e.kind else {
            return None;
        };
        let cty = self.sub(e.ty);
        let user = self.cx.locs.as_ref().is_some_and(|m| !m.is_std(e.span));
        if !user
            || self.dead()
            || !matches!(self.cx.kind(cty), TyKind::Str)
            || !self.cx.is_any_impl(impl_index)
            || !self.cx.shared_dyn_box(cty)
        {
            return None;
        }
        let data = self.str_box(s, cty);
        let imp = self.cx.hir.any_impl.unwrap_or(0);
        let table = self.vtable_addr(VtableKey::Impl(imp, cty));
        let vt = self.cx.ty(ty);
        let Ty::Agg(a) = vt else {
            super::ice("an `any` is an aggregate");
        };
        let out = self.temp(vt);
        self.assign(Place::local(out), Rvalue::Aggregate(a, vec![data, table]));
        Some(Operand::Copy(Place::local(out)))
    }

    /// The box of the string literal `s` (of the string type `str_ty`), made on first use.
    fn str_box(&mut self, s: &str, str_ty: TyId) -> Operand {
        let word = Operand::Const(Const::Static(self.cx.str_box_word(s)), Ty::Ptr);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Acquire,
        };
        let w = self.atomic_call(load, vec![word.clone()]);
        let out = self.temp(Ty::U64);
        self.assign(Place::local(out), Rvalue::Use(w.clone()));
        let none = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, w, cint(0, Ty::U64)));
        let (make, done) = (self.new_block(), self.new_block());
        self.branch(none, make, done);
        self.switch_to(make);
        let vt = self.cx.ty(str_ty);
        let b = self.counted_alloc(vt);
        let bp = self.operand_place(b.clone(), Ty::Ptr);
        let text = self.str_lit(s);
        self.store(proj(&bp, Proj::Deref(vt)), text);
        let c = self.count_place(b.clone());
        self.assign(c, Rvalue::Use(cint(IMMORTAL, Ty::U64)));
        let bw = self.cast_to(b.clone(), Ty::Ptr, Ty::U64);
        let cas = AtomicCall::Cas {
            bits: 64,
            order: Order::AcqRel,
            failure: Order::Acquire,
            weak: false,
        };
        let old = self.atomic_call(cas, vec![word, cint(0, Ty::U64), bw.clone()]);
        let won = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, old.clone(), cint(0, Ty::U64)),
        );
        let (mine, theirs) = (self.new_block(), self.new_block());
        self.branch(won, mine, theirs);
        self.switch_to(mine);
        self.assign(Place::local(out), Rvalue::Use(bw));
        self.goto(done);
        self.switch_to(theirs);
        self.counted_free(b, vt);
        self.assign(Place::local(out), Rvalue::Use(old));
        self.goto(done);
        self.switch_to(done);
        self.cast_to(Operand::Copy(Place::local(out)), Ty::U64, Ty::Ptr)
    }

    /// In the exit's statics drop: frees every static string box made (for the leak counters),
    /// and empties its word.
    pub(super) fn free_str_boxes(&mut self) {
        let words: Vec<StaticId> = {
            let mut w: Vec<(&String, &StaticId)> = self.cx.str_box_words.iter().collect();
            w.sort();
            w.into_iter().map(|(_, id)| *id).collect()
        };
        let str_ty = self.cx.intern(TyKind::Str);
        let vt = self.cx.ty(str_ty);
        for id in words {
            let word = Operand::Const(Const::Static(id), Ty::Ptr);
            let swap = AtomicCall::Rmw {
                op: crate::atomic::Rmw::Xchg,
                bits: 64,
                order: Order::AcqRel,
            };
            let w = self.atomic_call(swap, vec![word, cint(0, Ty::U64)]);
            let made = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Ne, w.clone(), cint(0, Ty::U64)),
            );
            let (free, done) = (self.new_block(), self.new_block());
            self.branch(made, free, done);
            self.switch_to(free);
            let p = self.cast_to(w, Ty::U64, Ty::Ptr);
            self.counted_free(p, vt);
            self.goto(done);
            self.switch_to(done);
        }
    }
}
