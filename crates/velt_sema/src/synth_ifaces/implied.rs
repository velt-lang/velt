//! A type parameter that meets a narrower bound by its own (#6910): `T extends { id: number; n:
//! string }`, or `T extends User`, given for a parameter that `extends { id: number }`.
//!
//! Both bounds are interfaces of fields ([`Ctx::object_bound`], a field-only interface), and the
//! generic code asked reads them through its own. So whatever type stands for `T` needs an
//! implementation of the narrower one, though only the wider one was ever asked of it. Which
//! types these are is known once every body is checked: each that implements the wider bound
//! then gets one of the narrower ([`Ctx::make_implied`]), made of the wider one's getters and
//! setters, so it reads and writes the same fields and there is always one.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::{Bound, FieldInfo};
use crate::hir::{DefId, ImplDef, TyId, TyKind};
use crate::iface_writes::SetterSrc;

/// Every type that implements `from` implements `to`. Both are over the type parameters `from`
/// names, numbered as it names them, and [`Ctx::by_fields`].
#[derive(Clone)]
pub(crate) struct Implied {
    from: Bound,
    to: Bound,
    /// How many of the program's implementations it was applied to.
    seen: usize,
}

/// The implementations there are, by interface, type and arguments ([`Ctx::by_fields`]).
type Known = FxHashSet<(DefId, TyId, Vec<TyId>)>;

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
            self.note_implied(own, b);
            return true;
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

    /// `args` of interface `iface` with `never` for each that no field of it mentions (`X` of
    /// `interface Tag<X> { n: number }`). Such an argument changes nothing about an
    /// implementation, and the rules would make new ones of it without end (`f<X[], T>(t)` in a
    /// function that `f` calls). One that a field mentions is a part of that field's type, which
    /// is the same in both interfaces of a rule, so a type has only so many of them.
    fn by_fields(&mut self, iface: DefId, args: &[TyId]) -> Vec<TyId> {
        let Some(i) = self.iface(iface) else {
            return args.to_vec();
        };
        if !i.methods.is_empty() {
            return args.to_vec();
        }
        let fields: Vec<TyId> = i.fields.iter().map(|f| f.ty).collect();
        let mut used = vec![];
        for f in fields {
            crate::types::collect_params(&self.ty, f, &mut used);
        }
        (args.iter().enumerate())
            .map(|(k, &a)| match used.contains(&(k as u32)) {
                true => a,
                false => self.ty.never,
            })
            .collect()
    }

    /// Notes for [`Self::make_implied`] that what implements `from` implements `to`.
    fn note_implied(&mut self, from: &Bound, to: &Bound) {
        let over = |cx: &mut Self, b: &Bound, params: &mut Vec<u32>| {
            let args = cx.by_fields(b.iface, &b.args);
            for &a in &args {
                crate::types::collect_params(&cx.ty, a, params);
            }
            let args = (args.iter())
                .map(|&a| cx.over_params(a, params))
                .collect::<Vec<_>>();
            Bound {
                iface: b.iface,
                args,
            }
        };
        let mut params = vec![];
        let from = over(self, from, &mut params);
        let to = over(self, to, &mut params);
        let known = |i: &Implied| i.from == from && i.to == to;
        if from != to && !self.synth_ifaces.implied.iter().any(known) {
            self.synth_ifaces
                .implied
                .push(Implied { from, to, seen: 0 });
        }
    }

    /// `t` with each type parameter of `params` numbered by its place there.
    fn over_params(&mut self, t: TyId, params: &[u32]) -> TyId {
        let to: Vec<TyId> = (0..params.len() as u32).map(|k| self.ty.param(k)).collect();
        self.ty.map(t, &mut |k| match k {
            TyKind::Param(n) => params.iter().position(|p| p == n).map(|k| to[k]),
            _ => None,
        })
    }

    /// Gives every type that implements the wider bound of a pair [`Self::bounds_imply`] noted an
    /// implementation of the narrower one.
    pub(crate) fn make_implied(&mut self) {
        if self.synth_ifaces.implied.is_empty() {
            return;
        }
        let mut known = Known::default();
        let mut listed = 0;
        loop {
            let (rules, impls) = (self.synth_ifaces.implied.len(), self.impls.len());
            for i in listed..impls {
                let (iface, ty) = (self.impls[i].iface, self.impls[i].ty);
                let args = self.impls[i].iface_args.clone();
                known.insert((iface, ty, self.by_fields(iface, &args)));
            }
            listed = impls;
            for r in 0..rules {
                let rule = self.synth_ifaces.implied[r].clone();
                self.synth_ifaces.implied[r].seen = impls;
                for i in rule.seen..impls {
                    if self.impls[i].iface == rule.from.iface {
                        self.implied_impl(i as u32, &rule, &mut known);
                    }
                }
            }
            if self.impls.len() == impls {
                return;
            }
        }
    }

    /// The arguments of `rule.to` for implementation `imp` of `rule.from`'s interface: those of
    /// the rule where `imp` is what it was noted for. A generic implementation (`Box<P>`'s of
    /// `Wide<P>`, for a rule about `Wide<number>`) gets those its own fields give, for each
    /// type it stands for.
    fn implied_args(&mut self, imp: &ImplDef, rule: &Implied) -> Option<Vec<TyId>> {
        let have = self.by_fields(imp.iface, &imp.iface_args);
        // The rule's parameters are all named by its arguments, `imp`'s are types here.
        let mut named = vec![];
        for &a in &rule.from.args {
            crate::types::collect_params(&self.ty, a, &mut named);
        }
        let mut slots = vec![None; named.len()];
        let fits =
            (rule.from.args.iter().zip(&have)).all(|(&p, &a)| self.match_ty(p, a, &mut slots));
        let never = self.ty.never;
        if fits {
            let slots: Vec<TyId> = slots.into_iter().map(|s| s.unwrap_or(never)).collect();
            let of = |cx: &mut Self, args: &[TyId]| -> Vec<TyId> {
                args.iter().map(|&a| cx.subst(a, &slots)).collect()
            };
            if of(self, &rule.from.args) == have {
                return Some(of(self, &rule.to.args));
            }
        }
        if imp.generics == 0 {
            return None;
        }
        let own = self.bound_fields(&Bound {
            iface: imp.iface,
            args: imp.iface_args.clone(),
        });
        let want = (self.iface(rule.to.iface)).map_or(vec![], |i| i.fields.clone());
        let mut slots = vec![None; rule.to.args.len()];
        for f in &want {
            let (_, t) = own.iter().find(|(n, _)| *n == f.name)?;
            if !self.match_ty(f.ty, *t, &mut slots) {
                return None;
            }
        }
        let args: Vec<TyId> = slots.into_iter().map(|s| s.unwrap_or(never)).collect();
        for f in &want {
            let (_, t) = own.iter().find(|(n, _)| *n == f.name)?;
            let t2 = self.subst(f.ty, &args);
            if !self.same_result(*t, t2) {
                return None;
            }
        }
        Some(args)
    }

    /// The implementation of `rule.to` for the type of implementation `index`, made of its slots.
    fn implied_impl(&mut self, index: u32, rule: &Implied, known: &mut Known) {
        let imp = self.impls[index as usize].clone();
        let to = rule.to.iface;
        let Some(args) = self.implied_args(&imp, rule) else {
            return;
        };
        if !known.insert((to, imp.ty, args.clone())) {
            return;
        }
        let part = [(imp.iface, index)];
        let fields = self.iface(to).map_or(vec![], |i| i.fields.clone());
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
            iface: to,
            iface_args: args,
            methods,
        });
        let made = (self.impls.len() - 1) as u32;
        match setters {
            Some(setters) => self.note_setters(made, setters),
            None => self.no_setters_after_write(made),
        }
        self.groups_gain(made);
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Implied { from, to, seen }
}
