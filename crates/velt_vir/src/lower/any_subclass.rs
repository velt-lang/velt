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
//!
//! A subclass that adds nothing its base class's glue would do otherwise (`class RangeError extends
//! Error {}`) is left to that glue ([`FnLower::same_members`]): every `Error` that becomes an `any`
//! would have the reads and calls of each of std's error classes otherwise. So are its keys (`in`,
//! `Object.keys`, `delete`) where the two list the same ([`FnLower::same_keys`]).

use velt_sema::hir::{self, DefId, DynMember, DynMemberKind, TyId, TyKind};

use super::any_member::ST_UNSUPPORTED;
use super::class_test::ClassWord;
use super::glue::Glue;
use super::{cint, Cx, FnLower, VtableKey, Work};
use crate::vir::{self, BinOp, Callee, Operand, Place, Rvalue, Terminator, Ty};

/// Does `g` do for an object what the fields and members of its class say, and nothing else?
fn by_members(g: Glue) -> bool {
    matches!(
        g,
        Glue::AnyGet | Glue::AnyIndex | Glue::AnyCall | Glue::AnySet
    )
}

/// Does `g` do for an object what its keys say, beside its members?
fn by_keys(g: Glue) -> bool {
    matches!(g, Glue::AnyHas | Glue::AnyKeys | Glue::AnyDelete)
}

/// Are the members `a` of a subclass those of its base class, `b`, in any order?
fn same(a: &[DynMember], b: &[DynMember]) -> bool {
    a.len() == b.len()
        && a.iter().all(|m| {
            b.iter().any(|n| {
                // (A `readonly` field names the class it was asked of.)
                let def = m.def == n.def || m.kind == DynMemberKind::ReadonlyField;
                (&m.name, m.kind, m.owner, m.rest) == (&n.name, n.kind, n.owner, n.rest) && def
            })
        })
}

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
        let mut subs = self.cx.any_subclasses(d);
        if by_members(g) || by_keys(g) {
            subs.retain(|&(_, s, _)| {
                !self.same_members(s, d) || by_keys(g) && !self.same_keys(s, d)
            });
            if subs.is_empty() {
                return;
            }
        }
        let vt = self.obj_vtable(Operand::Copy(Place::local(params[0])), ty);
        let id = self.vtable_class_id(vt.clone());
        let own = self.new_block();
        let blocks: Vec<_> = subs.iter().map(|_| self.new_block()).collect();
        let cases = subs
            .iter()
            .zip(&blocks)
            .map(|((cid, _, _), b)| (*cid as i128, *b))
            .collect();
        // `own` is reached by the class id of `d` itself, and by those of the subclasses that are the
        // same to `g` (the cases list the others).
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

    /// Does an `any` find in an object of `s`, a subclass of `d`, the fields and members of a `d`
    /// alone, each with the code it has in `d`?
    fn same_members(&mut self, s: DefId, d: DefId) -> bool {
        let (sub, base) = (self.cx.adt_def(s), self.cx.adt_def(d));
        if sub.generics + base.generics != 0 || sub.fields.len() != base.fields.len() {
            return false;
        }
        // A key it was given is a member too.
        if self.cx.keeps_extras(s) != self.cx.keeps_extras(d) {
            return false;
        }
        same(&self.dyn_members_of(s), &self.dyn_members_of(d))
            && same(&self.call_members_of(s), &self.call_members_of(d))
    }

    /// Beside [`Self::same_members`]: does an object of `s` list the keys an object of `d` does, in the order it
    /// does, and is what it inherits of a built-in the same?
    fn same_keys(&mut self, s: DefId, d: DefId) -> bool {
        let fields = |a: &hir::AdtDef| -> Vec<(String, bool, bool, bool, bool)> {
            let one = |f: &hir::FieldDef| {
                (
                    f.name.clone(),
                    f.optional,
                    f.cell,
                    f.declared_only,
                    f.private,
                )
            };
            a.fields.iter().map(one).collect()
        };
        let of = |s: &mut Self, d: DefId| {
            let prefix = match s.std_class(d) {
                true => s.cx.adt_def(d).fields.len(),
                false => s.std_base_fields(d),
            };
            let order = s.cx.class_record(d).map(|r| (r.words, r.after));
            let builtin = (s.class_builtin(d)).map(|b| (b.names, b.extra, b.typed_len));
            let keeps = s.cx.keeps_extras(d);
            (prefix, s.cx.error_keys(d), order, builtin, keeps)
        };
        fields(self.cx.adt_def(s)) == fields(self.cx.adt_def(d)) && of(self, s) == of(self, d)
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
