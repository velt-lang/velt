//! The fast path of `AnyTo` (any.rs `any_unbox`), shared with `Glue::AnyTrySet`
//! (any_try_set.rs): whether an `any` holds a value of the target type as it is, and the move of
//! that value out of it.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::any::TAG_OBJECT;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Whether the `any` at `p` (of type `from`) holds a `ty` of the target's own descriptor, or
    /// for a class without type arguments an instance of it or of a subclass: what `any_unbox`
    /// takes out as it is (`any_take_own`), converting nothing. For a type that is no union,
    /// option, string literal, `void` or dynamic type (`any_unbox` tests those otherwise).
    pub(super) fn any_holds_own(&mut self, p: &Place, from: TyId, ty: TyId) -> Operand {
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        match self.cx.kind(ty) {
            TyKind::Adt(..) => {
                self.cx.note_proxy_target(ty);
                self.cx.note_record_view(ty);
            }
            TyKind::Array(_) => self.cx.note_array_view(ty),
            TyKind::Tuple(_) => self.cx.note_tuple_view(ty),
            _ => {}
        }
        // A class without type arguments: an instance of it or of a subclass. A generic class
        // (`Box<number>`, `Map<string, string>`): the table of that very instantiation, since
        // its class id does not say what its type arguments are.
        let class = match self.cx.kind(ty) {
            TyKind::Adt(d, args) if self.cx.is_class(ty) && args.is_empty() => Some(d),
            _ => None,
        };
        match class {
            Some(class) => {
                // An instance of the class or of a subclass.
                let is_obj = self.any_tag_of(desc.clone());
                let obj = cint(TAG_OBJECT as i128, Ty::U64);
                let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, is_obj, obj));
                let (test_bb, no_bb, join) = (self.new_block(), self.new_block(), self.new_block());
                let r = Place::local(self.temp(Ty::Bool));
                self.branch(is_obj, test_bb, no_bb);
                self.switch_to(test_bb);
                let t = self.instance_test(p, from, class);
                self.assign(r.clone(), Rvalue::Use(t));
                self.goto(join);
                self.switch_to(no_bb);
                self.assign(
                    r.clone(),
                    Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
                );
                self.goto(join);
                self.switch_to(join);
                Operand::Copy(r)
            }
            // A program running no async code holds no promise, and can't build the table of
            // one (its glue is the executor's): the `any` is no promise, the test fails.
            None if matches!(self.cx.kind(ty), TyKind::Promise(..))
                && !self.cx.executor_loaded() =>
            {
                Operand::Const(Const::Bool(false), Ty::Bool)
            }
            // A generator type no `any` of the program holds: a table made for this test alone
            // would keep the glue of every member.
            None if self.cx.generator_never_held(ty) => {
                Operand::Const(Const::Bool(false), Ty::Bool)
            }
            None => {
                let want = Operand::Const(Const::Static(self.cx.table_mark(ty)), Ty::Ptr);
                let own = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want));
                let subs = self.generic_base_subclasses(ty);
                let insts = self.held_instances(ty);
                if subs.is_empty() && insts.is_empty() {
                    return own;
                }
                self.or_subclass_instance(p, from, own, (&subs, &insts))
            }
        }
    }

    /// The classes that extend the generic class instantiation `ty` (`class Sub extends
    /// Box<number>` for `Box<number>`, also `class G<U> extends Box<number>`), directly or through
    /// other classes, whatever their own type arguments: an instance of one, or of a subclass of
    /// one, is a `ty` (#5072). Its table is its own, so the comparison with `ty`'s misses it; its
    /// class test finds it.
    fn generic_base_subclasses(&mut self, ty: TyId) -> Vec<DefId> {
        let TyKind::Adt(_, args) = self.cx.kind(ty) else {
            return vec![];
        };
        if args.is_empty() || !self.cx.is_class(ty) {
            return vec![];
        }
        // Each class at its own parameters whose base chain reaches `ty`: a base that names none
        // of them is the same for every instantiation (`class G<U> extends Box<number>`), which
        // the class test then takes whatever its arguments. With its chain's classes before `ty`.
        let mut found: Vec<(DefId, Vec<DefId>)> = vec![];
        let o = crate::lower::record::never_kept("the classes extending an instantiation");
        for i in 0..self.cx.hir.all_defs(o).len() {
            let d = DefId(i as u32);
            let hir::Def::Adt(a) = self.cx.hir.def(d) else {
                continue;
            };
            if a.base.is_none() {
                continue;
            }
            let params = (0..a.generics)
                .map(|i| self.cx.intern(TyKind::Param(i)))
                .collect();
            let t = self.cx.intern(TyKind::Adt(d, params));
            if !self.cx.is_class(t) {
                continue;
            }
            let bases = self.cx.self_and_bases(t);
            let Some(k) = bases.iter().position(|&b| b == ty) else {
                continue;
            };
            let between = (bases[1..k].iter())
                .filter_map(|&b| match self.cx.kind(b) {
                    TyKind::Adt(bd, _) => Some(bd),
                    _ => None,
                })
                .collect();
            found.push((d, between));
        }
        // The nearest only: a class's test also takes its subclasses.
        let all: Vec<DefId> = found.iter().map(|f| f.0).collect();
        (found.into_iter())
            .filter(|(_, between)| !between.iter().any(|b| all.contains(b)))
            .map(|(d, _)| d)
            .collect()
    }

    /// `own`, or else whether the `any` at `p` holds an instance of one of the classes `subs`, or
    /// an object of one of the instantiations `insts` (any_subclass.rs `held_instances`).
    fn or_subclass_instance(
        &mut self,
        p: &Place,
        from: TyId,
        own: Operand,
        (subs, insts): (&[DefId], &[TyId]),
    ) -> Operand {
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let r = Place::local(self.temp(Ty::Bool));
        self.assign(r.clone(), Rvalue::Use(own.clone()));
        let (test_bb, join) = (self.new_block(), self.new_block());
        let tag = self.any_tag_of(desc);
        let obj = cint(TAG_OBJECT as i128, Ty::U64);
        let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, obj));
        let not_own = self.rvalue_temp(Ty::Bool, Rvalue::Unary(crate::vir::UnOp::Not, own));
        let look = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, is_obj, not_own));
        self.branch(look, test_bb, join);
        self.switch_to(test_bb);
        for &s in subs {
            let t = self.instance_test(p, from, s);
            let cur = Operand::Copy(r.clone());
            self.assign(r.clone(), Rvalue::Binary(BinOp::BitOr, cur, t));
        }
        if !insts.is_empty() {
            let t = self.instance_of_any(p, from, insts);
            let cur = Operand::Copy(r.clone());
            self.assign(r.clone(), Rvalue::Binary(BinOp::BitOr, cur, t));
        }
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(r)
    }

    /// The `ty` the `any` at `p` holds, which `any_holds_own` found it does: taken out of it.
    pub(super) fn any_take_own(&mut self, p: &Place, ty: TyId) -> Operand {
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        if self.cx.is_class(ty) || self.cx.boxed(ty) {
            data
        } else {
            self.dyn_box_take(data, ty)
        }
    }
}
