//! Object literals that implement an interface with methods (https://veltlang.com/docs/reference/types/ "Object
//! literals implementing interfaces"). Where such an interface is expected, a literal gives
//! each of its members:
//!
//! - a method `m(...)` as a function value (`m(x) { … }`, `m: (x) => …`), whose parameter types
//!   come from the interface's method (contextual typing);
//! - a field, or a getter method of the interface, as a value or as a getter `get f() { … }`
//!   that runs on each read;
//! - a setter method `set f(v)` as a setter in the literal;
//! - a method with a default body or an optional field may be left out.
//!
//! The value is a struct no source names (`Ctx::hidden_struct_def`), one per literal, whose
//! fields hold the values and functions, and an implementation of the interface for it
//! (`Program::impls`): each method slot calls the function in its field (or the default), and
//! each field getter slot returns the stored value or calls the getter. The literal is then an
//! interface value (`ToDyn`), as a class instance converted to it is.
//!
//! ```text
//! const t: Topic = { get size() { return n; }, publish(x) { … } }
//!   →  <Topic literal> { size: () => n, publish: (x: string) => { … } } as Topic
//! ```

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::collect::forwarders::{synth_method, Host, Target};
use crate::defs::ParamSig;
use crate::hir::{self, DefId, ExprKind as H, ImplDef, PassMode, TyId, TyKind};

/// How a literal property is written.
#[derive(Clone, Copy)]
pub(super) enum Written<'e> {
    /// `k: v`, or `{ k }` (`None`).
    Value(Option<&'e ast::Expr>),
    /// `get k() { … }`: the getter as an arrow.
    Get(&'e ast::Expr),
    /// `set k(v) { … }`: the setter as an arrow.
    Set(&'e ast::Expr),
}

/// What fills an implementation slot.
pub(super) enum Slot {
    /// The function in this field of the struct.
    Call(u32),
    /// The interface method's default body.
    Default,
    /// The value in this field of the struct (a field getter slot).
    Value(u32),
    /// A setter writing this field of the struct (`{ v: 1 }` for `get v()` and `set v(x)`).
    SetValue(u32),
    /// The generic function value in this field, called at the method's own type arguments
    /// (a generic method: `crate::generic_fns`).
    GenericCall(u32),
}

/// One interface method, with the interface's type arguments substituted.
pub(super) struct MethodSig {
    pub(super) name: String,
    pub(super) params: Vec<ParamSig>,
    pub(super) ret: TyId,
    throws: Option<TyId>,
    default: Option<DefId>,
    is_getter: bool,
    rest: bool,
    /// A generic method as the interface declares it (over its own numbering).
    raw: Option<crate::defs::IfaceMethod>,
}

/// The accessor a property is written as, if it is a getter or setter (`ast::OBJECT_GET_FN`).
pub(super) fn written(value: Option<&ast::Expr>) -> Written<'_> {
    if let Some(ast::Expr {
        kind: ast::ExprKind::Call { callee, args, .. },
        ..
    }) = value
    {
        if let (ast::ExprKind::Ident(f), [arrow]) = (&callee.kind, args.as_slice()) {
            if f.name == ast::OBJECT_GET_FN {
                return Written::Get(arrow);
            }
            if f.name == ast::OBJECT_SET_FN {
                return Written::Set(arrow);
            }
        }
    }
    Written::Value(value)
}

/// Is property `p` a getter or setter?
pub(crate) fn is_accessor(p: &ast::ObjectProp) -> Option<Span> {
    match p {
        ast::ObjectProp::KeyValue(k, v) => match written(Some(v)) {
            Written::Value(_) => None,
            _ => Some(k.span),
        },
        _ => None,
    }
}

impl FnCx<'_, '_> {
    /// The interface with methods `exp` expects an object literal to implement, and its type
    /// arguments (`None` for any other expected type, `any` and `unknown` included).
    pub(super) fn literal_iface(&self, exp: Option<TyId>) -> Option<(DefId, Vec<TyId>, TyId)> {
        let t = self.hint(exp)?;
        let TyKind::Dyn(d, args) = self.cx.ty.kind(t) else {
            return None;
        };
        if self.cx.dynamic(t).is_some() {
            return None;
        }
        self.cx.iface(*d)?;
        Some((*d, args.clone(), t))
    }

    /// An object literal implementing interface `iface<iargs>` (type `dyn_ty`); see the module
    /// docs.
    pub(super) fn iface_object(
        &mut self,
        props: &[ast::ObjectProp],
        target: (DefId, Vec<TyId>, TyId),
        span: Span,
    ) -> hir::Expr {
        // What its methods throw counts for the interface's slots until its implementation
        // exists (`Ctx::provisional_slots`).
        let mark = self.cx.provisional_slots.len();
        let h = self.iface_object_members(props, target, span);
        self.cx.provisional_slots.truncate(mark);
        h
    }

    fn iface_object_members(
        &mut self,
        props: &[ast::ObjectProp],
        (iface, iargs, dyn_ty): (DefId, Vec<TyId>, TyId),
        span: Span,
    ) -> hir::Expr {
        let diags = self.cx.diags.len();
        let Some(info) = self.cx.iface(iface) else {
            return self.error_expr(span);
        };
        let iname = info.name.clone();
        let module = self.module;
        let fields: Vec<(String, TyId, bool)> = info
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.ty, f.optional))
            .collect();
        let raw: Vec<_> = info
            .methods
            .iter()
            .map(|m| {
                (
                    m.name.clone(),
                    m.params.clone(),
                    m.ret,
                    m.throws.and_then(|t| t.ty),
                    m.default,
                    m.is_getter,
                    m.rest,
                    (!m.generics.names.is_empty()).then(|| m.clone()),
                )
            })
            .collect();
        let n_iface = info.generics.len();
        let self_ty = self.cx.ty.error;
        let mut sargs = iargs.clone();
        sargs.push(self_ty);
        let mut methods = vec![];
        for (name, params, ret, throws, default, is_getter, rest, raw) in raw {
            let params = params
                .into_iter()
                .map(|p| ParamSig {
                    ty: self.cx.subst(p.ty, &sargs),
                    ..p
                })
                .collect();
            methods.push(MethodSig {
                name,
                params,
                ret: self.cx.subst(ret, &sargs),
                throws: throws.map(|t| self.cx.subst(t, &sargs)),
                default,
                is_getter,
                rest,
                raw,
            });
        }
        let fields: Vec<(String, TyId, bool)> = fields
            .into_iter()
            .map(|(n, t, o)| (n, self.cx.subst(t, &sargs), o))
            .collect();
        let n_methods = methods.len();
        let mut slots: Vec<Option<Slot>> = (0..n_methods + fields.len()).map(|_| None).collect();
        let mut values: Vec<(String, hir::Expr)> = vec![];
        // The values that take the object as their `this` parameter (`literal_this.rs`).
        let mut this_values: Vec<bool> = vec![];
        let mut seen: Vec<String> = vec![];
        let mut ok = true;
        for p in props {
            let (key, value) = match p {
                ast::ObjectProp::KeyValue(k, v) => (k.clone(), Some(v)),
                ast::ObjectProp::Shorthand(k) => (k.clone(), None),
                ast::ObjectProp::Spread(e) => {
                    self.cx.err(
                        format!("object spread (`...x`) in an object literal implementing `{iname}` is not supported yet"),
                        e.span,
                    );
                    ok = false;
                    continue;
                }
                ast::ObjectProp::Method(f) => {
                    self.cx.err(
                        format!("this method cannot be part of an object literal implementing `{iname}`"),
                        f.sig.name.span,
                    );
                    ok = false;
                    continue;
                }
            };
            let key = self.literal_key_name(key);
            let w = written(value);
            let tag = match w {
                Written::Set(_) => format!("set {}", key.name),
                _ => key.name.clone(),
            };
            if seen.contains(&tag) {
                self.cx.err(
                    format!("duplicate member `{}` in object literal", key.name),
                    key.span,
                );
                ok = false;
                continue;
            }
            seen.push(tag.clone());
            let method = methods.iter().position(|m| m.name == tag);
            let field = fields.iter().position(|f| f.0 == key.name);
            let index = values.len() as u32;
            let takes = value.is_some_and(super::literal_this::prop_takes_this);
            if takes {
                self.cx.literal_this_ifaces.insert(iface);
            }
            match (w, method, field) {
                (Written::Set(arrow), Some(slot), _) => {
                    let m = &methods[slot];
                    let exp = self.method_fn_type(m);
                    let (h, this) = self.slot_fn(arrow, exp, (iface, slot), dyn_ty);
                    let h = self.fit_fn(h, m, this.then_some(dyn_ty));
                    values.push((format!("set {}", key.name), h));
                    slots[slot] = Some(Slot::Call(index));
                }
                (Written::Set(arrow), None, Some(fi)) => {
                    // A setter of a field: kept, and run by writes through the interface when
                    // the field reads through a getter (one written, or the one an optional
                    // field without one gets below).
                    let unit = self.cx.ty.unit;
                    let exp = self.fn_type(vec![fields[fi].1], unit, None);
                    let (h, _) = self.slot_fn(arrow, exp, (iface, n_methods + fi), dyn_ty);
                    values.push((format!("set {}", key.name), h));
                }
                (Written::Get(arrow), Some(slot), _) if methods[slot].is_getter => {
                    let m = &methods[slot];
                    let exp = self.method_fn_type(m);
                    let (h, this) = self.slot_fn(arrow, exp, (iface, slot), dyn_ty);
                    let h = self.fit_fn(h, m, this.then_some(dyn_ty));
                    values.push((key.name.clone(), h));
                    slots[slot] = Some(Slot::Call(index));
                }
                (Written::Get(arrow), None, Some(fi)) => {
                    let exp = self.fn_type(vec![], fields[fi].1, None);
                    let (h, this) = self.slot_fn(arrow, exp, (iface, n_methods + fi), dyn_ty);
                    let params = if this { vec![dyn_ty] } else { vec![] };
                    let fty = self.fn_type(params, fields[fi].1, self.fn_throws(h.ty));
                    let h = self.coerce(h, fty);
                    values.push((key.name.clone(), h));
                    slots[n_methods + fi] = Some(Slot::Call(index));
                }
                (Written::Value(v), Some(slot), _) if !methods[slot].is_getter => {
                    let m = &methods[slot];
                    // A method declared `: this` returns the literal itself.
                    if !self.literal_returns_this(&key, v, (iface, &iname)) {
                        ok = false;
                    }
                    if let Some(raw) = m.raw.clone() {
                        // A generic method: a generic function value (`generic_values.rs`),
                        // which the implementation calls at its own type arguments.
                        if v.is_some_and(super::literal_this::takes_this) {
                            self.cx.error(
                                Diagnostic::error(
                                    format!("a generic method of an object literal implementing `{iname}` cannot use `this` yet"),
                                    key.span,
                                )
                                .with_note("declare a class that implements the interface"),
                            );
                            ok = false;
                            continue;
                        }
                        let g = self.method_generic_type(&raw, n_iface, &iargs, key.span);
                        self.note_literal_params(&raw.params, v);
                        let h = self.prop_value(&key, v, Some(g), false);
                        let h = self.coerce(h, g);
                        // Its own written parameter types take what the interface's do.
                        if !self.link_literal_params(&raw.params, v, (&iname, &raw.name)) {
                            ok = false;
                        }
                        values.push((key.name.clone(), h));
                        slots[slot] = Some(Slot::GenericCall(index));
                        this_values.resize(values.len(), false);
                        continue;
                    }
                    let mut exp = self.method_fn_type(m);
                    if let Some(t) = v
                        .filter(|_| m.throws.is_none())
                        .and_then(|v| self.branches_throw(v, exp))
                    {
                        let params = m.params.iter().map(|p| p.ty).collect();
                        exp = self.fn_type_rest(params, m.ret, Some(t), m.rest);
                    }
                    self.note_literal_params(&m.params.clone(), v);
                    if let Some(v) = v {
                        self.note_iterator_site(v, iface);
                    }
                    let (h, this) = match v {
                        Some(v) => self.slot_fn(v, exp, (iface, slot), dyn_ty),
                        None => (self.slot_shorthand(&key, exp, (iface, slot)), false),
                    };
                    // Its written parameter types (known once it is checked) take what the
                    // interface's do.
                    let m = &methods[slot];
                    let (params, name) = (m.params.clone(), m.name.clone());
                    if !self.link_literal_params(&params, v, (&iname, &name)) {
                        ok = false;
                    }
                    let m = &methods[slot];
                    // A function not written here, stored as a method (`literal_this.rs`).
                    self.stored_value(&key, v, &h, false);
                    let h = self.overload_impl_results(&methods, &m.name, (h, v), key.span);
                    let h = self.fit_fn(h, m, this.then_some(dyn_ty));
                    values.push((key.name.clone(), h));
                    slots[slot] = Some(Slot::Call(index));
                }
                (Written::Value(v), Some(slot), _) => {
                    // A plain value for a getter (`size: 5` for `get size()`): the slot reads
                    // the stored value, as TypeScript allows.
                    let ret = methods[slot].ret;
                    let h = self.prop_value(&key, v, Some(ret), false);
                    let h = self.coerce(h, ret);
                    values.push((key.name.clone(), h));
                    slots[slot] = Some(Slot::Value(index));
                }
                (Written::Value(v), None, Some(fi)) => {
                    let fty = fields[fi].1;
                    let h = self.prop_value(&key, v, Some(fty), false);
                    let h = self.coerce(h, fty);
                    values.push((key.name.clone(), h));
                    slots[n_methods + fi] = Some(Slot::Value(index));
                }
                (w, _, _) => {
                    let what = match w {
                        Written::Get(_) => "a getter",
                        Written::Set(_) => "a setter",
                        Written::Value(_) => "a member",
                    };
                    self.cx.err(
                        format!("`{iname}` has no {} `{}`: an object literal implementing it may only give its members", what.trim_start_matches("a "), key.name),
                        key.span,
                    );
                    ok = false;
                }
            }
            this_values.resize(values.len(), takes);
            let stored = values.last().filter(|_| takes && ok).map(|v| v.1.ty);
            values.extend(stored.and_then(|t| self.receiver_member(&key.name, w, t)));
            this_values.resize(values.len(), false);
        }
        // An optional field given only a setter reads as `undefined` (#4000).
        let at = (iface, dyn_ty, n_methods);
        self.setter_only_getters(at, (&fields, &seen), &mut slots, &mut values, span);
        this_values.resize(values.len(), false);
        // Members left out: defaults and optional fields, else errors.
        for (slot, m) in methods.iter().enumerate() {
            if slots[slot].is_some() {
                continue;
            }
            // A plain value given for the getter: the setter writes it, as in JavaScript.
            let getter = m.name.strip_prefix("set ").and_then(|n| {
                (methods.iter().position(|g| g.is_getter && g.name == n)).and_then(|g| match slots
                    [g]
                {
                    Some(Slot::Value(j)) => Some(j),
                    _ => None,
                })
            });
            if let Some(j) = getter {
                slots[slot] = Some(Slot::SetValue(j));
            } else if m.default.is_some() {
                slots[slot] = Some(Slot::Default);
            } else if ok {
                let (what, name) = match m.name.strip_prefix("set ") {
                    Some(name) => ("setter", name),
                    None if m.is_getter => ("getter", m.name.as_str()),
                    None => ("method", m.name.as_str()),
                };
                self.cx.err(
                    format!("missing {what} `{name}` of `{iname}` in object literal"),
                    span,
                );
                ok = false;
            }
        }
        for (fi, (name, ty, optional)) in fields.iter().enumerate() {
            if slots[n_methods + fi].is_some() {
                continue;
            }
            if *optional {
                let index = values.len() as u32;
                let absent = crate::field_inference::any_partial_converted(self.cx);
                // `b?: unknown` left out: the dynamic `undefined`, as in any object literal.
                let nothing = match self.cx.dynamic(*ty) {
                    _ if absent => self.intrinsic(hir::Intrinsic::FieldAbsent, vec![], *ty, span),
                    Some(_) => self.dynamic_nothing(hir::Nothing::Undefined, *ty, span),
                    None => self.mk(H::Lit(hir::Lit::Null), *ty, span),
                };
                values.push((name.clone(), nothing));
                this_values.push(false);
                slots[n_methods + fi] = Some(Slot::Value(index));
            } else if ok {
                super::iface_object_setters::missing_field(self.cx, (name, &iname), &seen, span);
                ok = false;
            }
        }
        if !ok {
            return self.error_expr(span);
        }
        if let Some((name, h)) = values.iter().find(|(_, h)| self.cx.ty.has_error(h.ty)) {
            if self.cx.diags.len() == diags {
                // A member whose type is not known, though nothing reported why.
                let at = h.span;
                self.cx.err(
                    format!("the type of member `{name}` of this object literal implementing `{iname}` is not known; write it as a function, or give it a type"),
                    at,
                );
            }
            return self.error_expr(span);
        }
        let values = values
            .into_iter()
            .zip(this_values)
            .map(|((n, h), t)| (n, h, t))
            .collect();
        self.build_iface_object(
            iface, &iname, &iargs, dyn_ty, &methods, slots, values, module, span,
        )
    }

    /// The struct, its implementation of `iface` and the interface value (module docs).
    #[allow(clippy::too_many_arguments)] // the parts the literal was checked into
    fn build_iface_object(
        &mut self,
        iface: DefId,
        iname: &str,
        iargs: &[TyId],
        dyn_ty: TyId,
        methods: &[MethodSig],
        slots: Vec<Option<Slot>>,
        values: Vec<(String, hir::Expr, bool)>,
        module: usize,
        span: Span,
    ) -> hir::Expr {
        let (values, method_sites) = self.method_value_sites(values, methods, &slots);
        // The struct is generic over the type params its fields and the interface's arguments
        // mention (a literal in a generic function).
        let mut ps: Vec<u32> = vec![];
        for (_, h, _) in &values {
            crate::types::collect_params(&self.cx.ty, h.ty, &mut ps);
        }
        for a in iargs {
            crate::types::collect_params(&self.cx.ty, *a, &mut ps);
        }
        let map: Vec<(u32, TyId)> = ps
            .iter()
            .enumerate()
            .map(|(i, p)| (*p, self.cx.ty.param(i as u32)))
            .collect();
        let norm = |cx: &mut crate::ctx::Ctx, t: TyId| {
            cx.ty.map(t, &mut |k| match k {
                TyKind::Param(i) => map.iter().find(|(p, _)| p == i).map(|(_, t)| *t),
                _ => None,
            })
        };
        let field_tys: Vec<(String, TyId)> = values
            .iter()
            .map(|(n, h, _)| (n.clone(), norm(self.cx, h.ty)))
            .collect();
        let d =
            self.cx
                .hidden_struct_def(&format!("{iname} literal"), &field_tys, ps.len(), module);
        self.cx.literal_structs.insert(d);
        (method_sites.into_iter()).for_each(|(i, at)| self.cx.note_method_field_site(d, i, at));
        // Methods using `this` get the object itself, so it is an object (a class instance).
        if values.iter().any(|v| v.2) {
            self.cx.adt_mut(d).kind = hir::AdtKind::Class;
        }
        self.absent_apart((iface, d), &slots, methods.len());
        let own: Vec<TyId> = (0..ps.len() as u32).map(|i| self.cx.ty.param(i)).collect();
        let self_ty = self.cx.ty.intern(TyKind::Adt(d, own));
        let niargs: Vec<TyId> = iargs.iter().map(|a| norm(self.cx, *a)).collect();
        // The struct implements the interface, and so the interfaces it extends: what an
        // inherited method throws (`next(): … throws E` of `Iterator<T, E>` in an
        // `IterableIterator<T>`) is read in the struct's terms (`throws/groups.rs`).
        self.cx.adt_mut(d).implements = vec![crate::defs::Bound {
            iface,
            args: niargs.clone(),
        }];
        let mut sargs = niargs.clone();
        sargs.push(self_ty);
        let host = Host::adt(self.cx, d);
        // The implementation pushed below, through which a method using `this` gets the object
        // as an interface value.
        let impl_index = self.cx.impls.len() as u32;
        let dyn_self = self.cx.ty.intern(TyKind::Dyn(iface, niargs.clone()));
        let takes: Vec<bool> = values.iter().map(|v| v.2).collect();
        let this_of = |j: u32| takes[j as usize].then_some((dyn_self, impl_index));
        let setters = super::iface_object_setters::literal_setters(
            self.cx,
            (iface, &niargs, methods.len()),
            &slots,
            &field_tys,
            (d, self_ty, impl_index),
            &this_of,
            span,
        );
        let mut impl_methods = vec![];
        for (slot, s) in slots.into_iter().enumerate() {
            let s = s.expect("ICE: every slot of an interface literal is filled");
            let def = match (s, methods.get(slot)) {
                (Slot::Value(j), _) => {
                    let ty = field_tys[j as usize].1;
                    crate::collect::getters::field_getter(self.cx, d, self_ty, j as usize, ty)
                }
                (Slot::GenericCall(j), Some(m)) => {
                    let raw = m.raw.clone().expect("ICE: a generic slot's method");
                    let n = ps.len();
                    let own = raw.generics.len();
                    let mut map = niargs.clone();
                    map.push(self_ty);
                    let margs: Vec<TyId> =
                        (0..own).map(|k| self.cx.ty.param((n + k) as u32)).collect();
                    map.extend(margs.iter().copied());
                    let params: Vec<ParamSig> = (raw.params.iter())
                        .map(|p| {
                            let ty = self.cx.subst(p.ty, &map);
                            ParamSig {
                                ty,
                                mode: match self.cx.is_copy(ty) {
                                    true => PassMode::Copy,
                                    false => PassMode::Borrow,
                                },
                                ..p.clone()
                            }
                        })
                        .collect();
                    let ret = self.cx.subst(raw.ret, &map);
                    let mut host = host.clone();
                    host.generics
                        .names
                        .extend(raw.generics.names.iter().cloned());
                    host.generics.bounds.resize(n, vec![]);
                    for bs in &raw.generics.bounds {
                        let bs = (bs.iter())
                            .map(|b| crate::defs::Bound {
                                iface: b.iface,
                                args: b.args.iter().map(|a| self.cx.subst(*a, &map)).collect(),
                            })
                            .collect();
                        host.generics.bounds.push(bs);
                    }
                    host.generics.bounds.resize(n + own, vec![]);
                    let target = Target::GenericField {
                        index: j,
                        fn_ty: field_tys[j as usize].1,
                        margs,
                    };
                    let name = format!("{iname} literal.{}", m.name);
                    synth_method(self.cx, &host, self_ty, name, params, ret, false, target)
                }
                (Slot::GenericCall(_), None) => unreachable!("ICE: a generic slot is a method's"),
                (Slot::SetValue(j), m) => {
                    let ty = field_tys[j as usize].1;
                    let borrowed = m
                        .and_then(|m| m.params.first())
                        .is_some_and(|p| p.mode == PassMode::Borrow);
                    let setter = crate::collect::getters::field_setter_taking;
                    setter(self.cx, d, self_ty, j as usize, ty, borrowed)
                }
                (s, Some(m)) => {
                    let params: Vec<ParamSig> = m
                        .params
                        .iter()
                        .map(|p| ParamSig {
                            ty: norm(self.cx, p.ty),
                            mode: if self.cx.is_copy(p.ty) {
                                PassMode::Copy
                            } else {
                                PassMode::Borrow
                            },
                            ..p.clone()
                        })
                        .collect();
                    let ret = norm(self.cx, m.ret);
                    let rejects = match s {
                        Slot::Call(j) => {
                            self.async_slot_rejection(iface, slot, field_tys[j as usize].1)
                        }
                        _ => None,
                    };
                    let target = match s {
                        Slot::Call(j) => Target::Field {
                            index: j,
                            fn_ty: field_tys[j as usize].1,
                            this: this_of(j),
                        },
                        _ => Target::Default(
                            m.default.expect("ICE: a default slot has a default"),
                            sargs.clone(),
                        ),
                    };
                    let name = format!("{iname} literal.{}", m.name);
                    let def =
                        synth_method(self.cx, &host, self_ty, name, params, ret, false, target);
                    // An async method: the slot method awaits the value's promise when it may
                    // reject, or when another member's may (known after inference).
                    match rejects {
                        Some((r, e)) if e != self.cx.ty.never => {
                            crate::collect::forwarders::await_forwarded(self.cx, def, r, e, span);
                        }
                        Some((r, _)) => self.cx.promise_forwarders.push((def, r)),
                        None => {}
                    }
                    def
                }
                (Slot::Call(j), None) => {
                    // A field read through a getter.
                    let fty = field_tys[j as usize].1;
                    let ret = match self.cx.ty.kind(fty) {
                        TyKind::FnPtr { ret, .. } => *ret,
                        _ => fty,
                    };
                    let name = format!("{iname} {}", crate::any::FIELD_GETTER);
                    let target = Target::Field {
                        index: j,
                        fn_ty: fty,
                        this: this_of(j),
                    };
                    synth_method(self.cx, &host, self_ty, name, vec![], ret, false, target)
                }
                (Slot::Default, None) => unreachable!("ICE: a field slot has no default"),
            };
            impl_methods.push(def);
        }
        self.cx.impls.push(ImplDef {
            ty: self_ty,
            generics: ps.len() as u32,
            iface,
            iface_args: niargs,
            methods: impl_methods,
        });
        assert_eq!(
            impl_index,
            self.cx.impls.len() as u32 - 1,
            "ICE: the implementation of an object literal moved"
        );
        self.cx.note_setters(impl_index, setters);
        // The dispatch groups gain the new methods (`throws/groups.rs`): built again on next use.
        self.cx.groups = None;
        let type_args: Vec<TyId> = ps.iter().map(|p| self.cx.ty.param(*p)).collect();
        let ty = self.cx.ty.intern(TyKind::Adt(d, type_args.clone()));
        let fields = values.into_iter().map(|(_, h, _)| h).collect();
        let lit = self.mk(
            H::AdtLit {
                def: d,
                type_args,
                fields,
                converted: hir::Conversion::No,
                spread: None,
            },
            ty,
            span,
        );
        self.mk(
            H::ToDyn {
                expr: Box::new(lit),
                impl_index,
            },
            dyn_ty,
            span,
        )
    }

    /// `(params) => ret throws err` (`err` unknown: `error`, so a closure's comes from its body).
    pub(super) fn fn_type(&mut self, params: Vec<TyId>, ret: TyId, throws: Option<TyId>) -> TyId {
        self.fn_type_rest(params, ret, throws, false)
    }

    /// `fn_type`, ending in a rest parameter when `rest`.
    pub(super) fn fn_type_rest(
        &mut self,
        params: Vec<TyId>,
        ret: TyId,
        throws: Option<TyId>,
        rest: bool,
    ) -> TyId {
        let throws = throws.unwrap_or(self.cx.ty.error);
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// The function type a literal's function value for method `m` is checked against.
    fn method_fn_type(&mut self, m: &MethodSig) -> TyId {
        let params = m.params.iter().map(|p| p.ty).collect();
        // Without a `throws` clause, an async method's promise rejects with what the
        // implementations throw: unknown here as well, so the value's comes from its body.
        let ret = match (m.throws, self.cx.ty.kind(m.ret).clone()) {
            (None, TyKind::Promise(v, e)) if e == self.cx.ty.never => {
                let unknown = self.cx.ty.error;
                self.cx.ty.promise_rejecting(v, unknown)
            }
            // With one, that is what the promise rejects with (`collect::sigs::promise_throws`).
            (Some(throws), TyKind::Promise(v, e)) if e == self.cx.ty.never => {
                self.cx.ty.promise_rejecting(v, throws)
            }
            _ => m.ret,
        };
        self.fn_type_rest(params, ret, m.throws, m.rest)
    }

    /// The result type of a function value of type `t` (`None` if it is no function).
    fn fn_ret(&self, t: TyId) -> Option<TyId> {
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { ret, .. } => Some(*ret),
            _ => None,
        }
    }

    /// The result type of the function value of type `fn_ty` filling slot `slot` of `iface`,
    /// and what its promise rejects with, when the slot's method returns a promise (it is
    /// implemented by async methods, `throws/groups.rs` `Group::promise`, whose promises reject
    /// with what the group's members throw) and the value returns one.
    fn async_slot_rejection(
        &mut self,
        iface: DefId,
        slot: usize,
        fn_ty: TyId,
    ) -> Option<(TyId, TyId)> {
        let declared = self.cx.iface(iface)?.methods.get(slot)?.ret;
        self.cx.ty.promise_payload(declared)?;
        let ret = self.fn_ret(fn_ty)?;
        match self.cx.ty.kind(ret) {
            TyKind::Promise(_, e) => Some((ret, *e)),
            _ => None,
        }
    }

    /// What a function value of type `t` throws (`None` if it is no function).
    pub(super) fn fn_throws(&self, t: TyId) -> Option<TyId> {
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { throws, .. } => Some(*throws),
            _ => None,
        }
    }

    /// `h` converted to method `m`'s function type, throwing what it throws (or what `m` allows),
    /// after a `this` parameter of that type when it takes one.
    fn fit_fn(&mut self, h: hir::Expr, m: &MethodSig, this: Option<TyId>) -> hir::Expr {
        let throws = m
            .throws
            .or_else(|| self.fn_throws(h.ty))
            .unwrap_or(self.cx.ty.never);
        let params = this
            .into_iter()
            .chain(m.params.iter().map(|p| p.ty))
            .collect();
        // An async method without a clause: its promise rejects with what the value's does.
        let ret = match (m.throws, self.cx.ty.kind(m.ret).clone(), self.fn_ret(h.ty)) {
            (None, TyKind::Promise(v, e), Some(r)) if e == self.cx.ty.never => {
                match self.cx.ty.kind(r).clone() {
                    TyKind::Promise(w, f) if w == v => self.cx.ty.promise_rejecting(v, f),
                    _ => m.ret,
                }
            }
            (Some(throws), TyKind::Promise(v, e), Some(_)) if e == self.cx.ty.never => {
                self.cx.ty.promise_rejecting(v, throws)
            }
            _ => m.ret,
        };
        let t = self.fn_type_rest(params, ret, Some(throws), m.rest);
        self.coerce(h, t)
    }
}
