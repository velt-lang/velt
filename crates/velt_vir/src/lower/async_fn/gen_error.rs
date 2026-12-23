//! A generator of any error type as one that throws `any` (velt_sema `dynamic_generator.rs`,
//! #5864): in a program that casts an `any` to a generator type, a `Generator<T, E>` the `any`
//! holds is taken for a `Generator<T, any>` as it is. Its value is at the same place of its state
//! whatever `E` is ([`Cx::gen_slot_error`]), and what else depends on `E` is the generator's own,
//! reached through its table: there such a program has one entry more, [`TABLE_ERROR`], which gives
//! the error the generator threw as an `any`. A consumer that takes `any` errors asks it, on the way
//! of an error only.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::generator::GenRef;
use crate::lower::operand::proj;
use crate::lower::{unit, Cx, FnLower, ScopeKind};
use crate::vir::{self, Operand, Place, Proj, Terminator, Ty};

/// Byte offset of the entry in a generator's table: `(state, out)`, [`Work::GenError`].
///
/// [`Work::GenError`]: crate::lower::Work::GenError
pub(super) const TABLE_ERROR: i128 = 48;

impl Cx<'_> {
    /// Does the program take a generator out of an `any` as one that throws `any`?
    pub(in crate::lower) fn casts_generators(&self) -> bool {
        self.hir.any_fn_views.iter().any(|d| {
            let hir::Def::Fn(f) = self.hir.def(*d) else {
                return false;
            };
            match self.hir.types.kind(f.ret) {
                TyKind::Adt(d, a) => a.len() >= 2 && self.is_generator(*d) && self.is_dynamic(a[1]),
                _ => false,
            }
        })
    }
}

impl FnLower<'_, '_> {
    /// The error `e` the generator `gr` of type `Generator<T, e>` threw, where another error type
    /// may be the generator's own (module docs): from its table. `None`: it is in the state.
    pub(super) fn gen_error_as_any(&mut self, gr: &GenRef, e: TyId) -> Option<Operand> {
        let GenRef::Boxed { obj, .. } = gr else {
            return None;
        };
        if !self.cx.is_dynamic(e) || !self.cx.casts_generators() {
            return None;
        }
        let f = self.gen_table_entry(obj.clone(), TABLE_ERROR);
        let state = self.gen_state(gr);
        let vt = self.cx.ty(e);
        let out = Place::local(self.temp(vt));
        let at = self.addr(out.clone());
        self.call_entry(f, vec![state, at], vec![Ty::Ptr; 2], Ty::Unit);
        Some(Operand::Copy(out))
    }

    /// [`Work::GenError`]: `f$error(state, out)`.
    ///
    /// [`Work::GenError`]: crate::lower::Work::GenError
    pub(in crate::lower) fn build_gen_error(
        cx: &mut Cx<'_>,
        def: DefId,
        targs: &[TyId],
    ) -> vir::Function {
        let f = cx.fn_def(def);
        let name = f.name.clone();
        let (t, e) = cx.gen_args(f, targs);
        let e = cx
            .error_ty(Some(e))
            .unwrap_or_else(|| crate::lower::ice("the error of a generator that throws nothing"));
        let any = cx.any_ty();
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        let out = lw.new_local(Ty::Ptr, Some("out".into()));
        lw.push_scope(ScopeKind::Block);
        let err = lw.gen_error_slot(Operand::Copy(Place::local(state)), (t, e));
        let et = lw.cx.ty(e);
        let err = lw.copy_to_temp(Operand::Copy(err), et);
        let v = lw.widen_error(Operand::Copy(Place::local(err)), e, any);
        let avt = lw.cx.ty(any);
        lw.store(proj(&Place::local(out), Proj::Deref(avt)), v);
        lw.pop_scope();
        lw.terminate(Terminator::Return(unit()));
        let sym = format!("{}$error", lw.cx.instance_symbol(&name, targs));
        lw.finish(sym, vec![Ty::Ptr; 2], Ty::Unit)
    }

    /// Where the error a `Generator<t, e>` threw is in its `state`.
    pub(super) fn gen_error_slot(&mut self, state: Operand, (t, e): (TyId, TyId)) -> Place {
        let rty = self.cx.intern(TyKind::Result(t, e));
        let rv = self.cx.ty(rty);
        let sp = self.operand_place(state, Ty::Ptr);
        let ev = self.cx.view(rty, 1);
        proj(
            &proj(&proj(&sp, Proj::Deref(rv)), Proj::Cast(ev)),
            Proj::Field(1),
        )
    }
}
