//! An object literal with accessors (or methods using `this`) held as `any` and cast to an
//! interface whose members have other types than the literal's (#5529): `provide(v) as
//! AsyncState<T>` of a `{ get value() { return v; }, match(arms: any): any { … } }` with
//! `value: T | undefined` and `match<R>(arms: Arms<T, R>): R | undefined`.
//!
//! Such a literal is a value of its own interface (`body/expr/literal_iface.rs`), which converts
//! to another one as it is when the members' types agree (`Ctx::iface_upcast`). When they don't,
//! the literal's hidden struct gets an implementation of the wanted interface here, as an object
//! type does (`crate::object_ifaces`), and lowering's conversion finds it by the struct the `any`
//! holds. Each slot calls the literal's own member with the object as `this`: a getter's value is
//! checked as the field's type when it is read, a method's arguments go in as the types it takes
//! and its result is checked as the method's (`crate::object_call_on`).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::collect::forwarders::{synth_method, Host, Target};
use crate::collect::getters::{absent_getter, setter_def, value_getter};
use crate::ctx::Ctx;
use crate::defs::{IfaceMethod, ParamSig, ThrowSrc};
use crate::hir::{
    self, Callee, DefId, ExprKind as H, ImplDef, LocalId, PassMode, TyId, TyKind, UseMode,
};
use crate::iface_writes::SetterSrc;

/// What was made for the literals so far, for the time of [`make_dynamic_object_impls`]: each
/// literal and each interface cast to may meet in an `any`, so what a pair has in common with
/// another is made once.
///
/// [`make_dynamic_object_impls`]: crate::object_ifaces::make_dynamic_object_impls
#[derive(Default)]
pub(crate) struct LiteralImpls {
    /// How many of `Ctx::impls` are in the two below.
    seen: usize,
    /// The implementations of each literal's own interface.
    own: FxHashMap<DefId, Vec<ImplDef>>,
    /// The implementations of literals' structs.
    made: FxHashSet<(TyId, DefId, Vec<TyId>)>,
    /// The functions made to fill slots: two interfaces whose members have one type share them.
    slots: FxHashMap<Made, DefId>,
    /// How a write of a field (by the literal's struct, the name and the interface field's type)
    /// reaches the literal.
    stores: FxHashMap<(TyId, String, TyId), SetterSrc>,
}

/// A function that fills a slot.
#[derive(PartialEq, Eq, Hash)]
enum Made {
    /// Getter `.0`'s value as a `.1`.
    Get(DefId, TyId),
    /// Struct `.0` lacks field `.1`, of type `.2`.
    Absent(DefId, String, TyId),
    /// A method calling `callee` (the function of type `fn_ty` it gives) with its first `takes`
    /// arguments, of the signature `params` and `ret` over the type parameters `generics`.
    Method {
        callee: DefId,
        fn_ty: Option<TyId>,
        takes: usize,
        params: Vec<TyId>,
        ret: TyId,
        generics: String,
    },
}

impl LiteralImpls {
    /// Takes in the implementations made since the last call.
    fn update(&mut self, cx: &Ctx) {
        for i in &cx.impls[self.seen..] {
            if i.generics == 0 && matches!(cx.ty.kind(i.ty), TyKind::Adt(..)) {
                self.made.insert((i.ty, i.iface, i.iface_args.clone()));
                if cx.literal_ifaces.contains(&i.iface) {
                    self.own.entry(i.iface).or_default().push(i.clone());
                }
            }
        }
        self.seen = cx.impls.len();
    }
}

/// How a member of the wanted interface is filled.
enum Slot {
    /// The literal's own slot, of the same type.
    Same(DefId),
    /// Getter `.0` (giving a `.1`), its value converted to a `.2`.
    Get(DefId, TyId, TyId),
    /// Method `.1` of the literal for method `.0` of the interface, with `.2` arguments.
    Call(usize, DefId, usize),
    /// Method `.0`: the function (of type `.2`) getter `.1` gives, with `.3` arguments.
    CallField(usize, DefId, TyId, usize),
    /// An optional field the literal lacks, of type `.1`.
    Absent(String, TyId),
}

impl Ctx<'_> {
    /// Make the implementation of `iface<args>` for the literals of interface `have` (module
    /// docs), when each member fits.
    pub(crate) fn literal_iface_via_any(
        &mut self,
        made: &mut LiteralImpls,
        have: DefId,
        iface: DefId,
        args: &[TyId],
    ) {
        if self.any.is_none()
            || !self.has_members_of(have, iface)
            || args.iter().any(|a| self.has_type_params(*a))
        {
            return;
        }
        made.update(self);
        for imp in made.own.get(&have).cloned().unwrap_or_default() {
            let TyKind::Adt(d, _) = *self.ty.kind(imp.ty) else {
                continue;
            };
            let known = made.made.contains(&(imp.ty, iface, args.to_vec()));
            if known || self.class_of(imp.ty).is_some() {
                continue;
            }
            if let Some(slots) = self.literal_slots(d, &imp, iface, args) {
                self.build_literal_impl(made, d, &imp, iface, args, slots);
            }
        }
    }

    /// Has the literal's interface `have` a member of the name of each that `iface` requires?
    fn has_members_of(&self, have: DefId, iface: DefId) -> bool {
        let (Some(h), Some(i)) = (self.iface(have), self.iface(iface)) else {
            return false;
        };
        let has =
            |n: &str| h.methods.iter().any(|m| m.name == n) || h.fields.iter().any(|f| f.name == n);
        i.methods.iter().all(|m| has(&m.name))
            && i.fields.iter().all(|f| f.optional || has(&f.name))
    }

    /// The slots of `iface<args>` filled by the members of the literal implementation `imp`.
    fn literal_slots(
        &mut self,
        d: DefId,
        imp: &ImplDef,
        iface: DefId,
        args: &[TyId],
    ) -> Option<Vec<Slot>> {
        let want = self.iface(iface)?;
        let (methods, fields) = (want.methods.clone(), want.fields.clone());
        let mut full = args.to_vec();
        full.push(imp.ty);
        let mut slots = vec![];
        for (j, m) in methods.iter().enumerate() {
            let margs = self.method_args(&full, m);
            // What the literal's method throws isn't known yet: not for a method that says what it
            // may throw.
            if m.name.starts_with("set ") || m.throws.is_some() {
                return None;
            }
            if m.is_getter {
                let ret = self.subst(m.ret, &margs);
                slots.push(self.literal_getter(imp, &m.name, ret)?);
                continue;
            }
            let own = self.literal_member(imp, &m.name, false);
            let slot = match own {
                Some(def) => {
                    let f = self.fn_info(def);
                    if f.generics.len() > 0 || f.is_async || f.is_generator || f.rest {
                        return None;
                    }
                    let (params, ret) = (f.params.iter().map(|p| p.ty).collect(), f.ret);
                    let never = self.ty.never;
                    let ty = self.ty.intern(TyKind::FnPtr {
                        params,
                        ret,
                        throws: never,
                        rest: false,
                    });
                    Slot::Call(j, def, self.fn_fills_via_any(ty, m, &margs)?)
                }
                None => {
                    let g = self.literal_member(imp, &m.name, true)?;
                    let ty = self.fn_info(g).ret;
                    Slot::CallField(j, g, ty, self.fn_fills_via_any(ty, m, &margs)?)
                }
            };
            slots.push(slot);
        }
        for (k, f) in fields.iter().enumerate() {
            let ty = self.subst(f.ty, &full);
            // The program writes a part of the field (`c.value.k = 9`): only a field of the
            // literal of that very type takes it. Any literal with such members gets here, cast
            // to the interface or not, so it is no error: a cast of one stops when it runs.
            if self.part_written(iface, k)
                && !matches!(
                    self.literal_store(d, imp, &f.name, ty),
                    SetterSrc::Field { .. }
                )
            {
                return None;
            }
            let slot = match self.literal_getter(imp, &f.name, ty) {
                Some(s) => s,
                None if self.literal_member(imp, &f.name, true).is_some() => return None,
                None if f.optional && self.ty.opt_payload(ty).is_some() => {
                    Slot::Absent(f.name.clone(), ty)
                }
                None => return None,
            };
            slots.push(slot);
        }
        Some(slots)
    }

    /// The literal's member `name` in implementation `imp`: a method, or (`read`) the getter of
    /// a field or accessor.
    fn literal_member(&self, imp: &ImplDef, name: &str, read: bool) -> Option<DefId> {
        let i = self.iface(imp.iface)?;
        let method = (i.methods.iter()).position(|m| m.name == name && m.is_getter == read);
        let field = || i.fields.iter().position(|f| read && f.name == name);
        let slot = method.or_else(|| field().map(|k| i.methods.len() + k))?;
        imp.methods.get(slot).copied()
    }

    /// The slot reading the literal's member `name` as a `want`.
    fn literal_getter(&mut self, imp: &ImplDef, name: &str, want: TyId) -> Option<Slot> {
        let g = self.literal_member(imp, name, true)?;
        let ty = self.fn_info(g).ret;
        if ty == want {
            return Some(Slot::Same(g));
        }
        (self.converts_via_any(ty, want)).then_some(Slot::Get(g, ty, want))
    }

    fn build_literal_impl(
        &mut self,
        made: &mut LiteralImpls,
        d: DefId,
        imp: &ImplDef,
        iface: DefId,
        args: &[TyId],
        slots: Vec<Slot>,
    ) {
        let want = self.iface(iface).expect("ICE: iface");
        let (methods, fields) = (want.methods.clone(), want.fields.clone());
        let mut full = args.to_vec();
        full.push(imp.ty);
        let mut defs = vec![];
        for (k, slot) in slots.into_iter().enumerate() {
            let name = match k.checked_sub(methods.len()) {
                Some(f) => fields[f].name.clone(),
                None => methods[k].name.clone(),
            };
            // A slot of the literal's own is no function to make.
            if let Slot::Same(def) = slot {
                defs.push(def);
                continue;
            }
            let key = match &slot {
                Slot::Same(_) => unreachable!("ICE: handled above"),
                Slot::Get(g, _, want) => Made::Get(*g, *want),
                Slot::Absent(name, want) => Made::Absent(d, name.clone(), *want),
                Slot::Call(j, def, takes) => {
                    self.slot_method(&methods[*j], &full, (*def, None, *takes))
                }
                Slot::CallField(j, def, fn_ty, takes) => {
                    self.slot_method(&methods[*j], &full, (*def, Some(*fn_ty), *takes))
                }
            };
            if let Some(&def) = made.slots.get(&key) {
                defs.push(def);
                continue;
            }
            crate::check_work::add_literal_slot();
            let def = match slot {
                Slot::Same(def) => def,
                Slot::Get(g, ty, want) => self.literal_read(d, imp.ty, &name, g, (ty, want)),
                Slot::Absent(name, want) => absent_getter(self, d, imp.ty, &name, want),
                Slot::Call(j, def, takes) => {
                    let target = Target::Default(def, vec![]);
                    self.literal_method(d, imp.ty, &methods[j], &full, target, (def, None, takes))
                }
                Slot::CallField(j, def, fn_ty, takes) => {
                    let target = Target::Getter {
                        def,
                        targs: vec![],
                        fn_ty,
                    };
                    let to = (def, Some(fn_ty), takes);
                    self.literal_method(d, imp.ty, &methods[j], &full, target, to)
                }
            };
            made.slots.insert(key, def);
            defs.push(def);
        }
        let index = self.impls.len() as u32;
        self.impls.push(ImplDef {
            ty: imp.ty,
            generics: 0,
            iface,
            iface_args: args.to_vec(),
            methods: defs,
        });
        let srcs = (fields.iter())
            .map(|f| {
                let ty = self.subst(f.ty, &full);
                let key = (imp.ty, f.name.clone(), ty);
                if let Some(src) = made.stores.get(&key) {
                    return src.clone();
                }
                let src = self.literal_store(d, imp, &f.name, ty);
                made.stores.insert(key, src.clone());
                src
            })
            .collect();
        self.note_setters(index, srcs);
        self.note_method_sources(index, vec![None; methods.len()]);
        self.groups = None;
    }

    /// The function for method `m` of the interface (its arguments `full`) calling `callee`
    /// ([`Self::literal_method`]).
    fn slot_method(
        &mut self,
        m: &IfaceMethod,
        full: &[TyId],
        (callee, fn_ty, takes): (DefId, Option<TyId>, usize),
    ) -> Made {
        let margs = self.method_args(full, m);
        let params = (m.params.iter()).map(|p| self.subst(p.ty, &margs));
        Made::Method {
            callee,
            fn_ty,
            takes,
            params: params.collect(),
            ret: self.subst(m.ret, &margs),
            generics: format!("{:?}", m.generics),
        }
    }

    /// How a write of the interface's field `name` (of type `want`) reaches the literal: its
    /// field, or its setter, the value converted through `any` where it takes another type. One
    /// with neither stops, as Node stops at a getter without a setter.
    fn literal_store(&mut self, d: DefId, imp: &ImplDef, name: &str, want: TyId) -> SetterSrc {
        let i = self.iface(imp.iface).expect("ICE: iface");
        let field = i.fields.iter().any(|f| f.name == name);
        let set = format!("set {name}");
        let setter = i.methods.iter().position(|m| m.name == set);
        let setter = setter.and_then(|s| imp.methods.get(s).copied());
        let index = (self.adt(d)).and_then(|a| a.fields.iter().position(|f| f.name == name));
        let def = match (field.then_some(index).flatten(), setter) {
            (Some(index), _) => {
                let ty = self.adt(d).expect("ICE: adt").fields[index].ty;
                if ty == want {
                    return SetterSrc::Field {
                        d,
                        self_ty: imp.ty,
                        index,
                        ty,
                    };
                }
                self.converts_via_any(want, ty)
                    .then(|| self.convert_setter(d, imp.ty, index, ty, want))
            }
            (None, Some(set)) => self.literal_write(d, imp.ty, name, want, set),
            (None, None) => None,
        };
        let name = name.to_string();
        match def {
            Some(def) => SetterSrc::Method { def, d, name },
            None => SetterSrc::GetterOnly {
                d,
                self_ty: imp.ty,
                name,
                ty: want,
            },
        }
    }

    /// The setter slot of field `name` (of type `want`) calling the literal's setter `set`.
    fn literal_write(
        &mut self,
        d: DefId,
        self_ty: TyId,
        name: &str,
        want: TyId,
        set: DefId,
    ) -> Option<DefId> {
        let f = self.fn_info(set);
        let (takes, mode) = (f.params.first()?.ty, f.this.as_ref()?.mode);
        if takes != want && !self.converts_via_any(want, takes) {
            return None;
        }
        let (unit, copy) = (self.ty.unit, self.is_copy(want));
        let span = self.adt(d)?.span;
        let local = |l: u32, ty: TyId, mode: UseMode| hir::Expr {
            kind: H::Local(LocalId(l), mode),
            ty,
            span,
        };
        let v = local(1, want, if copy { UseMode::Copy } else { UseMode::Move });
        let v = match takes == want {
            true => v,
            false => self.place_via_any(v, want, takes),
        };
        let this = local(
            0,
            self_ty,
            match mode {
                PassMode::BorrowMut => UseMode::BorrowMut,
                _ => UseMode::Borrow,
            },
        );
        let call = H::Call {
            callee: Callee::Def(set, vec![]),
            args: vec![this, v],
        };
        let def = setter_def(self, d, self_ty, name, want, false, |_, _| {
            Some((call, unit))
        });
        self.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Call(set, vec![], span)];
        Some(def)
    }

    /// The getter `name` of the literal's struct `d` giving what its getter `g` gives (a `from`)
    /// as a `want`.
    fn literal_read(
        &mut self,
        d: DefId,
        self_ty: TyId,
        name: &str,
        g: DefId,
        (from, want): (TyId, TyId),
    ) -> DefId {
        let def = value_getter(self, d, self_ty, name, want, |span| hir::Expr {
            kind: H::Call {
                callee: Callee::Def(g, vec![]),
                args: vec![hir::Expr {
                    kind: H::Local(LocalId(0), UseMode::Borrow),
                    ty: self_ty,
                    span,
                }],
            },
            ty: from,
            span,
        });
        self.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Call(g, vec![], self.fn_info(def).span)];
        self.result_via_any(def, from, want);
        def
    }

    /// The method of the literal's struct `d` for method `m` of the interface (its arguments
    /// `full`), calling `target` (its function, or getter of one of type `.1`) with `.2`
    /// arguments.
    fn literal_method(
        &mut self,
        d: DefId,
        self_ty: TyId,
        m: &IfaceMethod,
        full: &[TyId],
        target: Target,
        (callee, fn_ty, takes): (DefId, Option<TyId>, usize),
    ) -> DefId {
        let margs = self.method_args(full, m);
        let params: Vec<ParamSig> = (m.params.iter())
            .map(|p| {
                let ty = self.subst(p.ty, &margs);
                let mode = match self.is_copy(ty) {
                    true => PassMode::Copy,
                    false => PassMode::Borrow,
                };
                ParamSig {
                    ty,
                    mode,
                    default: None,
                    ..p.clone()
                }
            })
            .collect();
        let ret = self.subst(m.ret, &margs);
        let mut host = Host::adt(self, d);
        host.generics = m.generics.clone();
        let mut_this = self.fn_info(callee).this.as_ref().map(|t| t.mode);
        let mut_this = mut_this == Some(PassMode::BorrowMut);
        let qual = self.adt(d).map_or("", |a| &a.qual_name).to_string();
        let name = format!("{qual}.<any fn {}>", m.name);
        let (tys, gives): (Vec<TyId>, TyId) = match fn_ty.map(|t| self.ty.kind(t).clone()) {
            Some(TyKind::FnPtr { params, ret, .. }) => (params, ret),
            _ => {
                let f = self.fn_info(callee);
                (f.params.iter().map(|p| p.ty).collect(), f.ret)
            }
        };
        let def = synth_method(self, &host, self_ty, name, params, ret, mut_this, target);
        // What the function read from a field throws, the method throws.
        if let Some(TyKind::FnPtr { throws, .. }) = fn_ty.map(|t| self.ty.kind(t)) {
            if *throws != self.ty.never {
                let (throws, span) = (*throws, self.fn_info(def).span);
                self.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Direct(throws, span)];
            }
        }
        let first = usize::from(fn_ty.is_none());
        self.args_via_any(def, (first, takes), &tys, (gives, ret));
        def
    }
}
