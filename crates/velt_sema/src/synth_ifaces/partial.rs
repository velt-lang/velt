//! `Partial<I>` of an interface with methods that the program declares (#6574): an interface with
//! every member of `I` an optional field, a method `m(x: A): R` one of type `(x: A) => R`. A value
//! of `I` converts to it as to a `Pick` of `I`: the same object with another table. An object
//! literal of it is one of the object type (`Form::Partial`), as in a program without such a
//! conversion, so it has the keys it was written with.
//!
//! Only in a program that converts a value of `I` to `Partial<I>`: in others it is the object type
//! (`crate::utility_partial`), whose keys are known. A check that meets such a conversion starts
//! over with the interface known (`crate::field_inference`).
//!
//! The table's slots are those a type implementing an interface with optional fields has
//! (`collect::impls`, `crate::object_ifaces`): a field `T` is read as a `T | undefined`, a write of
//! `undefined` to it stops with a `TypeError`, and a method is read as a function bound to its
//! object (`collect::optional_members`), in a body of its own.

use velt_common::Span;

use super::{Form, Member};
use crate::collect::getters::fixed_shape_setter;
use crate::collect::optional_members::{build_method_getters, getter_through};
use crate::ctx::Ctx;
use crate::defs::Bound;
use crate::hir::{DefId, ImplDef, TyId, TyKind};
use crate::iface_writes::SetterSrc;

impl Ctx<'_> {
    /// `Partial<t>` as an interface, `object` being the object type with its members; `None` for
    /// an interface of std or one at type parameters, whose `Partial` is that object type.
    pub(crate) fn partial_as_iface(
        &mut self,
        t: TyId,
        object: TyId,
        module: usize,
        span: Span,
    ) -> Option<TyId> {
        let TyKind::Dyn(d, args) = self.ty.kind(t) else {
            return None;
        };
        let i = self.iface(*d)?;
        if !args.is_empty()
            || self.scopes[i.module].is_std
            || !crate::field_inference::partial_converted(self, i.span)
        {
            return None;
        }
        let form = Form::Partial { iface: t, object };
        Some(self.synth_iface(form, None, module, span))
    }

    /// The interface `iface` is the `Partial` of.
    pub(crate) fn partial_of(&self, iface: DefId) -> Option<DefId> {
        match self.synth_ifaces.forms.get(&iface) {
            Some((Form::Partial { iface: of, .. }, _)) => match self.ty.kind(*of) {
                TyKind::Dyn(d, _) => Some(*d),
                _ => None,
            },
            _ => None,
        }
    }

    /// The object type of the `Partial` `iface`: what an object literal of it is.
    pub(crate) fn partial_object(&self, iface: DefId) -> Option<TyId> {
        match self.synth_ifaces.forms.get(&iface) {
            Some((Form::Partial { object, .. }, _)) => Some(*object),
            _ => None,
        }
    }

    /// Does member `ours` of an interface fill the field `want` of a `Partial`: a field of its
    /// type, or a method as a function of the same parameters and result?
    pub(super) fn partial_member_fits(&mut self, ours: &Member, want: &Member) -> bool {
        let Member::Field(want, readonly) = want else {
            return false;
        };
        let payload = self.ty.opt_payload(*want).unwrap_or(*want);
        match ours {
            Member::Field(have, ro) => (have == want || *have == payload) && (*readonly || !ro),
            Member::Method(ps, r, true, 0) => ps.is_empty() && *r == payload,
            Member::Method(ps, r, false, 0) => {
                let TyKind::FnPtr { params, ret, .. } = self.ty.kind(payload).clone() else {
                    return false;
                };
                // Equal but for what the function type is found to throw (`throws::vars`).
                params.len() == ps.len()
                    && params.iter().zip(ps).all(|(a, b)| self.same_ty(*a, *b))
                    && match (self.ty.promise_payload(ret), self.ty.promise_payload(*r)) {
                        // What it rejects with is found from the methods it is made of.
                        (Some(a), Some(b)) => self.same_ty(a, b),
                        _ => self.same_ty(ret, *r),
                    }
            }
            Member::Method(..) => false,
        }
    }

    /// The implementation of the `Partial` `iface` for the type `ty` of implementation `from`, of
    /// an interface converting to it; made on first use.
    pub(super) fn partial_impl(&mut self, from: u32, iface: DefId) -> Option<u32> {
        let imp = self.impls[from as usize].clone();
        let ty = imp.ty;
        let at = (self.impls.iter()).position(|x| x.iface == iface && x.ty == ty);
        if let Some(i) = at {
            return Some(i as u32);
        }
        let TyKind::Adt(d, _) = *self.ty.kind(ty) else {
            return None;
        };
        // The implementation outlives a rolled-back check that made it (`synth_impl`).
        let mark = self.impl_fns_mark();
        let made = if self.is_object_type(ty) {
            self.object_iface_impl(ty, iface, &[])
        } else if imp.generics > 0 {
            let bound = Bound {
                iface,
                args: vec![],
            };
            let made = crate::collect::impls::impl_of(self, d, &bound);
            build_method_getters(self);
            made
        } else {
            self.partial_impl_from(d, from, iface)
        };
        self.keep_impl_fns_since(mark);
        made
    }

    /// [`Self::partial_impl`] for a class or the type of an object literal written as an
    /// interface: each slot reads and writes the member of the object's value of the interface
    /// `from` implements, a field, an accessor or a method.
    fn partial_impl_from(&mut self, d: DefId, from: u32, iface: DefId) -> Option<u32> {
        let imp = self.impls[from as usize].clone();
        let have = self.iface(imp.iface)?;
        let (methods, fields) = (have.methods.clone(), have.fields.clone());
        let args = imp.iface_args.clone();
        let via = (self.ty.intern(TyKind::Dyn(imp.iface, args)), from);
        let (at, self_ty) = ((d, imp.ty), imp.ty);
        let (mut getters, mut setters) = (vec![], vec![]);
        for f in self.iface(iface)?.fields.clone() {
            let name = f.name.clone();
            let method = methods.iter().find(|m| m.name == name);
            let field = fields.iter().find(|x| x.name == name);
            let span = (method.map(|m| m.span).or(field.map(|x| x.span))).unwrap_or(f.span);
            getters.push(getter_through(self, at, (&name, span), f.ty, via));
            let set = format!("set {name}");
            let method = method.is_some_and(|m| !m.is_getter);
            setters.push(
                if field.is_some_and(|x| !x.readonly) || methods.iter().any(|m| m.name == set) {
                    SetterSrc::Through {
                        d,
                        self_ty,
                        name,
                        at: span,
                        ty: f.ty,
                        via,
                    }
                } else if method {
                    let def = fixed_shape_setter(self, d, self_ty, &name, f.ty);
                    SetterSrc::Method { def, d, name }
                } else {
                    SetterSrc::GetterOnly {
                        d,
                        self_ty,
                        name,
                        ty: f.ty,
                    }
                },
            );
        }
        self.impls.push(ImplDef {
            ty: self_ty,
            generics: 0,
            iface,
            iface_args: vec![],
            methods: getters,
        });
        let index = self.impls.len() as u32 - 1;
        self.note_setters(index, setters);
        build_method_getters(self);
        Some(index)
    }

    /// Once every body is checked: the implementations of each `Partial` for the types whose
    /// values the program converts to it as values of an interface, those that convert to that
    /// interface included. Before what the functions throw is inferred, as those made here
    /// (a class's bound methods) have bodies.
    pub(crate) fn make_partial_impls(&mut self) {
        let pairs: Vec<(DefId, DefId)> = (self.synth_ifaces.upcasts.iter())
            .filter(|(_, want)| self.partial_of(*want).is_some())
            .copied()
            .collect();
        for (have, want) in pairs {
            velt_common::give_up::point();
            let mut from = self.converting_to(have);
            from.push(have);
            let of: Vec<u32> = (self.impls.iter().enumerate())
                .filter(|(_, x)| from.contains(&x.iface))
                .map(|(i, _)| i as u32)
                .collect();
            for i in of {
                self.partial_impl(i, want);
            }
        }
    }
}
