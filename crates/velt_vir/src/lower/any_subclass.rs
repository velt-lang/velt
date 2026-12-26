//! Objects held as one of their base classes and converted to `any`: the `any`'s descriptor is the
//! base class's, so its glue hands the object to the glue of the object's own class
//! ([`FnLower::any_subclass_dispatch`]).
//!
//! The object's class id tells its class. For a generic class (`class G<T> extends B`) it doesn't
//! tell the type arguments, which the object's fields and methods depend on; the object's table
//! does, as each instantiation has its own. So the glue compares it with the tables of the
//! instantiations the program makes objects of (`Boxing::class_instances`): the tables a lowering
//! pass built, known to the next one. Only the classes some code asks for are kept
//! (`Facts::instances_asked`), so other programs take no more passes for it.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::any_member::ST_UNSUPPORTED;
use super::class_test::ClassWord;
use super::glue::Glue;
use super::{cint, Cx, FnLower, VtableKey, Work};
use crate::vir::{self, BinOp, Callee, Operand, Place, Rvalue, Terminator, Ty};

impl Cx<'_> {
    /// The types of the subclasses of class type `t` an object held as a `t` may be of: a generic
    /// one's as the instantiations the program makes.
    pub(super) fn subclass_types(&mut self, t: TyId) -> Vec<TyId> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return vec![];
        };
        if !self.is_class(t) || !self.has_header(d) {
            return vec![];
        }
        let mut out = vec![];
        for s in self.subclasses(d) {
            if self.adt_def(s).generics != 0 {
                out.extend(self.instances_as(s, t));
                continue;
            }
            let c = self.intern(TyKind::Adt(s, vec![]));
            if self.self_and_bases(c).contains(&t) {
                out.push(c);
            }
        }
        out
    }

    /// The instantiations of generic class `d` the program makes objects of that are a `base`.
    pub(super) fn instances_as(&mut self, d: DefId, base: TyId) -> Vec<TyId> {
        self.note_instances_asked(d);
        super::record::answer("instances_as", (d, base), |o| {
            let mut found: Vec<TyId> = self.boxing.class_instances.all(o).copied().collect();
            found.retain(|&t| {
                matches!(self.kind(t), TyKind::Adt(c, _) if c == d)
                    && self.self_and_bases(t).contains(&base)
            });
            found
        })
    }

    /// The classes extending class `d` an object held as `any` may be of: each with its class id
    /// and how many type parameters it has.
    pub(super) fn any_subclasses(&mut self, d: DefId) -> Vec<(u64, DefId, u32)> {
        super::record::answer("any_subclasses", d, |_| {
            let mut out = vec![];
            for s in self.subclasses(d) {
                // A `declare c type` has no class id and no subclasses (#4125).
                let of = match self.hir.def(s) {
                    hir::Def::Adt(a) if a.kind == hir::AdtKind::Class && !a.c_type => a.generics,
                    _ => continue,
                };
                out.push((self.class_id(s), s, of));
            }
            out
        })
    }
}

impl FnLower<'_, '_> {
    /// For a class whose objects may be of a subclass: return the result of glue `g` of the
    /// object's own class. Continues in the block for an object of `d` itself.
    pub(super) fn any_subclass_dispatch(
        &mut self,
        g: Glue,
        ty: TyId,
        d: DefId,
        params: &[vir::Local],
    ) {
        self.any_subclass_dispatch_as(g, ty, d, params, (Ty::U8, ST_UNSUPPORTED));
    }

    /// [`any_subclass_dispatch`](Self::any_subclass_dispatch) of a glue whose result has VIR
    /// type `ret`, answering `unsupported` for an object of an instantiation this pass doesn't
    /// know (the next one does).
    pub(super) fn any_subclass_dispatch_as(
        &mut self,
        g: Glue,
        ty: TyId,
        d: DefId,
        params: &[vir::Local],
        (ret, unsupported): (Ty, i128),
    ) {
        if !self.cx.is_class(ty) || !self.cx.has_header(d) {
            return;
        }
        if !self.cx.has_subclasses(d) {
            return;
        }
        let subs = self.cx.any_subclasses(d);
        let vt = self.obj_vtable(Operand::Copy(Place::local(params[0])), ty);
        let id = self.vtable_class_id(vt.clone());
        let own = self.new_block();
        let blocks: Vec<_> = subs.iter().map(|_| self.new_block()).collect();
        let cases = subs
            .iter()
            .zip(&blocks)
            .map(|((cid, _, _), b)| (*cid as i128, *b))
            .collect();
        // `own` is reached by the class id of `d` itself (the cases list the subclasses only).
        self.terminate(Terminator::Switch {
            value: id,
            cases,
            default: own,
        });
        for ((_, s, generics), b) in subs.into_iter().zip(blocks) {
            self.switch_to(b);
            if generics == 0 {
                let sty = self.cx.intern(TyKind::Adt(s, vec![]));
                self.glue_result(g, sty, params, ret);
                continue;
            }
            for inst in self.cx.instances_as(s, ty) {
                let is = self.table_is(vt.clone(), inst);
                let (yes, no) = (self.new_block(), self.new_block());
                self.branch(is, yes, no);
                self.switch_to(yes);
                self.glue_result(g, inst, params, ret);
                self.switch_to(no);
            }
            self.terminate(Terminator::Return(cint(unsupported, ret)));
        }
        self.switch_to(own);
    }

    /// Return what glue `g` of `ty` gives for `params`.
    fn glue_result(&mut self, g: Glue, ty: TyId, params: &[vir::Local], ret: Ty) {
        let f = self.cx.func(Work::Glue(g, ty));
        let out = Place::local(self.temp(ret));
        let args = params
            .iter()
            .map(|&p| Operand::Copy(Place::local(p)))
            .collect();
        self.call(Callee::Func(f), args, Some(out.clone()), false);
        self.terminate(Terminator::Return(Operand::Copy(out)));
    }

    /// Is the table at `vt` the one of class instantiation `inst`?
    fn table_is(&mut self, vt: Operand, inst: TyId) -> Operand {
        let want = self.vtable_addr(VtableKey::Class(inst));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, vt, want))
    }

    /// Is the object table at `vt` one of class type `t`: by its class id, and that of a generic
    /// class by its address (module docs)?
    pub(super) fn table_of_class(&mut self, vt: Operand, t: TyId) -> Operand {
        match self.cx.kind(t) {
            TyKind::Adt(d, args) if args.is_empty() => {
                let id = self.vtable_class_id(vt);
                let own = cint(self.cx.class_id(d) as i128, Ty::U64);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, own))
            }
            _ => self.table_is(vt, t),
        }
    }

    /// The instantiations whose objects are a `ty`, an instantiation of a generic class, that an
    /// `any` may hold with another descriptor than `ty`'s: `ty` itself, held as one of its base
    /// classes, and those of its generic subclasses.
    pub(super) fn held_instances(&mut self, ty: TyId) -> Vec<TyId> {
        let TyKind::Adt(d, args) = self.cx.kind(ty) else {
            return vec![];
        };
        if args.is_empty() || !self.cx.is_class(ty) || !self.cx.has_header(d) {
            return vec![];
        }
        let mut classes: Vec<DefId> = (self.cx.subclasses(d).into_iter())
            .filter(|&s| self.cx.adt_def(s).generics != 0)
            .collect();
        if self.cx.class_base(d).is_some() {
            classes.push(d);
        }
        (classes.into_iter())
            .flat_map(|s| self.cx.instances_as(s, ty))
            .collect()
    }

    /// Whether the object the `any` at `p` (of type `from`) holds is of one of `insts`.
    pub(super) fn instance_of_any(&mut self, p: &Place, from: TyId, insts: &[TyId]) -> Operand {
        let vt = self.class_word_of(p, from, ClassWord::Table);
        let mut found = cint(0, Ty::Bool);
        for &t in insts {
            let is = self.table_is(vt.clone(), t);
            found = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, found, is));
        }
        found
    }
}
