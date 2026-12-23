//! A conversion of an `any` to an object type that keeps extra keys (extra_keys.rs) tells a few
//! source types by their table. What it knows of them it uses for the members too: a field of the
//! source that has the very type of the target's is read from the object, without the call
//! through the table, the name's comparisons and the box a read through `any` makes of it.

use velt_sema::hir::{self, TyId, TyKind};

use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Terminator, Ty};

/// The source types a conversion tells apart ([`FnLower::known_source`]).
pub(super) struct Known {
    /// Which of `types` the source is of: its index plus 1, or 0.
    which: Place,
    /// Each type, and whether its objects can have a key the target lacks.
    pub(super) types: Vec<(TyId, bool)>,
}

impl FnLower<'_, '_> {
    /// Tell the type of the object whose `any` table is `desc`, about to be converted to `ty`,
    /// whose fields are `names`. `None` where `ty` keeps no extra keys, or no type is known.
    pub(super) fn known_source(
        &mut self,
        desc: &Operand,
        ty: TyId,
        names: &[String],
    ) -> Option<Known> {
        self.cx.extras_slot(ty)?;
        let types = self.cx.extra_sources(ty, names);
        if types.is_empty() {
            return None;
        }
        let which = Place::local(self.temp(Ty::U64));
        self.assign(which.clone(), Rvalue::Use(cint(0, Ty::U64)));
        let done = self.new_block();
        for (i, &(s, _)) in types.iter().enumerate() {
            let want = self.extra_table(s);
            let is = Rvalue::Binary(BinOp::Eq, desc.clone(), want);
            let is = self.rvalue_temp(Ty::Bool, is);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            self.assign(which.clone(), Rvalue::Use(cint(i as i128 + 1, Ty::U64)));
            self.goto(done);
            self.switch_to(no);
        }
        self.goto(done);
        self.switch_to(done);
        Some(Known { which, types })
    }

    /// Run `each` for every one of `picked` (indices into `known.types`) in the block where the
    /// source is of that type, then go on to `done`; any other source goes on here.
    pub(super) fn each_known(
        &mut self,
        known: &Known,
        picked: impl Iterator<Item = usize>,
        done: vir::BlockId,
        mut each: impl FnMut(&mut Self, usize),
    ) {
        let blocks: Vec<(usize, vir::BlockId)> = picked.map(|i| (i, self.new_block())).collect();
        let rest = self.new_block();
        self.terminate(Terminator::Switch {
            value: Operand::Copy(known.which.clone()),
            cases: blocks.iter().map(|&(i, b)| (i as i128 + 1, b)).collect(),
            default: rest,
        });
        for (i, b) in blocks {
            self.switch_to(b);
            each(self, i);
            self.goto(done);
        }
        self.switch_to(rest);
    }

    /// The member `name`, of type `fty`, of the source whose `any` data is `data`, read into
    /// `out`, then on to `done`, where the source is of a known type with that very field; any
    /// other source goes on here. `false`, with nothing done, when no known type has it.
    pub(super) fn known_member(
        &mut self,
        (known, data): (&Known, &Operand),
        (name, fty): (&str, TyId),
        out: &Place,
        done: vir::BlockId,
    ) -> bool {
        let fields: Vec<Option<u32>> = (known.types.iter())
            .map(|&(s, _)| self.known_field(s, name, fty))
            .collect();
        if fields.iter().all(Option::is_none) {
            return false;
        }
        let picked = (0..fields.len()).filter(|&i| fields[i].is_some());
        self.each_known(known, picked, done, |lw, i| {
            let (s, Some(f)) = (known.types[i].0, fields[i]) else {
                return;
            };
            let d = lw.copy_to_temp(data.clone(), Ty::Ptr);
            let vp = lw.any_value_place(d, s);
            let at = lw.field_place(&vp, s, f);
            let v = match lw.cx.kind(fty) {
                TyKind::Option(have, _) => {
                    let v = lw.share_value(Operand::Copy(at), have);
                    lw.some_of(fty, v)
                }
                _ => lw.share_value(Operand::Copy(at), fty),
            };
            lw.assign(out.clone(), Rvalue::Use(v));
        });
        true
    }

    /// The index of field `name` of the object type `s` when a read of it through `any` gives
    /// what it stores, as a value of `fty` (or what an option `fty` holds): a string, a number, a
    /// boolean or an object, one every object of `s` has, no accessor, in a program where nothing
    /// redefines it.
    fn known_field(&mut self, s: TyId, name: &str, fty: TyId) -> Option<u32> {
        if self.cx.boxing.proxies_anywhere.get() || self.added_props() {
            return None;
        }
        let fty = match self.cx.kind(fty) {
            TyKind::Option(e, _) => e,
            _ => fty,
        };
        match self.cx.kind(fty) {
            TyKind::Str | TyKind::Float(_) | TyKind::Int(_) | TyKind::Bool => {}
            // An object: another reference to it, as the box of a read and its conversion give.
            TyKind::Adt(..) if self.cx.boxed(fty) && self.plain_adt(fty).is_some() => {}
            _ => return None,
        }
        let (d, _) = self.plain_adt(s)?;
        let a = self.cx.adt_def(d);
        if a.kind != hir::AdtKind::Anon {
            return None;
        }
        let i = a.fields.iter().position(|f| f.name == name)?;
        let f = &a.fields[i];
        if f.optional || f.presence || f.cell {
            return None;
        }
        if self.dyn_members_of(d).iter().any(|m| m.name == name) {
            return None;
        }
        let have = self.cx.member_ty(s, i as u32);
        (self.cx.canon(have) == self.cx.canon(fty)).then_some(i as u32)
    }
}
