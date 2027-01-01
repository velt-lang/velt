//! A key that the source of a converted object refuses (#924): `(v as T as any)[key]`, where the object
//! `v` held has a member of that name which no value can be made of (`constructor`, a method). The read is
//! std's (std/lang/hooks/extra_source.velt `sourceGet`), below the slot of the converted object, so the
//! `TypeError` is not made there: `sourceGet` answers an `undefined` with a mark, and the slot, which knows
//! the mark, returns the status of a read it refuses itself. The code that reads throws the error then, to
//! the `catch` that takes it.

use velt_sema::hir::{Def, Nothing};

use super::super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::super::operand::proj;
use super::super::{cint, Cx, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, StaticId, Ty};

impl Cx<'_> {
    /// The immortal box that marks an `undefined` as a refused read, as `Cx::null_box` is `null`'s, of a
    /// content of its own.
    fn refused_box(&mut self) -> StaticId {
        let key = (b"refused box".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        let mut bytes = vec![0; 16];
        bytes[2..6].copy_from_slice(b"lack");
        self.statics.push(crate::vir::StaticData {
            bytes,
            align: 8,
            relocs: vec![(8, Const::Static(id))],
            mutable: None,
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// Is the function being lowered std's `sourceGet`?
    fn reads_source(&self) -> bool {
        const GET: &str = velt_common::std_item!(lang_hooks_extra_source, "sourceGet");
        (self.cur_def).is_some_and(|d| matches!(self.hir.def(d), Def::Fn(f) if f.name == GET))
    }
}

impl FnLower<'_, '_> {
    /// In `sourceGet`, after a read whose status is `st`: one refused is the marked `undefined` in the `any`
    /// at `out`, and read. The status then.
    pub(in crate::lower) fn mark_refused(&mut self, st: Operand, out: &Operand) -> Operand {
        if self.dead() || !self.cx.reads_source() {
            return st;
        }
        let now = Place::local(self.temp(Ty::U8));
        self.assign(now.clone(), Rvalue::Use(st.clone()));
        let is = Rvalue::Binary(BinOp::Eq, st, cint(ST_UNSUPPORTED, Ty::U8));
        let is = self.rvalue_temp(Ty::Bool, is);
        let (refused, done) = (self.new_block(), self.new_block());
        self.branch(is, refused, done);
        self.switch_to(refused);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let out = self.operand_place(out.clone(), Ty::Ptr);
        let out = proj(&out, Proj::Deref(avt));
        self.any_nothing_into(Nothing::Undefined, &out);
        let mark = Operand::Const(Const::Static(self.cx.refused_box()), Ty::Ptr);
        self.assign(proj(&out, Proj::Field(0)), Rvalue::Use(mark));
        self.assign(now.clone(), Rvalue::Use(cint(ST_OK, Ty::U8)));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(now)
    }

    /// In a slot, after a read of the source into the `any` at `v`: `refuse` ends the slot where the source
    /// refused it. On in a new block.
    pub(in crate::lower) fn refused_source(&mut self, v: &Place, refuse: impl FnOnce(&mut Self)) {
        let mark = Operand::Const(Const::Static(self.cx.refused_box()), Ty::Ptr);
        let data = Operand::Copy(proj(v, Proj::Field(0)));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, data, mark));
        let (refused, on) = (self.new_block(), self.new_block());
        self.branch(is, refused, on);
        self.switch_to(refused);
        refuse(self);
        self.switch_to(on);
    }
}
