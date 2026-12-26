//! Object types as interfaces (#1886): a value of an object type (an object literal of plain
//! values, `{ n: 1, update: () => … }`) where an interface is expected, or an `any` / `unknown`
//! holding one converted to an interface (`init as unknown as Ctx`), is the same object, as in
//! TypeScript and Node, through an implementation of the interface for the object type
//! (`Program::impls`, one per object type and interface instance):
//!
//! - an interface field reads the object's field of that name, of the same type; an optional
//!   one (`f?: T`) also a field of type `T`, or none, which reads `undefined`;
//!   Through `any`, a field of another type converts through `any` too, checked when it is
//!   read and written (`object_call_on.rs`), as Node reads whatever the object holds;
//! - a getter `get f()` and a setter `set f(v)` read and write field `f`;
//! - a method is filled by a field holding a function that takes the method's first parameters
//!   (the call passes no more, as JavaScript drops extra arguments) and returns its result, or
//!   anything for a method returning `void`; what it throws, the method throws.
//!
//! The values an `any` may hold are those the program converts to it: each object type converted
//! ([`Ctx::note_dyn_object_source`]) and each interface a dynamic value is converted to
//! ([`Ctx::note_dyn_object_target`]) are recorded while bodies are checked; once they all are,
//! [`make_dynamic_object_impls`] makes the implementation of each pair that fits, which
//! lowering's conversion finds (velt_vir `any_iface.rs`). A pair that does not fit stays a
//! `TypeError` there. An object literal whose methods use `this` (or with accessors) is a value
//! of its own interface (`body/expr/literal_iface.rs`): it converts as that interface does
//! (`crate::synth_ifaces` upcasts), so its methods get the object as `this`.

mod fits;
pub(crate) mod literal_values;
mod promise_slots;
mod slots;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::any::Dynamic;
use crate::collect::getters::{
    absent_getter, field_getter, field_getter_some, field_setter_taking, fixed_shape_setter,
    some_setter,
};
use crate::ctx::Ctx;
use crate::defs::IfaceMethod;
use crate::hir::{DefId, ImplDef, PassMode, TyId, TyKind};
use crate::iface_writes::SetterSrc;
use crate::literal_ifaces_via_any::LiteralImpls;

/// The implementations made so far and the conversions through `any` (module docs).
#[derive(Clone, Default)]
pub(crate) struct ObjectImpls {
    /// By (object type definition, interface, interface arguments, made for a conversion
    /// through `any`); `None`: it does not fit.
    made: FxHashMap<(DefId, DefId, Vec<TyId>, bool), Option<u32>>,
    /// The object types (and literal interface values) the program converts to `any`.
    pub(crate) sources: Vec<TyId>,
    /// Those types and the types in them the walk of [`Ctx::note_dyn_object_source`] reached.
    pub(crate) seen: FxHashSet<TyId>,
    /// The interfaces (with their arguments) dynamic values are converted to.
    targets: Vec<(DefId, Vec<TyId>)>,
    /// What decides whether conversions make views (`crate::object_view_demand::Views`).
    pub(crate) views: crate::object_view_demand::Views,
    /// The interfaces whose values are cast to an extension (`shape as Named`, #379): the object
    /// types implementing one are sources, since the cast converts through `any`.
    downcast_from: FxHashSet<DefId>,
    /// The object types widened for casts to extensions adding optional fields (`object_widen`).
    pub widen: crate::object_widen::Widen,
    /// Those written with type parameters (`o as Box<T>` in `view<T>`, `o as T`): the targets
    /// are also those they become where their definitions are instantiated (#1909).
    generic_targets: FxHashSet<TyId>,
    /// May a converted object be some interface that needs an implementation (set once every
    /// body is checked, `Ctx::some_iface_fillable`)?
    param_fillable: bool,
    /// The setters of fields read and written as a plain assignment converts them
    /// (`Ctx::assign_setter`), or through a view of the object's own field
    /// (`Ctx::convert_setter`): a write into a part of the field is no refusal of the
    /// implementation's (a copy's is the copy checks', a view's reaches the object).
    pub assign_setters: FxHashSet<DefId>,
    /// The functions made for the implementations (their methods, accessors, the closures in
    /// them, and those of the implementations they convert through): an implementation made
    /// inside a check that is rolled back (`Ctx::assigns` tries a conversion) stays, so its
    /// functions stay too (`body::recheck`).
    kept_fns: FxHashSet<DefId>,
    /// The checks deferred while making them (`Ctx::throw_checks`, `Ctx::fresh_checks`), set
    /// aside so that a rollback keeps them with the functions; run with the others.
    pub(crate) throw_checks: Vec<crate::throws::ThrowCheck>,
    pub(crate) fresh_checks: Vec<crate::fresh_returns::FreshCheck>,
    /// Interface methods read as object-literal properties' values, and the slots literals fill
    /// with methods reading `this` (`crate::iface_method_values`).
    pub method_values: crate::iface_method_values::MethodValues,
    /// The unions an `any` conversion converts through the glue whose members no test tells
    /// apart (`body/expr/any_nested_unions.rs`).
    pub(crate) nested_unions: crate::body::expr::any_nested_unions::NestedUnions,
}

impl ObjectImpls {
    /// Is `d` a function of an implementation (made for an object type, or a slot added to a
    /// table later, `crate::impl_fns`)?
    pub(crate) fn keeps(&self, d: DefId) -> bool {
        !self.kept_fns.is_empty() && self.kept_fns.contains(&d)
    }

    /// Keep `fns` and the deferred checks made with them (`crate::impl_fns`).
    pub(crate) fn keep(
        &mut self,
        fns: Vec<DefId>,
        throws: Vec<crate::throws::ThrowCheck>,
        fresh: Vec<crate::fresh_returns::FreshCheck>,
    ) {
        self.kept_fns.extend(fns);
        self.throw_checks.extend(throws);
        self.fresh_checks.extend(fresh);
    }
}

/// What fills one slot of the implementation.
enum Fill {
    /// The field's value (`Some`: wrapped as this optional type).
    Field(usize, TyId, Option<TyId>),
    /// Field `.0`'s value (of type `.1`), the same object as the interface field's type `.2`, of
    /// the same layout (`Upcast`).
    Layout(usize, TyId, TyId),
    /// Field `.0`'s value (of type `.1`) converted to the interface field's type `.2` as a plain
    /// assignment converts it.
    Assign(usize, TyId, TyId),
    /// Field `.0`'s value (of type `.1`) converted to the interface field's type `.2` through
    /// `any`, checked when it is read.
    Convert(usize, TyId, TyId),
    /// A field (named `.0`) the object lacks, of the optional type `.1`: `undefined`.
    Absent(String, TyId),
    /// [`Fill::Absent`] of a type `.1` that may have no `undefined`: a `TypeError` when read.
    Lacks(String, TyId),
    /// `set f(v)` writing field `.0` (of type `.1`; `.2`: the parameter is borrowed).
    Setter(usize, TyId, bool),
    /// Added field `.0`, held out of line, of value type `.1` (`object_widen`).
    Cell(usize, TyId),
    /// Method `.0` of the interface, the function in field `.1` (of type `.2`) taking `.3`
    /// arguments.
    Call(usize, usize, TyId, usize),
    /// [`Fill::Call`] with the arguments and the result converted through `any`
    /// (`object_call_on.rs`).
    CallVia(usize, usize, TyId, usize),
    /// Method `.0`, the `Function` in field `.1` (of type `.2`), called with the object as
    /// `this` (a function expression using `this`, `body/expr/this_fn_expr.rs`).
    CallOn(usize, usize, TyId),
}

/// How the implementation stores an interface field.
enum Store {
    /// In field `.0` (of type `.1`).
    Field(usize, TyId),
    /// Nowhere: the object lacks the optional field `.0` (of type `.1`).
    Absent(String, TyId),
    /// In field `.0`, of the optional field's type (`.1`) without `undefined`.
    Some(usize, TyId),
    /// In field `.0` (of type `.1`), the value (of the interface field's type `.2`) converted as
    /// a plain assignment converts it.
    Assign(usize, TyId, TyId),
    /// In field `.0` (of type `.1`), the value (of the interface field's type `.2`) converted
    /// through `any`.
    Convert(usize, TyId, TyId),
    /// In added field `.0`'s cell, of value type `.1` (`object_widen`).
    Cell(usize, TyId),
}

impl Ctx<'_> {
    /// A value of type `t` converted to `any` (module docs): the object types in it, also
    /// those of its fields, elements and options (`{ inner: { … } }`, whose `inner` an `any`
    /// may give), and a literal's own interface type.
    pub(crate) fn note_dyn_object_source(&mut self, t: TyId) {
        let mut todo = vec![t];
        while let Some(t) = todo.pop() {
            if !self.object_impls.seen.insert(t) {
                continue;
            }
            if let Some(members) = self.union_members(t) {
                todo.extend(members);
                continue;
            }
            match self.ty.kind(t).clone() {
                // A type whose fields never end: the program is rejected
                // (`crate::expansive_types`). A deep type that is not one is walked to its end.
                TyKind::Adt(d, a) if self.grows_without_end(d, &a) => {
                    self.objects.expansive_cut = Some(d);
                }
                TyKind::Adt(d, a) if self.is_object_type(t) => {
                    // One with type arguments (made in a generic function) does not convert
                    // yet, but may be viewed; its fields may hold functions (`{ setup }`).
                    if a.is_empty() {
                        self.object_impls.sources.push(t);
                    } else if !self.has_type_params(t) {
                        self.object_impls.views.classes.push(t);
                    }
                    let fields: Vec<TyId> = (self.adt(d).into_iter())
                        .flat_map(|x| x.fields.iter().map(|f| f.ty))
                        .collect();
                    for f in fields {
                        todo.push(match a.is_empty() {
                            true => f,
                            false => self.subst(f, &a),
                        });
                    }
                }
                TyKind::Dyn(i, _) if self.literal_ifaces.contains(&i) => {
                    self.object_impls.sources.push(t);
                }
                TyKind::Dyn(i, _) if !crate::any_iface_sites::std_def(self, i) => {
                    self.object_impls.views.ifaces.push(t);
                }
                TyKind::Adt(d, _)
                    if self.class_of(t).is_some()
                        && !self.has_type_params(t)
                        && !crate::any_iface_sites::std_def(self, d) =>
                {
                    self.object_impls.views.classes.push(t);
                }
                // What std's collections hold (`cache.get(k)` of an `any`, #5879).
                TyKind::Adt(d, a) if crate::any_iface_sites::std_def(self, d) => todo.extend(a),
                TyKind::Array(e) | TyKind::Option(e, _) => todo.push(e),
                TyKind::Tuple(es) => todo.extend(es),
                TyKind::Map(k, v) => todo.extend([k, v]),
                // A function called through `any` converts each argument to its parameter's
                // type, as `x as T` does, and gives its result as an `any`.
                TyKind::FnPtr { params, ret, .. } => {
                    for p in params {
                        self.note_dyn_object_target(p);
                    }
                    todo.push(ret);
                }
                _ => {}
            }
        }
    }

    /// The object type `d` was given the fields `names` (`crate::object_widen`): its
    /// implementations made before, of an interface with one of those fields, read it as absent
    /// and stop a write. Each is made again, and its slots replace the old ones, so the
    /// conversions that use it see the field.
    /// Returns a field one of them can't hold as the type gets it (another type there).
    pub(crate) fn rebuild_object_impls(&mut self, d: DefId, names: &[String]) -> Option<String> {
        let stale: Vec<(DefId, Vec<TyId>, bool, u32)> = (self.object_impls.made.iter())
            .filter_map(|(k, v)| (k.0 == d).then_some((k.1, k.2.clone(), k.3, (*v)?)))
            .collect();
        for (iface, args, dynamic, old) in stale {
            let has = self
                .iface(iface)
                .is_some_and(|i| (i.fields.iter()).any(|f| names.contains(&f.name)));
            if !has {
                continue;
            }
            let self_ty = self.impls[old as usize].ty;
            let Some((plan, setters)) = self.object_impl_plan(d, self_ty, iface, &args, dynamic)
            else {
                let fields = self
                    .iface(iface)
                    .map(|i| i.fields.clone())
                    .unwrap_or_default();
                return (fields.into_iter())
                    .map(|f| f.name)
                    .find(|n| names.contains(n));
            };
            let new = self.build_object_impl(d, self_ty, iface, &args, plan, setters);
            self.impls[old as usize].methods = self.impls[new as usize].methods.clone();
            self.copy_setter_sources(new, old);
        }
        None
    }

    /// A value of interface `iface` cast to an extension (`ObjectImpls::downcast_from`).
    pub(crate) fn note_iface_downcast(&mut self, iface: DefId) {
        self.object_impls.downcast_from.insert(iface);
    }

    /// A dynamic value converted to `t` (module docs): recorded when it is an interface type,
    /// or an option or array of one (whose elements a view converts, `array_view_cast.rs`).
    /// One written with type parameters is carried to its instantiations once every body is
    /// checked ([`make_dynamic_object_impls`]).
    pub(crate) fn note_dyn_object_target(&mut self, t: TyId) {
        self.union_views_from_any(t);
        let mut t = self.ty.opt_payload(t).unwrap_or(t);
        if let TyKind::Array(e) = *self.ty.kind(t) {
            t = self.ty.opt_payload(e).unwrap_or(e);
        }
        if let TyKind::Param(_) = self.ty.kind(t) {
            self.object_impls.generic_targets.insert(t);
            return;
        }
        // A union that may hold the object as its view (`crate::union_views`).
        if let Some((_, _, view)) = self.union_view(t) {
            t = view;
        }
        let TyKind::Dyn(iface, args) = self.ty.kind(t).clone() else {
            return;
        };
        if self.dynamic(t).is_some() {
            return;
        }
        if args.iter().any(|a| self.has_type_params(*a)) {
            self.object_impls.generic_targets.insert(t);
            return;
        }
        let known = &self.object_impls.targets;
        if !known.iter().any(|(i, a)| *i == iface && *a == args) {
            self.object_impls.targets.push((iface, args));
        }
    }

    /// Is `t` a type parameter, or an interface written with type parameters (or an option or
    /// array of one), that a value converted to `any` may be filled as ([`Self::may_fill`])?
    /// Only those are carried to their instantiations ([`make_dynamic_object_impls`]). A type
    /// parameter may become any interface: it is carried when a converted object may be some
    /// interface that needs an implementation (`param_fillable`).
    pub(crate) fn may_fill_generic(&mut self, t: TyId) -> bool {
        let mut t = self.ty.opt_payload(t).unwrap_or(t);
        if let TyKind::Array(e) = *self.ty.kind(t) {
            t = self.ty.opt_payload(e).unwrap_or(e);
        }
        // A type parameter (`o as T` in `conv<T>`), which a call may give an interface.
        if let TyKind::Param(_) = self.ty.kind(t) {
            return self.object_impls.param_fillable;
        }
        if let Some((_, _, view)) = self.union_view(t) {
            t = view;
        }
        let TyKind::Dyn(iface, args) = self.ty.kind(t) else {
            return false;
        };
        if self.dynamic(t).is_some() || !args.iter().any(|a| self.has_type_params(*a)) {
            return false;
        }
        // One may fit only with the fields a cast adds to it, a source once it has them.
        !self.object_impls.widen.asks.is_empty()
            || (self.object_impls.sources.iter()).any(|s| match self.ty.kind(*s) {
                TyKind::Adt(d, _) => self.may_fill(*d, *iface),
                _ => true,
            })
    }

    /// May an object converted to `any` be some interface that needs an implementation (one
    /// with a method, a getter or a setter, [`Self::may_fill`])? A literal's own interface may.
    fn some_iface_fillable(&self) -> bool {
        let sources = &self.object_impls.sources;
        if (sources.iter()).any(|s| !matches!(self.ty.kind(*s), TyKind::Adt(..))) {
            return true;
        }
        // The interfaces of the modules the program has: by units, std's unit holds every module.
        let ifaces = crate::body::lazy_std::defs_of(self, crate::units::kind::IFACE);
        ifaces.into_iter().any(|i| {
            let iface = DefId(i as u32);
            self.iface(iface).is_some_and(|x| !x.methods.is_empty())
                && (sources.iter()).any(|s| match self.ty.kind(*s) {
                    TyKind::Adt(d, _) => self.may_fill(*d, iface),
                    _ => true,
                })
        })
    }

    /// The implementation of `iface<args>` for the object type `self_ty`, made on first use;
    /// `None` when its members do not give every member of the interface (module docs).
    pub(crate) fn object_iface_impl(
        &mut self,
        self_ty: TyId,
        iface: DefId,
        args: &[TyId],
    ) -> Option<u32> {
        self.object_iface_impl_of(self_ty, iface, args, false)
    }

    /// [`Self::object_iface_impl`]; `dynamic`: for a conversion through `any`, where a field of
    /// another type than the interface's converts through `any` too, checked when it is read
    /// (Node reads whatever the object holds).
    fn object_iface_impl_of(
        &mut self,
        self_ty: TyId,
        iface: DefId,
        args: &[TyId],
        dynamic: bool,
    ) -> Option<u32> {
        let TyKind::Adt(d, targs) = self.ty.kind(self_ty).clone() else {
            return None;
        };
        if !targs.is_empty()
            || !(self.is_object_type(self_ty) || self.widened_literal_struct(self_ty))
        {
            return None;
        }
        if args.iter().any(|a| self.has_type_params(*a)) {
            return None;
        }
        if !self.may_fill(d, iface) {
            return None;
        }
        let key = (d, iface, args.to_vec(), dynamic);
        if let Some(made) = self.object_impls.made.get(&key) {
            return *made;
        }
        let mark = self.impl_fns_mark();
        let made = self
            .object_impl_plan(d, self_ty, iface, args, dynamic)
            .map(|(plan, setters)| self.build_object_impl(d, self_ty, iface, args, plan, setters));
        if made.is_some() {
            self.keep_impl_fns_since(mark);
        }
        self.object_impls.made.insert(key, made);
        made
    }

    /// The slots of the implementation of `iface<args>` for object type `d`, and how it stores
    /// the interface's fields.
    fn object_impl_plan(
        &mut self,
        d: DefId,
        self_ty: TyId,
        iface: DefId,
        args: &[TyId],
        dynamic: bool,
    ) -> Option<(Vec<Fill>, Vec<Store>)> {
        let info = self.iface(iface)?;
        let (methods, ifields) = (info.methods.clone(), info.fields.clone());
        let mut full = args.to_vec();
        full.push(self_ty);
        let fields: Vec<(String, TyId)> = (self.adt(d)?.fields.iter())
            .map(|f| (f.name.clone(), f.ty))
            .collect();
        let module = self.adt(d)?.module;
        let find = |name: &str| fields.iter().position(|(n, _)| n == name);
        let mut plan = vec![];
        for (j, m) in methods.iter().enumerate() {
            if let Some(i) = find(&m.name).filter(|_| dynamic && !m.is_getter) {
                self.seed_slot_generator(fields[i].1, m, &full);
            }
            if !m.is_getter
                && find(&m.name).is_some_and(|i| !self.slot_rejects(fields[i].1, m, &full))
            {
                return None;
            }
            // A generic method only through `any`: the object's function is no generic one.
            if !m.generics.names.is_empty() {
                let i = find(&m.name).filter(|_| dynamic && !m.is_getter)?;
                let full = self.method_args(&full, m);
                let takes = self.fn_fills_via_any(fields[i].1, m, &full)?;
                plan.push(Fill::CallVia(j, i, fields[i].1, takes));
                continue;
            }
            let fill = match m.name.strip_prefix("set ") {
                Some(name) => {
                    let p = m.params.first()?;
                    let want = self.subst(p.ty, &full);
                    let i = find(name).filter(|&i| self.same_ty(fields[i].1, want))?;
                    Fill::Setter(i, fields[i].1, p.mode == PassMode::Borrow)
                }
                None if m.is_getter => {
                    let want = self.subst(m.ret, &full);
                    let i = find(&m.name).filter(|&i| self.same_ty(fields[i].1, want))?;
                    Fill::Field(i, fields[i].1, None)
                }
                None => {
                    let i = find(&m.name)?;
                    match self.dynamic(fields[i].1) {
                        Some(Dynamic::Function) if self.call_on_fills(m, &full) => {
                            Fill::CallOn(j, i, fields[i].1)
                        }
                        _ => match self.fn_fills_method(fields[i].1, m, &full, module) {
                            Some(takes) => Fill::Call(j, i, fields[i].1, takes),
                            None if dynamic => {
                                let takes = self.fn_fills_via_any(fields[i].1, m, &full)?;
                                let ret = self.slot_ret(m, &full);
                                self.note_generators_of(ret, None, None, (module, m.span));
                                Fill::CallVia(j, i, fields[i].1, takes)
                            }
                            None => return None,
                        },
                    }
                }
            };
            plan.push(fill);
        }
        let mut setters = vec![];
        for f in &ifields {
            let want = self.subst(f.ty, &full);
            let payload = self.ty.opt_payload(want);
            // A field a cast's extension added, held out of line (`object_widen`).
            let cell = find(&f.name).and_then(|i| Some((i, self.cell_value_ty(d, i)?)));
            if let Some((i, v)) = cell {
                if !self.same_ty(v, want) {
                    return None;
                }
                setters.push(Store::Cell(i, v));
                plan.push(Fill::Cell(i, v));
                continue;
            }
            let fill = match find(&f.name) {
                Some(i) if self.same_ty(fields[i].1, want) => {
                    setters.push(Store::Field(i, fields[i].1));
                    Fill::Field(i, fields[i].1, None)
                }
                // An object a plain assignment keeps as the interface field's type
                // (`inner: { v: number }` for `inner: Inner`, an interface of only fields, also
                // with nested objects): the same object, so a write into a part of it reaches the
                // object, as in Node.
                Some(i) if self.assigns(fields[i].1, want, module) == Some(true) => {
                    setters.push(Store::Field(i, fields[i].1));
                    Fill::Layout(i, fields[i].1, want)
                }
                // An optional field from a field of its type without `undefined`: writing
                // `undefined` stops with a `TypeError`.
                Some(i) if f.optional && payload.is_some_and(|p| self.same_ty(fields[i].1, p)) => {
                    setters.push(Store::Some(i, want));
                    Fill::Field(i, fields[i].1, Some(want))
                }
                // Absent: a write stops with a `TypeError`, as one through `any` does.
                // (An optional `any` is `any`: absent, it holds `undefined`.)
                None if f.optional && (payload.is_some() || self.dynamic(want).is_some()) => {
                    setters.push(Store::Absent(f.name.clone(), want));
                    Fill::Absent(f.name.clone(), want)
                }
                // A field of another member of the union this is the view of
                // (`crate::union_views`): `undefined`, which its type may refuse as it is read.
                None if dynamic && self.holds_as_view(iface, |_| true).is_some() => {
                    setters.push(Store::Absent(f.name.clone(), want));
                    Fill::Lacks(f.name.clone(), want)
                }
                // One a plain assignment converts both ways by making another value (an object of
                // another layout, `{ v, deep: { w } }` for `Inner` with `deep: Deep`): read and
                // written as that assignment converts it, its copies under the copy-write check
                // (`object_copies`). A dynamic one converts through `any` below.
                Some(i)
                    if self.dynamic(fields[i].1).is_none()
                        && self.dynamic(want).is_none()
                        && self.assigns(fields[i].1, want, module).is_some()
                        && self.assigns(want, fields[i].1, module).is_some() =>
                {
                    setters.push(Store::Assign(i, fields[i].1, want));
                    Fill::Assign(i, fields[i].1, want)
                }
                Some(i) if dynamic && self.converts_via_any(fields[i].1, want) => {
                    self.note_generators_of(want, None, None, (module, f.span));
                    setters.push(Store::Convert(i, fields[i].1, want));
                    Fill::Convert(i, fields[i].1, want)
                }
                _ => return None,
            };
            plan.push(fill);
        }
        Some((plan, setters))
    }

    /// The number of arguments a field of type `f` takes when it fills method `m` (whose
    /// interface arguments and implementor are `full`): its parameters are the method's first
    /// ones or wider (`Ctx::param_takes`), those past the method's may be `undefined`, it has no
    /// rest parameter, throws what the method may (anything, without a
    /// `throws` clause) and returns what a plain assignment takes as the method's result (in
    /// `module`; anything for a `void` method, `Ctx::assigns`).
    fn fn_fills_method(
        &mut self,
        f: TyId,
        m: &IfaceMethod,
        full: &[TyId],
        module: usize,
    ) -> Option<usize> {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.ty.kind(f).clone()
        else {
            return None;
        };
        // What it throws is what the method throws, unless the interface declares that.
        // A promise carries the method's errors (`slot_rejects` has seen to them).
        let throws_fit = throws == self.ty.never
            || m.throws.is_none()
            || self.ty.table.one_error.is_some()
            || self.ty.promise_payload(m.ret).is_some();
        if rest || !throws_fit || (m.rest && params.len() > m.params.len()) {
            return None;
        }
        for (k, p) in params.iter().enumerate() {
            let given = m.params.get(k).map(|g| self.subst(g.ty, full));
            if !self.param_takes(*p, given, module) {
                return None;
            }
        }
        let want = self.slot_ret(m, full);
        let fits = want == self.ty.unit || self.assigns(ret, want, module).is_some();
        fits.then_some(params.len())
    }

    /// The implementation `plan` describes (see [`Self::object_impl_plan`]).
    fn build_object_impl(
        &mut self,
        d: DefId,
        self_ty: TyId,
        iface: DefId,
        args: &[TyId],
        plan: Vec<Fill>,
        setters: Vec<Store>,
    ) -> u32 {
        let mut full = args.to_vec();
        full.push(self_ty);
        // How it stores each method, should the program write one (`iface_method_writes`).
        let nmethods = self.iface(iface).map_or(0, |i| i.methods.len());
        let mut msrcs = vec![];
        for (j, fill) in plan.iter().take(nmethods).enumerate() {
            let src = match *fill {
                Fill::Call(_, i, fn_ty, _) => (self.stores_method(iface, args, j, fn_ty))
                    .then_some(crate::iface_method_writes::MethodSrc {
                        d,
                        self_ty,
                        index: i,
                        ty: fn_ty,
                    }),
                _ => None,
            };
            msrcs.push(src);
        }
        let mut defs = vec![];
        for fill in plan {
            defs.push(match fill {
                Fill::Field(i, ty, None) => field_getter(self, d, self_ty, i, ty),
                Fill::Field(i, ty, Some(want)) => field_getter_some(self, d, self_ty, i, ty, want),
                Fill::Lacks(name, want) => self.absent_dynamic_getter(d, self_ty, &name, want),
                Fill::Absent(name, want) if self.dynamic(want).is_some() => {
                    self.absent_dynamic_getter(d, self_ty, &name, want)
                }
                Fill::Absent(name, want) => absent_getter(self, d, self_ty, &name, want),
                Fill::Convert(i, ty, want) => self.convert_getter(d, self_ty, i, ty, want),
                Fill::Layout(i, ty, want) => self.layout_getter(d, self_ty, i, ty, want),
                Fill::Assign(i, ty, want) => self.assign_getter(d, self_ty, i, ty, want),
                Fill::Setter(i, ty, borrowed) => {
                    field_setter_taking(self, d, self_ty, i, ty, borrowed)
                }
                Fill::Cell(i, v) => self.cell_getter(d, self_ty, i, v),
                Fill::Call(j, i, fn_ty, takes) => {
                    self.fn_field_slot(d, self_ty, iface, &full, (j, i, fn_ty, takes, false))
                }
                Fill::CallVia(j, i, fn_ty, takes) => {
                    let m = self.iface(iface).expect("ICE: iface").methods[j].clone();
                    let full = self.method_args(&full, &m);
                    self.fn_field_slot(d, self_ty, iface, &full, (j, i, fn_ty, takes, true))
                }
                Fill::CallOn(j, i, fn_ty) => {
                    let def = self.fn_field_slot(d, self_ty, iface, &full, (j, i, fn_ty, 0, false));
                    self.call_on_body(def, self_ty, i, fn_ty);
                    def
                }
            });
        }
        let index = self.impls.len() as u32;
        self.impls.push(ImplDef {
            ty: self_ty,
            generics: 0,
            iface,
            iface_args: args.to_vec(),
            methods: defs,
        });
        let srcs = (setters.into_iter())
            .map(|s| match s {
                Store::Field(index, ty) => SetterSrc::Field {
                    d,
                    self_ty,
                    index,
                    ty,
                },
                Store::Absent(name, ty) => SetterSrc::Method {
                    def: fixed_shape_setter(self, d, self_ty, &name, ty),
                    d,
                    name,
                },
                Store::Assign(index, ty, want) => SetterSrc::Method {
                    def: self.assign_setter(d, self_ty, index, ty, want),
                    d,
                    name: self.adt(d).expect("ICE: adt").fields[index].name.clone(),
                },
                Store::Convert(index, ty, want) => SetterSrc::Method {
                    def: self.convert_setter(d, self_ty, index, ty, want),
                    d,
                    name: self.adt(d).expect("ICE: adt").fields[index].name.clone(),
                },
                Store::Cell(index, v) => SetterSrc::Method {
                    def: self.cell_setter(d, self_ty, index, v),
                    d,
                    name: self.adt(d).expect("ICE: adt").fields[index].name.clone(),
                },
                Store::Some(index, want) => SetterSrc::Method {
                    def: some_setter(self, d, self_ty, index, want),
                    d,
                    name: self.adt(d).expect("ICE: adt").fields[index].name.clone(),
                },
            })
            .collect();
        self.note_setters(index, srcs);
        self.note_method_sources(index, msrcs);
        // The dispatch groups gain the new methods (`throws/groups.rs`).
        self.groups_gain(index);
        index
    }
}

/// Once every body is checked: the implementation of each interface a dynamic value is
/// converted to for each object type converted to `any` that fits (module docs).
pub(crate) fn make_dynamic_object_impls(cx: &mut Ctx) {
    // A target written with type parameters is each one it becomes at the sites instantiating
    // its definition (`view<number>` converts to `Box<number>`), as lowering converts there.
    let generic = std::mem::take(&mut cx.object_impls.generic_targets);
    let params = generic
        .iter()
        .any(|t| matches!(cx.ty.kind(*t), TyKind::Param(_)));
    cx.object_impls.param_fillable = params && cx.some_iface_fillable();
    if (generic.into_iter()).any(|t| cx.may_fill_generic(t)) {
        for t in crate::any_iface_sites::instantiated_conversions(cx) {
            cx.note_dyn_object_target(t);
        }
    }
    // The implementations made convert values themselves: a method whose function returns an
    // `any` converts its result to the interface's result type (`mk(): L3` filled by
    // `mk() { return inner(); }`), a new target, and an object literal they hold may be a new
    // source. Each pair is made once, until no new ones appear (#1952). A target whose type
    // arguments grew without end (`next(): N<T[]>` in `N<T>` makes `N<number[]>`, then
    // `N<number[][]>`, ...) is not made, as such a source is not (`note_dyn_object_source`):
    // converting to it stays a `TypeError`.
    let mut targets: Vec<(DefId, Vec<TyId>)> = vec![];
    let mut done: FxHashSet<(TyId, DefId, Vec<TyId>)> = FxHashSet::default();
    let mut literals = LiteralImpls::default();
    let mut scanned = 0;
    loop {
        // Before the implementations of the extensions are made: their objects' new fields.
        cx.widen_converted();
        // The object types made as an interface some value of is cast to an extension, including
        // those whose implementations the last round made.
        if !cx.object_impls.downcast_from.is_empty() {
            let from: Vec<TyId> = (cx.impls[scanned..].iter())
                .filter(|i| i.generics == 0 && cx.object_impls.downcast_from.contains(&i.iface))
                .map(|i| i.ty)
                .collect();
            scanned = cx.impls.len();
            for t in from {
                if cx.is_object_type(t) {
                    cx.note_dyn_object_source(t);
                } else if cx.widened_literal_struct(t) && !cx.object_impls.sources.contains(&t) {
                    cx.object_impls.sources.push(t);
                }
            }
        }
        for t in std::mem::take(&mut cx.object_impls.targets) {
            if !targets.contains(&t) && !cx.ty.args_too_deep(&t.1) {
                targets.push(t);
            }
        }
        let sources = cx.object_impls.sources.clone();
        let mut made_any = false;
        // The interfaces cast to an extension adding fields first: the object types implementing
        // them are widened before their implementations of the extensions are made.
        let widened_from = cx.widened_ifaces();
        let (first, rest): (Vec<_>, Vec<_>) =
            (targets.iter().cloned()).partition(|(i, _)| widened_from.contains(i));
        for (k, pass) in [first, rest].into_iter().enumerate() {
            if k == 1 && !widened_from.is_empty() {
                cx.widen_converted();
            }
            for &t in &sources {
                for (iface, args) in pass.iter().cloned() {
                    if done.insert((t, iface, args.clone())) {
                        made_any = true;
                        dynamic_object_impl(cx, &mut literals, t, iface, &args);
                    }
                }
            }
        }
        if !made_any {
            return;
        }
    }
}

/// The implementation of `iface<args>` for the object type (or literal interface value) `t`
/// held by an `any`, when it fits ([`make_dynamic_object_impls`]).
fn dynamic_object_impl(
    cx: &mut Ctx,
    literals: &mut LiteralImpls,
    t: TyId,
    iface: DefId,
    args: &[TyId],
) {
    match cx.ty.kind(t).clone() {
        TyKind::Dyn(have, from) => {
            if have != iface && cx.iface_upcast((have, &from), (iface, args)) {
                cx.generic_called.upcasts.insert((have, iface));
            } else if have != iface {
                cx.literal_iface_via_any(literals, have, iface, args);
            }
        }
        _ => {
            if cx.object_iface_impl(t, iface, args).is_none() {
                cx.object_iface_impl_of(t, iface, args, true);
            }
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    ObjectImpls {
        made, sources, seen, targets, views, generic_targets,
        param_fillable, assign_setters, kept_fns,
        throw_checks, fresh_checks, downcast_from, widen, method_values, nested_unions,
    }
}
