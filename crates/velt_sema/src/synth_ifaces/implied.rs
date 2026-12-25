//! A type parameter that meets a narrower bound by its own (#6910): `T extends { id: number; n:
//! string }`, or `T extends User`, given for a parameter that `extends { id: number }`.
//!
//! Both bounds are interfaces of fields ([`Ctx::object_bound`], a field-only interface), and the
//! generic code asked reads them through its own. So whatever type stands for `T` needs an
//! implementation of the narrower one, though only the wider one was ever asked of it. Which
//! types these are is known once every body is checked: each that implements the wider bound
//! then gets one of the narrower ([`Ctx::make_implied`]), made of the wider one's getters and
//! setters, so it reads and writes the same fields and there is always one.

use crate::ctx::Ctx;
use crate::defs::{Bound, FieldInfo};
use crate::hir::{DefId, ImplDef, TyId, TyKind};
use crate::iface_writes::SetterSrc;

/// Every type that implements interface `from` implements `to`, whose arguments are over
/// `from`'s type parameters.
#[derive(Clone)]
pub(crate) struct Implied {
    from: DefId,
    to: Bound,
    /// How many of the program's implementations it was applied to.
    seen: usize,
}

impl Ctx<'_> {
    /// Does a type parameter with the bounds `declared` meet `b`, as one of them has each of
    /// `b`'s fields, of a type that is the same value ([`Self::field_gives`])? Noted for
    /// [`Self::make_implied`].
    pub(crate) fn bounds_imply(&mut self, declared: &[Bound], b: &Bound) -> bool {
        if !self.field_only.contains_key(&b.iface) && !self.is_object_bound(b.iface) {
            return false;
        }
        let want = self.bound_fields(b);
        for own in declared {
            let have = self.bound_fields(own);
            let has = |cx: &mut Self, f: &(String, TyId)| {
                (have.iter()).any(|(n, t)| *n == f.0 && cx.field_gives(*t, f.1))
            };
            if want.is_empty() || !want.iter().all(|f| has(self, f)) {
                continue;
            }
            if let Some(to) = self.over_params_of(own, b) {
                self.note_implied(own.iface, to);
                return true;
            }
        }
        false
    }

    /// Is a field of type `have` a `want` as it is: of the same type, an array for a read-only
    /// one, or a function that throws what `want` says once both are written with what either
    /// takes (`throws::fn_types`; the program is checked again with that)?
    fn field_gives(&mut self, have: TyId, want: TyId) -> bool {
        if self.same_result(have, want) {
            return true;
        }
        let differ = self.fn_throws_differ(have, want).is_some();
        differ && self.fn_throws_differ(want, have).is_some() && self.fn_sites.again()
    }

    /// The names and types of the fields `b` asks for.
    fn bound_fields(&mut self, b: &Bound) -> Vec<(String, TyId)> {
        let fields: Vec<FieldInfo> = self.iface(b.iface).map_or(vec![], |i| i.fields.clone());
        (fields.into_iter())
            .map(|f| (f.name, self.subst(f.ty, &b.args)))
            .collect()
    }

    /// `b` with its arguments over the type parameters of `own`'s interface instead of those in
    /// scope, which `own`'s arguments name. `None` when they don't name all it needs.
    fn over_params_of(&mut self, own: &Bound, b: &Bound) -> Option<Bound> {
        let mut named: Vec<(u32, TyId)> = vec![];
        for (j, &a) in own.args.iter().enumerate() {
            if let TyKind::Param(n) = *self.ty.kind(a) {
                named.push((n, self.ty.param(j as u32)));
            }
        }
        let mut needs = vec![];
        for &a in &b.args {
            crate::types::collect_params(&self.ty, a, &mut needs);
        }
        let of = |n: u32| named.iter().find(|(m, _)| *m == n).map(|(_, t)| *t);
        if !needs.iter().all(|&n| of(n).is_some()) {
            return None;
        }
        let args = (b.args.iter())
            .map(|&a| {
                self.ty.map(a, &mut |k| match k {
                    TyKind::Param(n) => of(*n),
                    _ => None,
                })
            })
            .collect();
        Some(Bound {
            iface: b.iface,
            args,
        })
    }

    fn note_implied(&mut self, from: DefId, to: Bound) {
        let known = |i: &Implied| i.from == from && i.to == to;
        if from != to.iface && !self.synth_ifaces.implied.iter().any(known) {
            self.synth_ifaces
                .implied
                .push(Implied { from, to, seen: 0 });
        }
    }

    /// Gives every type that implements the wider bound of a pair [`Self::bounds_imply`] noted an
    /// implementation of the narrower one.
    pub(crate) fn make_implied(&mut self) {
        if self.synth_ifaces.implied.is_empty() {
            return;
        }
        loop {
            let (rules, impls) = (self.synth_ifaces.implied.len(), self.impls.len());
            for r in 0..rules {
                let Implied { from, to, seen } = self.synth_ifaces.implied[r].clone();
                self.synth_ifaces.implied[r].seen = impls;
                for i in seen..impls {
                    if self.impls[i].iface == from {
                        self.implied_impl(i as u32, &to);
                    }
                }
            }
            if self.impls.len() == impls {
                return;
            }
        }
    }

    /// The implementation of `to` for the type of implementation `index`, made of its slots.
    fn implied_impl(&mut self, index: u32, to: &Bound) {
        let imp = self.impls[index as usize].clone();
        let args: Vec<TyId> = (to.args.iter())
            .map(|&a| self.subst(a, &imp.iface_args))
            .collect();
        let own = self.own_impl(imp.ty, to.iface);
        if own.is_some_and(|(_, have, t)| have == args && t == imp.ty) {
            return;
        }
        let part = [(imp.iface, index)];
        let fields = self.iface(to.iface).map_or(vec![], |i| i.fields.clone());
        let slot = |cx: &Self, f: &FieldInfo| cx.part_slot(&part, &f.name, true);
        let methods: Option<Vec<DefId>> = fields.iter().map(|f| slot(self, f)).collect();
        let Some(methods) = methods else { return };
        // A read-only array can't be written into the wider bound's array.
        let own = self.iface(imp.iface).map_or(vec![], |i| i.fields.clone());
        let have = |f: &FieldInfo| own.iter().find(|o| o.name == f.name).map(|o| o.ty);
        let same = (fields.iter()).all(|f| {
            let t = have(f).map(|t| self.subst(t, &imp.iface_args));
            let want = self.subst(f.ty, &args);
            t.is_some_and(|t| self.same_ty(t, want))
        });
        let setters: Option<Vec<SetterSrc>> = (fields.iter().filter(|_| same))
            .map(|f| self.part_setter(&part, &f.name))
            .collect();
        let setters = setters.filter(|_| same);
        self.impls.push(ImplDef {
            ty: imp.ty,
            generics: imp.generics,
            iface: to.iface,
            iface_args: args,
            methods,
        });
        let made = (self.impls.len() - 1) as u32;
        match setters {
            Some(setters) => self.note_setters(made, setters),
            None => self.no_setters_after_write(made),
        }
        self.groups = None;
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Implied { from, to, seen }
}
