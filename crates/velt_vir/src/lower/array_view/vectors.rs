//! `T.load`, `T.loadPartial`, `v.store` and `v.storePartial` of SIMD in a loop, of an array that may be a
//! view (#7696).
//!
//! std's functions ask for the view themselves, in a call. That call may write memory, so the loop around
//! it read the array's header anew for every vector. Here the access of a plain array is lowered in
//! place, and std's function is called for a view alone, behind a test view_unswitch knows: its copy of
//! the loop has no such call. What a plain array refuses is std's call too, with its words and place.

use velt_sema::hir::{self, TyId};

use crate::lower::operand::proj;
use crate::lower::{unit, FnLower, ScopeKind};
use crate::simd::SimdCall;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// An access [`FnLower::vector_access`] lowers.
pub(in crate::lower) struct VectorAccess {
    /// `velt_simd_f32x4`
    lanes: String,
    store: bool,
    partial: bool,
    array: TyId,
}

impl FnLower<'_, '_> {
    /// Is the call of the function `name` with `args` such an access?
    pub(in crate::lower) fn vector_access_of(
        &mut self,
        name: &str,
        args: &[hir::Expr],
    ) -> Option<VectorAccess> {
        let (class, method) = name
            .strip_prefix("std/simd/")?
            .split_once("::")?
            .1
            .split_once('.')?;
        let (store, partial) = match method {
            "load" => (false, false),
            "loadPartial" => (false, true),
            "store" => (true, false),
            "storePartial" => (true, true),
            _ => return None,
        };
        let lanes = format!("velt_simd_{class}");
        let whole = if store { "store" } else { "load" };
        let known = |op: String| matches!(SimdCall::of_symbol(&op), Some(SimdCall::Vector(..)));
        let known = known(format!("{lanes}_fits"))
            && known(format!("{lanes}_{whole}"))
            && (!partial || known(format!("{lanes}_{whole}_partial")));
        let in_loop = |s: &crate::lower::state::Scope| matches!(s.kind, ScopeKind::Loop { .. });
        if !self.user_body || self.dead() || !known || !self.scopes.iter().any(in_loop) {
            return None;
        }
        let array = self.sub(args.get(usize::from(store))?.ty);
        self.cx.array_view(array).then_some(VectorAccess {
            lanes,
            store,
            partial,
            array,
        })
    }

    /// The access `a` with the operands `argv` of std's function, which `call` calls.
    pub(in crate::lower) fn vector_access(
        &mut self,
        a: &VectorAccess,
        argv: &[Operand],
        mut call: impl FnMut(&mut Self) -> Operand,
    ) -> Operand {
        let n = usize::from(a.store);
        let bx = self.operand_place(argv[n].clone(), Ty::Ptr);
        let payload = self.cx.payload_ty(a.array);
        let hdr = proj(&bx, Proj::Deref(payload));
        let own = self.addr(hdr.clone());
        let at = self.rvalue_temp(Ty::U64, Rvalue::Use(argv[n + 1].clone()));
        let out = (!a.store).then(|| Place::local(self.temp(Ty::V128)));
        let join = self.new_block();
        let access = |lw: &mut Self, op: &str, count: Option<Operand>| {
            let mut params = vec![Ty::Ptr, Ty::U64];
            let mut args = vec![own.clone(), at.clone()];
            if a.store {
                params.insert(0, Ty::V128);
                args.insert(0, argv[0].clone());
            }
            if let Some(c) = count {
                params.push(Ty::U64);
                args.push(c);
            }
            let ret = if a.store { Ty::Unit } else { Ty::V128 };
            let id = (lw.cx).extern_sym(&format!("{}_{op}", a.lanes), params, ret, false);
            lw.call(vir::Callee::Extern(id), args, out.clone(), false);
            lw.goto(join);
        };
        let whole = if a.store { "store" } else { "load" };
        // A view's own header is empty: an array the vector fits in is plain.
        let fits = self.temp(Ty::Bool);
        let id = (self.cx).extern_sym(
            &format!("{}_fits", a.lanes),
            vec![Ty::Ptr, Ty::U64],
            Ty::Bool,
            false,
        );
        let args = vec![own.clone(), at.clone()];
        self.call(
            vir::Callee::Extern(id),
            args,
            Some(Place::local(fits)),
            false,
        );
        let (inside, outside) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(fits)), inside, outside);
        self.switch_to(inside);
        access(self, whole, None);

        self.switch_to(outside);
        let is = self.view_tagged(&hdr);
        let (view, plain) = (self.new_block(), self.new_block());
        self.branch(is, view, plain);
        self.switch_to(view);
        let v = call(self);
        if !self.dead() {
            if let Some(out) = &out {
                self.assign(out.clone(), Rvalue::Use(v));
            }
            self.goto(join);
        }

        self.switch_to(plain);
        if a.partial {
            let len = Operand::Copy(proj(&hdr, Proj::Field(1)));
            let len = self.rvalue_temp(Ty::U64, Rvalue::Use(len));
            let past = Rvalue::Binary(BinOp::Gt, at.clone(), len.clone());
            let past = self.rvalue_temp(Ty::Bool, past);
            let (refused, some) = (self.new_block(), self.new_block());
            self.branch(past, refused, some);
            self.switch_to(some);
            let count = Rvalue::Binary(BinOp::Sub, len, at.clone());
            let count = self.rvalue_temp(Ty::U64, count);
            access(self, &format!("{whole}_partial"), Some(count));
            self.switch_to(refused);
        }
        call(self);
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(join);
        out.map_or_else(unit, Operand::Copy)
    }
}
