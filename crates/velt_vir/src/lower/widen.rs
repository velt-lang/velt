//! Error values change type on their way to a handler: a callee's (or a `throw`'s) error type is
//! one member, or a subset, of the union the handler (a `catch` variable, the function's own
//! error type) holds (hir_encodings.md "Errors"). Widening is a move: tag the value with its
//! member's variant, re-tag a narrower union member by member, upcast a class (a no-op), or box
//! a value into `any`.
//! Unions built by substituting into generic unions may nest; members are found recursively.

use velt_sema::hir::{TyId, TyKind};

use super::operand::proj;
use super::{cint, ice, unit, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Convert the owned error value `v` of concrete type `from` into type `to`; the result is
    /// owned by the caller (not registered as a temporary).
    pub(super) fn widen_error(&mut self, v: Operand, from: TyId, to: TyId) -> Operand {
        if from == to || self.dead() {
            return v;
        }
        // Into `E | null`: `null` stays `null`, a value is widened into the payload.
        if let TyKind::Option(payload, _) = self.cx.kind(to) {
            return self.widen_into_option(v, from, to, payload);
        }
        if self.cx.is_union(to) {
            let k = self
                .member_variant(to, from)
                .or_else(|| self.dynamic_member(to).filter(|_| !self.cx.is_union(from)));
            if let Some(k) = k {
                let payload_ty = self.cx.variant_tys(to, k)[0];
                let p = self.widen_error(v, from, payload_ty);
                return self.union_value(to, k, p, payload_ty);
            }
        }
        if self.cx.is_union(from) {
            return self.retag(v, from, to);
        }
        if self.cx.is_class(from) && self.cx.is_class(to) {
            return v;
        }
        // `any` and `unknown` are one value (a function's error through `any` reaching an
        // `unknown`, any_threw.rs).
        if self.cx.is_dynamic(to) && self.cx.is_dynamic(from) {
            return v;
        }
        // Into `any` (or `unknown`): boxed through the implementation every type has, as a
        // conversion to `any` is (`throw(e: any)` of a generator, a `try` that throws an
        // `AppErr` and an `any`).
        if self.cx.is_dynamic(to) && !self.cx.is_dynamic(from) {
            if let Some(i) = self.cx.hir.any_impl {
                // Owned by the caller: not a temporary of the statement. An error sema would
                // unpack on its way into `any` (the `LoadError | null` of a promise one
                // `reject(null)` also rejects) is its payload or its `null`, as an `any` assigned
                // from it is: boxed as the option, `instanceof` and `catch` saw no class.
                let w = match self.any_unpacks(from) {
                    true => self.any_unpack(v, from, to),
                    false => self.value_to_dyn(v, from, to, i),
                };
                if let Operand::Copy(p) = &w {
                    self.take_temp(p);
                }
                return w;
            }
        }
        ice(format_args!(
            "cannot convert error `{}` to `{}`",
            self.cx.type_name(from),
            self.cx.type_name(to)
        ))
    }

    /// The variant of union `u` that can hold an error of type `m`: `m` itself, a union member
    /// containing it, or a base class of it.
    pub(super) fn member_variant(&mut self, u: TyId, m: TyId) -> Option<u32> {
        let n = self.union_len(u);
        let members: Vec<TyId> = (0..n).map(|k| self.cx.variant_tys(u, k)[0]).collect();
        if let Some(k) = members.iter().position(|&p| p == m) {
            return Some(k as u32);
        }
        if let Some(k) = members
            .iter()
            .position(|&p| self.cx.is_union(p) && self.member_variant(p, m).is_some())
        {
            return Some(k as u32);
        }
        if self.cx.is_union(m) {
            return None;
        }
        let bases = self.cx.bases_of(m);
        members
            .iter()
            .position(|p| bases.contains(p))
            .map(|k| k as u32)
    }

    /// The variant of union `u` that holds `any` / `unknown`, if one does.
    pub(super) fn dynamic_member(&mut self, u: TyId) -> Option<u32> {
        let n = self.union_len(u);
        (0..n).find(|&k| {
            let p = self.cx.variant_tys(u, k)[0];
            self.cx.is_dynamic(p)
        })
    }

    pub(super) fn union_len(&mut self, u: TyId) -> u32 {
        match self.cx.kind(u) {
            TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len() as u32,
            _ => ice("union length of a non-union"),
        }
    }

    /// Union value of type `u` in variant `k` holding `payload` (of type `payload_ty`).
    pub(super) fn union_value(
        &mut self,
        u: TyId,
        k: u32,
        payload: Operand,
        payload_ty: TyId,
    ) -> Operand {
        let base = self.cx.ty(u);
        let view = self.cx.view(u, k);
        let t = self.temp(base);
        let vp = proj(&Place::local(t), Proj::Cast(view));
        self.assign(
            proj(&vp, Proj::Field(0)),
            Rvalue::Use(cint(k as i128, Ty::U32)),
        );
        if self.cx.ty(payload_ty) != Ty::Unit {
            self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(payload));
        }
        Operand::Copy(Place::local(t))
    }

    /// Convert a union error member by member (`from` narrower than or nested in `to`).
    fn retag(&mut self, v: Operand, from: TyId, to: TyId) -> Operand {
        let vt = self.cx.ty(from);
        let src = self.copy_to_temp(v, vt);
        let dt = self.cx.ty(to);
        let dst = self.temp(dt);
        let join = self.new_block();
        self.for_each_member(&Place::local(src), from, |lw, payload, m| {
            let w = lw.widen_error(payload, m, to);
            lw.assign(Place::local(dst), Rvalue::Use(w));
            lw.goto(join);
        });
        self.switch_to(join);
        Operand::Copy(Place::local(dst))
    }

    /// Branch on the tag of the union value at `p` (of concrete type `u`) and run `each` with
    /// the payload and its type in every member's block (members that cannot hold a value,
    /// such as `never`, get an unreachable block). Leaves the builder in an unreachable block.
    pub(super) fn for_each_member(
        &mut self,
        p: &Place,
        u: TyId,
        mut each: impl FnMut(&mut Self, Operand, TyId),
    ) {
        let n = self.union_len(u);
        let tag = self.rvalue_temp(Ty::U32, Rvalue::Use(Operand::Copy(proj(p, Proj::Field(0)))));
        for k in 0..n {
            let m = self.cx.variant_tys(u, k)[0];
            let (this, next) = (self.new_block(), self.new_block());
            let is_k = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, tag.clone(), cint(k as i128, Ty::U32)),
            );
            self.branch(is_k, this, next);
            self.switch_to(this);
            if self.cx.is_never(m) {
                self.terminate(crate::vir::Terminator::Unreachable);
            } else {
                let payload = match self.cx.ty(m) {
                    Ty::Unit => unit(),
                    _ => {
                        let view = self.cx.view(u, k);
                        Operand::Copy(proj(&proj(p, Proj::Cast(view)), Proj::Field(1)))
                    }
                };
                each(self, payload, m);
            }
            self.switch_to(next);
        }
        self.terminate(crate::vir::Terminator::Unreachable);
    }
}

impl FnLower<'_, '_> {
    /// The `null` (`nothing` is `Null`) or `undefined` of option type `to`: its own nothing, or
    /// (`T | null | undefined`, an option of a `T | null`) its payload's.
    fn nothing_into(&mut self, to: TyId, nothing: velt_sema::hir::Nothing) -> Operand {
        match self.cx.kind(to) {
            TyKind::Option(mid, own)
                if own != nothing && matches!(self.cx.kind(mid), TyKind::Option(..)) =>
            {
                let inner = self.nothing_into(mid, nothing);
                self.some_of(to, inner)
            }
            _ => self.none_value(to),
        }
    }

    /// [`FnLower::widen_error`] into the option type `to` (payload `tb`): an option `from` is
    /// branched on (its `null` is `to`'s), any other value is widened into the payload.
    fn widen_into_option(&mut self, v: Operand, from: TyId, to: TyId, tb: TyId) -> Operand {
        let TyKind::Option(fa, nothing) = self.cx.kind(from) else {
            let w = self.widen_error(v, from, tb);
            return self.some_of(to, w);
        };
        let (ft, tt) = (self.cx.ty(from), self.cx.ty(to));
        let src = self.copy_to_temp(v, ft);
        let dst = self.temp(tt);
        let is_some = self.option_is_some(&Place::local(src), from);
        let (some, none, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_some, some, none);
        self.switch_to(some);
        if self.cx.is_never(fa) {
            self.terminate(crate::vir::Terminator::Unreachable);
        } else {
            let p = self.some_payload(&Place::local(src), from);
            let w = self.widen_error(Operand::Copy(p), fa, tb);
            let w = self.some_of(to, w);
            self.assign(Place::local(dst), Rvalue::Use(w));
            self.goto(join);
        }
        self.switch_to(none);
        let n = self.nothing_into(to, nothing);
        self.assign(Place::local(dst), Rvalue::Use(n));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(Place::local(dst))
    }
}

impl FnLower<'_, '_> {
    /// The `any` error `v` of calls through `any`, leaving for error type `to`, which does not
    /// hold `any` (velt_sema `any_call_report`): a value of a type `to` holds (a callee's own
    /// error, in a union with the `any`) as that member of `to`; any other value is reported as
    /// uncaught here, as in a program whose calls through `any` throw nothing.
    pub(super) fn any_error_into(&mut self, v: Operand, to: TyId) -> Operand {
        let any = self.cx.any_ty();
        let mut classes = vec![];
        self.error_classes(to, &mut classes);
        // Any value may be thrown (`throw "text"`): as the member of its type.
        let mut values = vec![];
        if self.cx.hir.proxy_field_errors || self.cx.hir.any_calls_throw {
            self.error_values(to, &mut values);
        }
        // One of an enum's members or a literal's text before any number or string.
        values.sort_by_key(|&t| !self.one_of_few(t));
        if classes.is_empty() && values.is_empty() {
            self.uncaught_error(v, any);
            return unit();
        }
        let vt = self.cx.ty(any);
        let src = self.copy_to_temp(v, vt);
        let dst = {
            let dt = self.cx.ty(to);
            self.temp(dt)
        };
        let join = self.new_block();
        for c in classes {
            let TyKind::Adt(d, _) = self.cx.kind(c) else {
                continue;
            };
            let hit = self.instance_test(&Place::local(src), any, d);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(hit, yes, no);
            self.switch_to(yes);
            let obj = self.downcast_value(Operand::Copy(Place::local(src)), (any, c), true, false);
            let w = self.widen_error(obj, c, to);
            self.assign(Place::local(dst), Rvalue::Use(w));
            self.goto(join);
            self.switch_to(no);
        }
        for t in values {
            let hit = self.any_holds_error(&Place::local(src), any, t);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(hit, yes, no);
            self.switch_to(yes);
            let v = self.any_unbox(&Place::local(src), any, t);
            let w = self.widen_error(v, t, to);
            self.assign(Place::local(dst), Rvalue::Use(w));
            self.goto(join);
            self.switch_to(no);
        }
        self.uncaught_error(Operand::Copy(Place::local(src)), any);
        self.switch_to(join);
        Operand::Copy(Place::local(dst))
    }

    /// Is `t` an enum or a literal type, whose values are some of the strings or numbers?
    fn one_of_few(&self, t: TyId) -> bool {
        matches!(self.cx.kind(t), TyKind::Literal(_)) || self.any_unboxes_enum(t).is_some()
    }

    /// The members of error type `t` (itself, or its union's) that are no class without type
    /// arguments and that an `any` can be told to hold (`any_holds_error`; velt_sema
    /// `any_error_sorted` has the same list): strings, numbers, booleans, a literal string, an
    /// enum's members, and an instance of a generic class.
    fn error_values(&mut self, t: TyId, out: &mut Vec<TyId>) {
        if self.cx.is_union(t) {
            for k in 0..self.union_len(t) {
                let m = self.cx.variant_tys(t, k)[0];
                self.error_values(m, out);
            }
            return;
        }
        let value = match self.cx.kind(t) {
            TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) => true,
            TyKind::Literal(velt_sema::hir::LitValue::Str(_)) => true,
            TyKind::Adt(_, args) if self.cx.is_class(t) => !args.is_empty(),
            _ => self.any_unboxes_enum(t).is_some(),
        };
        if value {
            out.push(t);
        }
    }

    /// The classes without type arguments error type `t` holds: itself, or its union's members.
    fn error_classes(&mut self, t: TyId, out: &mut Vec<TyId>) {
        if self.cx.is_union(t) {
            for k in 0..self.union_len(t) {
                let m = self.cx.variant_tys(t, k)[0];
                self.error_classes(m, out);
            }
        } else if self.cx.is_class(t)
            && matches!(self.cx.kind(t), TyKind::Adt(_, args) if args.is_empty())
        {
            out.push(t);
        }
    }
}
