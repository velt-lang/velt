//! The `any` tables that are not built ([`Cx::note_made`]): code names one for a value of a type that
//! nobody makes, such as generic code that no value ever reaches. Each is an empty static while the
//! pass runs, as the table may still be built. What is left of them when the program is complete is
//! one table of full length, whose every function stops the program (one for each signature the slots
//! of built tables have, as a call through a table has to fit it): if a value of such a type were
//! there after all, a fault of the compiler, its first use says so, where a read past the end of an
//! empty static would take what lies behind it for a function.
//!
//! A descriptor compared with such a table (`v as View`, [`Cx::table_mark`]) is still compared with the
//! type's own static, which no descriptor is.
//!
//! Not in a pass whose context is kept for the next edit (`Cx::finish_kept`, `velt dev`): what is made
//! after that edit may have its table built in the static its code names already.

use std::collections::btree_map::{BTreeMap, Entry};

use rustc_hash::FxHashSet;

use super::super::any::{SLOT_TAG, TAG_OBJECT};
use super::super::any_receiver::SLOT_LENGTHS;
use super::super::{Cx, FnLower, Work};
use super::vtable::{VtableKey, HIDDEN, SLOT_DISPLAY};
use crate::notes::each_const;
use crate::vir::{
    Callee, Const, FuncId, Function, Operand, Rvalue, StaticData, StaticId, Stmt, Terminator, Ty,
};

impl Cx<'_> {
    /// Before the program is put together: what its code holds values with of the tables nobody built is
    /// the one that stops.
    pub(in crate::lower) fn stop_unbuilt(&mut self) {
        let held = self.lay.unmade_held.iter();
        let marks: FxHashSet<StaticId> = held
            .filter_map(|t| self.lay.marks.get(t).copied())
            .collect();
        let uses = |f: &Function| {
            let mut found = false;
            each_const(&f.whole(), &mut |c| {
                found |= matches!(c, Const::Static(s) if marks.contains(s));
            });
            found
        };
        let users: Vec<usize> = match marks.is_empty() {
            true => vec![],
            false => (self.funcs.iter().enumerate())
                .filter(|(_, f)| f.as_ref().is_some_and(uses))
                .map(|(i, _)| i)
                .collect(),
        };
        if users.is_empty() {
            return;
        }
        let signatures = self.slot_signatures();
        let stops: Vec<(i128, FuncId)> = (signatures.into_iter())
            .map(|(slot, sig)| (slot, self.func(Work::UnbuiltSlot(sig.0, sig.1))))
            .collect();
        self.drain(true);
        let display = self.empty_display();
        let n = SLOT_LENGTHS + HIDDEN + 1;
        let at = |slot: i128| (8 * (slot + HIDDEN)) as u32;
        let mut relocs: Vec<(u32, Const)> = (stops.into_iter())
            .map(|(slot, f)| (at(slot), Const::Func(f)))
            .collect();
        relocs.push((at(SLOT_DISPLAY), Const::Static(display)));
        let mut bytes = vec![0; 8 * n as usize];
        bytes[at(SLOT_TAG) as usize..][..8].copy_from_slice(&TAG_OBJECT.to_le_bytes());
        self.statics.push(StaticData {
            bytes,
            align: 8,
            relocs,
            ..Default::default()
        });
        let table = StaticId(self.statics.len() as u32 - 1);
        let swap = |c: &mut Const| {
            if matches!(c, Const::Static(s) if marks.contains(s)) {
                *c = Const::Static(table);
            }
        };
        for i in users {
            let Some(f) = &mut self.funcs[i] else {
                continue;
            };
            let packed = f.is_packed();
            f.unpack();
            held_consts(f, &swap);
            if packed {
                f.pack_noting();
            }
        }
        for s in self.statics.all_mut() {
            s.relocs.iter_mut().for_each(|(_, c)| swap(c));
        }
    }
}

/// The parameters and the result of a function in a slot.
type Signature = (Vec<Ty>, Ty);

impl Cx<'_> {
    /// Each slot of the `any` tables this pass built that holds a function, with the signature it has: a slot
    /// no table has nothing calls. A slot has one for all types, but for one that a record's table and an
    /// object's use each for its own (21, any_named_get.rs and any_receiver.rs), which nothing calls before
    /// another slot of the same table answered: the first by name there, as the tables come in no order.
    fn slot_signatures(&self) -> BTreeMap<i128, Signature> {
        let any = self.hir.any_impl();
        let mut found = BTreeMap::new();
        let tables = (self.lay.vtables.iter())
            .filter(|(k, _)| matches!(k, VtableKey::Impl(i, _) if Some(*i) == any));
        for (_, t) in tables {
            for (at, c) in &self.statics[t.0 as usize].relocs {
                let slot = i128::from(*at / 8) - HIDDEN;
                let Const::Func(f) = c else { continue };
                let Some(f) = self.funcs[f.0 as usize].as_ref() else {
                    continue;
                };
                let name = |(params, ret): &Signature| format!("{params:?} {ret:?}");
                match found.entry(slot) {
                    Entry::Vacant(e) => {
                        e.insert((f.params.clone(), f.ret));
                    }
                    Entry::Occupied(mut e) => {
                        let (params, ret) = e.get();
                        if (params, *ret) != (&f.params, f.ret) {
                            let other = (f.params.clone(), f.ret);
                            if name(&other) < name(e.get()) {
                                e.insert(other);
                            }
                        }
                    }
                }
            }
        }
        found
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The function of this signature in the slots of the table that stops (module docs). It never returns.
    pub(in crate::lower) fn build_unbuilt_slot(
        cx: &'c mut Cx<'h>,
        params: &[Ty],
        ret: Ty,
    ) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        for p in params {
            lw.new_local(*p, None);
        }
        lw.panic_msg(
            "a value held as `any` has a type the compiler found no value of: this is a fault of \
             the compiler, please report it",
        );
        lw.terminate(Terminator::Unreachable);
        let of: String = (params.iter().chain([&ret]))
            .map(|t| format!("_{t:?}").to_lowercase())
            .collect();
        lw.finish(format!("_Ganyunbuilt{of}"), params.to_vec(), ret)
    }
}

/// Every constant `f` may hold a value with: all but those it compares with.
fn held_consts(f: &mut Function, each: &dyn Fn(&mut Const)) {
    let op = |o: &mut Operand| {
        if let Operand::Const(c, _) = o {
            each(c);
        }
    };
    for b in &mut f.blocks {
        for s in &mut b.stmts {
            match s {
                Stmt::Assign(_, rv) => match rv {
                    Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => op(a),
                    Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                        ops.iter_mut().for_each(op)
                    }
                    Rvalue::Binary(..) | Rvalue::AddrOf(_) => {}
                },
                Stmt::MemCopy { .. }
                | Stmt::MemCopyDyn { .. }
                | Stmt::MemSet { .. }
                | Stmt::Nop => {}
            }
        }
        match &mut b.term {
            Terminator::Call { callee, args, .. } => {
                if let Callee::Ptr(through) = callee {
                    op(&mut through.target);
                }
                args.iter_mut().for_each(op);
            }
            Terminator::Return(a) => op(a),
            Terminator::Branch { .. }
            | Terminator::Switch { .. }
            | Terminator::Goto(_)
            | Terminator::Unreachable => {}
        }
    }
}
