//! `===`, `Object.is`, `includes` and `Map` / `Set` keys (`Intrinsic::Same`, `SameValue`,
//! `IncludesEq`, `KeyEq`) in a generic function instantiated at an overload set's type (sema's
//! `typeof_generic.rs`: an object of one field `#0`, `#1`, … per call signature, made from the
//! function at each conversion). Sema refuses the comparison where it sees the set's type
//! (`overload_sets.rs`); in a generic body it sees a type parameter, so the instantiation is
//! refused here: the set objects would compare where JavaScript compares the function.

use velt_common::{Diagnostic, Span};
use velt_sema::hir::{self, TyId, TyKind};

use super::any_cast_lacks::same_error;
use super::any_member::{SLOT_APPLY, ST_UNSUPPORTED};
use super::FnLower;
use crate::vir::{self, Operand, Place, Terminator, Ty};

impl FnLower<'_, '_> {
    /// An identity comparison of operands of type `ty` as written at `span`: an instance
    /// error when `ty` is a type parameter's and this instantiation makes it a set.
    pub(super) fn check_set_identity(&mut self, ty: TyId, span: Span) {
        let at = self.sub(ty);
        if at == ty || !self.cx.holds_set(at, 2) {
            return;
        }
        let shown = self.any_target_name(at);
        let d = Diagnostic::error(format!("cannot compare a `{shown}` by identity"), span);
        let d = self.at_instance(d, &shown, span)
            .with_note("at this instantiation the values are of a type of several call signatures, an object Velt makes from the function, not the function itself, so comparing them would differ from JavaScript");
        // One error per call that made the instance: std's generic code may compare at several
        // places (`includes` of a `T`), each with the same labels.
        let site = |o: &Diagnostic| o.labels.get(1).map(|l| l.span);
        let seen = (self.cx.instance_errors.iter())
            .any(|o| o.message == d.message && d.labels.len() > 1 && site(o) == site(&d));
        if !seen && !same_error(&self.cx.instance_errors, &d) {
            self.cx.instance_errors.push(d);
        }
    }
}

impl FnLower<'_, '_> {
    /// Is `ty` an overload set whose function the program never holds as `any`
    /// (`Boxing::set_fns`)?
    /// Its field for it is then zero-sized (`Cx::adt_field_tys`) and a literal leaves its value
    /// out, so a set costs what its signatures' functions do.
    pub(super) fn unread_set_fn(&mut self, ty: TyId) -> bool {
        self.cx.unread_set_fn(ty)
    }

    /// The function (an `any`) of the overload set `base`, of type `t`, read: a share of it.
    pub(super) fn set_fn_read(&mut self, base: &hir::Expr, t: TyId) -> Operand {
        let v = self.expr(base);
        let any = self.cx.any_ty();
        if self.dead() {
            let vt = self.cx.ty(any);
            return self.zero_value(vt);
        }
        let p = self.place_of(v, t);
        let f = self.set_fn_share(&p, t);
        self.own_value(f, any)
    }

    /// The `any` value `undefined`.
    pub(super) fn undefined_any(&mut self) -> Operand {
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let out = Place::local(self.temp(vt));
        self.any_nothing_into(hir::Nothing::Undefined, &out);
        Operand::Copy(out)
    }

    /// The owned overload set `v` of type `t` held as an `any`: the function it was made from,
    /// its last field, so a call through `any` calls that function and a cast finds it.
    pub(super) fn set_as_any(&mut self, v: Operand, t: TyId) -> Operand {
        let p = self.place_of(v, t);
        let f = self.set_fn_share(&p, t);
        let any = self.cx.any_ty();
        let f = self.own_value(f, any);
        self.drop_glue(p, t);
        f
    }

    /// A share of the function (an `any`) the overload set at `p` of type `t` was made from.
    fn set_fn_share(&mut self, p: &Place, t: TyId) -> Operand {
        self.cx.note_set_fn(t);
        let any = self.cx.any_ty();
        // Lowered again with the function kept, as this has just noted it is read.
        if self.unread_set_fn(t) {
            return self.undefined_any();
        }
        let last = self.cx.adt_field_tys(t).len() - 1;
        let f = self.field_place(p, t, last as u32);
        self.share_value(Operand::Copy(f), any)
    }

    /// In a call slot of an `any`'s table: the call of the overload set at `p` (of type `t`), its
    /// function's own apply slot run on a share that keeps it alive. The slot owns the arguments
    /// and writes `*out`. A value of another type, not a function's either, is `unsupported`.
    pub(super) fn set_apply(
        &mut self,
        p: &Place,
        t: TyId,
        (argv, argc): (vir::Local, vir::Local),
        out: &Place,
    ) {
        if !self.cx.is_overload_set(t) {
            self.any_drop_args(argv, 0, argc);
            return self.ret_status(ST_UNSUPPORTED);
        }
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let f = self.set_fn_share(p, t);
        let held = Place::local(self.copy_to_temp(f, vt));
        let (data, desc) = self.any_parts(Operand::Copy(held.clone()), any);
        let mut args = vec![data];
        args.extend([argv, argc].map(|l| Operand::Copy(Place::local(l))));
        args.push(self.addr(out.clone()));
        let params = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(desc, SLOT_APPLY, args, params);
        self.drop_glue(held, any);
        self.terminate(Terminator::Return(st));
    }
}

impl super::Cx<'_> {
    /// Does a value of `t` compare as a set when compared by identity: `t` is one, or an option
    /// or a union with one among its payloads or members (`T | null`, `T | string` at a set), as
    /// sema's `holds_set` asks of a written type. `depth`: options and unions looked through.
    ///
    /// In an instance shared by shape, a placeholder's answer is its representative's
    /// (`ph_rep`, shape/key.rs). That is every member's answer: a type that holds a set is
    /// never shared (`shape_key`), so no member of a shape holds one.
    pub(super) fn holds_set(&mut self, t: TyId, depth: u32) -> bool {
        let t = self.ph_rep(t);
        if self.is_ph(t) {
            return false;
        }
        if self.is_overload_set(t) {
            return true;
        }
        if depth == 0 {
            return false;
        }
        if let TyKind::Option(p, _) = self.kind(t) {
            return self.holds_set(p, depth - 1);
        }
        let members = self.set_union_members(t);
        members.into_iter().any(|m| self.holds_set(m, depth - 1))
    }

    /// The members of union `t` at its type arguments (none for another type).
    fn set_union_members(&mut self, t: TyId) -> Vec<TyId> {
        if !self.is_union(t) {
            return vec![];
        }
        let TyKind::Adt(d, args) = self.kind(t) else {
            return vec![];
        };
        let payloads: Vec<TyId> = (self.enum_def(d).variants.iter())
            .flat_map(|v| v.payload.clone())
            .collect();
        payloads.into_iter().map(|p| self.subst(p, &args)).collect()
    }

    /// Is field `index` of `t` an overload set's function?
    pub(super) fn is_set_fn(&self, t: TyId, index: u32) -> bool {
        let TyKind::Adt(d, _) = self.raw_kind(t) else {
            return false;
        };
        let fields = match self.hir.def(*d) {
            hir::Def::Adt(a) => a.fields.len(),
            _ => 0,
        };
        index as usize + 1 == fields && self.is_overload_set(t)
    }

    /// [`FnLower::unread_set_fn`].
    fn unread_set_fn(&self, t: TyId) -> bool {
        self.is_overload_set(t) && !self.boxing.set_fns.contains(&self.ph_rep(t))
    }

    /// The field types `tys` of `t` with that of a set's unread function zero-sized.
    pub(super) fn drop_unread_set_fn(&mut self, t: TyId, tys: &mut [TyId]) {
        if self.unread_set_fn(t) {
            let last = tys.last_mut().expect("ICE: an overload set without fields");
            *last = self.intern(TyKind::Unit);
        }
    }

    /// Is `t` an overload set's object type: anonymous, with fields `#0`, `#1`, … and
    /// `#fn` last (sema's `typeof_generic.rs`)?
    pub(super) fn is_overload_set(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.raw_kind(t) else {
            return false;
        };
        let hir::Def::Adt(a) = self.hir.def(*d) else {
            return false;
        };
        a.kind == hir::AdtKind::Anon
            && a.fields.len() > 1
            && a.fields.last().is_some_and(|f| f.name == "#fn")
            && a.fields[0].name == "#0"
    }
}
