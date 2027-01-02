//! A read through `any` of a record's key named as a member every object inherits (`constructor`,
//! `__proto__`, #6516). The record may have it as a key of its own,
//! which nearly no read meets, so the usual read pays nothing for it: `Glue::AnyGet` of a record
//! answers `ST_NAMED` for these names alone, and the place that reads asks slot 23 of the `any`
//! table, which only the tables of records have, on its way to the error (`any_get_again`).

use velt_sema::hir::{TyId, TyKind};

use super::any_glue::OBJECT_PROTO;
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::FnLower;
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

/// The slot of `Glue::AnyGetNamed`, for nothing else in the table of any type: a read of a value whose
/// type the optimizer knows calls what its table has here, also where that code never runs.
pub(super) const SLOT_GET_NAMED: i128 = 23;
/// The answer of a record's `Glue::AnyGet` for a key named as an inherited member: not read.
pub(super) const ST_NAMED: i128 = 12;

impl FnLower<'_, '_> {
    /// `any_get_str` of the key `name`, whose string is at `key`, into `out`. Where it is none of the
    /// inherited members' names there is nothing to ask again, and no code for it: kept beside a
    /// read in a loop, it would keep the value read in memory.
    pub(super) fn any_get_name(
        &mut self,
        data: &Operand,
        desc: &Operand,
        name: &str,
        (key, out): (Operand, Operand),
    ) {
        let key = self.name_key(name).unwrap_or(key);
        let outer = std::mem::replace(&mut self.other_key, !OBJECT_PROTO.contains(&name));
        self.any_get_str(data, desc, key, out);
        self.other_key = outer;
    }

    /// The address of the constant name `name`, as a string that holds its text itself, as the keys
    /// of a record that was parsed do: its hash and a comparison with it read one value, and the
    /// place that reads hands over an address. `None`: a name that has no room in one.
    pub(super) fn name_key(&mut self, name: &str) -> Option<Operand> {
        const ROOM: usize = 23;
        if !name.is_ascii() || name.is_empty() || name.len() > ROOM {
            return None;
        }
        // rt_abi.md "Strings": the text, then its length and the bit of this form.
        let mut words = [0u8; ROOM + 1];
        words[..name.len()].copy_from_slice(name.as_bytes());
        words[ROOM] = 0x80 | name.len() as u8;
        let id = self.cx.static_bytes(words.to_vec(), 8);
        Some(Operand::Const(Const::Static(id), Ty::Ptr))
    }

    /// The answer to a read that `SLOT_GET` answered with `st`: slot 23's where it is `ST_NAMED`.
    pub(super) fn any_get_again(
        &mut self,
        st: Operand,
        (data, desc): (&Operand, &Operand),
        (key, out): (&Operand, &Operand),
    ) -> Operand {
        if self.other_key || !self.cx.boxing.any_named_reads.get() {
            return st;
        }
        let answer = self.copy_to_temp(st, Ty::U8);
        let is = |lw: &mut Self, status: i128| {
            let st = Operand::Copy(Place::local(answer));
            lw.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, st, super::cint(status, Ty::U8)),
            )
        };
        let (bad, named, done) = (self.new_block(), self.new_block(), self.new_block());
        let ok = is(self, ST_OK);
        self.branch(ok, done, bad);
        self.switch_to(bad);
        let again = is(self, ST_NAMED);
        self.branch(again, named, done);
        self.switch_to(named);
        // Of copies made here: were the slots of the usual read passed to this call, their address
        // would be known elsewhere, and LLVM keep the key and the value read in memory.
        let any = self.cx.any_ty();
        let (str_ty, avt) = (Ty::Agg(STR_AGG), self.cx.ty(any));
        let written = |lw: &mut Self, at: &Operand, t: Ty| {
            let p = lw.operand_place(at.clone(), Ty::Ptr);
            proj(&p, Proj::Deref(t))
        };
        let k = written(self, key, str_ty);
        let k = Place::local(self.copy_to_temp(Operand::Copy(k), str_ty));
        let got = Place::local(self.temp(avt));
        let args = vec![data.clone(), self.addr(k), self.addr(got.clone())];
        let st = self.any_slot(desc.clone(), SLOT_GET_NAMED, args, vec![Ty::Ptr; 3]);
        let st = self.any_get_status(st);
        self.assign(Place::local(answer), Rvalue::Use(st));
        let read = is(self, ST_OK);
        let take = self.new_block();
        self.branch(read, take, done);
        self.switch_to(take);
        let out = written(self, out, avt);
        self.assign(out, Rvalue::Use(Operand::Copy(got)));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(answer))
    }

    /// The body of `Glue::AnyGetNamed` for the record type `ty`.
    pub(super) fn any_get_named_body(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        out: vir::Local,
        ty: TyId,
    ) {
        self.push_scope(super::ScopeKind::Block);
        let (inherited, own) = (self.new_block(), self.new_block());
        self.when_inherited((data, key), ty, inherited, own);
        self.switch_to(inherited);
        self.ret_status(ST_UNSUPPORTED);
        self.switch_to(own);
        if let Some((_, v)) = self.prelude_record(ty) {
            let this = ty::Record::arg(self.any_this(data, ty));
            let k = ty::Str::arg(Operand::Copy(Place::local(key)));
            let out = self.any_out(out);
            hooks::record_own_get(self, [v], this, k).emit_to(self, out);
        }
        self.ret_asked(data, key, ty);
        self.scopes.pop();
    }

    /// Goes to `inherited` where the string `key`, one of `Object.prototype`'s names, is a member the
    /// record at `data` inherits, and to `own` where the record has the key itself, which is one like
    /// any other (#6516), or inherits none
    /// (`Object.create(null)`).
    pub(super) fn when_inherited(
        &mut self,
        (data, key): (vir::Local, vir::Local),
        ty: TyId,
        inherited: vir::BlockId,
        own: vir::BlockId,
    ) {
        match self.prelude_record(ty) {
            Some((k, v)) if matches!(self.cx.kind(k), TyKind::Str) => {
                let this = ty::Record::arg(self.any_this(data, ty));
                let k = ty::Str::arg(Operand::Copy(Place::local(key)));
                let inherits = hooks::record_inherits(self, [v], this, k).emit(self).op();
                self.branch(inherits, inherited, own);
            }
            _ => self.goto(inherited),
        }
    }
}
