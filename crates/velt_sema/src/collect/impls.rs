//! Phase 5: `implements` checking. For every `class/struct C implements I<args>` the class must
//! have I's fields (same name and type) and a method for every interface method without a
//! default (same parameter and return types). Each pair becomes a `hir::ImplDef` whose
//! `methods` list the implementation per interface slot (own, inherited, or I's default),
//! followed by one synthesized getter per interface field ([`getters`](super::getters)) and,
//! once the program writes through the interface, a setter per writable field
//! (`crate::iface_writes`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Diagnostic;

use super::forwarders::{synth_method, Host, Target};
use super::lookup::{lookup_method, Found};
use super::shapes::self_type;
use crate::ctx::Ctx;
use crate::defs::{Bound, IfaceMethod};
use crate::hir::{DefId, ImplDef, TyId};
use crate::iface_writes::SetterSrc;

/// `narrowed`: the entries of overrides with a narrower result (`narrow_overrides`) that wait
/// for the implementations built here, as those of implementing methods do; both are returned,
/// to be finished once the extensions' implementations are built too (`covariant::finish`).
pub(super) fn build_impls(
    cx: &mut Ctx,
    from: super::Added,
    narrowed: Vec<super::covariant::Pending>,
) -> Vec<super::covariant::Pending> {
    let adts: Vec<DefId> = (from.defs..cx.info.len() as u32)
        .map(DefId)
        .filter(|d| cx.adt(*d).is_some_and(|a| !a.implements.is_empty()))
        .collect();
    let mut getters = Getters::default();
    let mut pending = narrowed;
    for d in adts {
        let implements = cx.adt(d).expect("ICE: adt").implements.clone();
        for b in implements {
            let span = cx.adt(d).map_or(velt_common::Span::DUMMY, |a| a.span);
            if cx.refuse_known_iface(b.iface, span) {
                continue;
            }
            if let Some((imp, setters)) = check_impl(cx, d, &b, (&mut getters, &mut pending)) {
                cx.impls.push(imp);
                // A field with a getter and no setter leaves the implementation without setters.
                if let Some(setters) = setters {
                    cx.note_setters(cx.impls.len() as u32 - 1, setters);
                }
            }
        }
    }
    override_impls(cx, (&mut getters, &mut pending), from.overrides);
    pending
}

/// A class overriding a generic method of an interface that a base class implements gets an
/// implementation of its own: a call through a type-parameter bound (`s.area<U>(…)` with
/// `S extends Sh`) runs the method of the receiver's nearest implementation, statically, so
/// that must be the override (issue #1132). Generic methods have no vtable slot to dispatch
/// through instead.
fn override_impls(cx: &mut Ctx, (getters, pending): State, from: usize) {
    let built = cx.impls.len() as u32;
    let mut done: FxHashSet<(DefId, DefId)> = FxHashSet::default();
    let overrides: Vec<(DefId, String)> = cx.generic_overrides[from..].into();
    for (d, key) in overrides {
        let n = cx.adt(d).map_or(0, |a| a.generics.len());
        let self_ty = self_type(cx, d, n);
        for b in cx.adt(d).map(|a| a.implements.clone()).unwrap_or_default() {
            done.insert((d, b.iface));
        }
        let mut bounds = vec![];
        let mut cur = cx.base_of(self_ty);
        for _ in 0..64 {
            let Some(t) = cur else { break };
            let class = cx.class_of(t).map(|(c, _)| c);
            for i in 0..built {
                let imp = &cx.impls[i as usize];
                let (ty, iface) = (imp.ty, imp.iface);
                let own =
                    matches!(cx.ty.kind(ty), crate::hir::TyKind::Adt(c, _) if Some(*c) == class);
                let declares = cx.iface(iface).is_some_and(|f| {
                    f.methods
                        .iter()
                        .any(|m| m.name == key && m.generics.len() > 0)
                });
                if !own || !declares || !done.insert((d, iface)) {
                    continue;
                }
                if let Some((_, args, _)) = cx.try_impl(i, t) {
                    bounds.push(Bound { iface, args });
                }
            }
            cur = cx.base_of(t);
        }
        for b in bounds {
            if let Some((imp, setters)) = check_impl(cx, d, &b, (&mut *getters, &mut *pending)) {
                cx.impls.push(imp);
                if let Some(setters) = setters {
                    cx.note_setters(cx.impls.len() as u32 - 1, setters);
                }
            }
        }
    }
}

#[derive(Default)]
struct Getters {
    /// (type, field index) → its getter, shared by every interface that declares the field (an
    /// interface and the ones it extends).
    made: FxHashMap<(DefId, usize), DefId>,
    below: super::optional_members::Below,
}

/// What building a batch's implementations collects as it goes: the getters, and the
/// converting entries waiting for an implementation index (`super::covariant`).
type State<'s> = (&'s mut Getters, &'s mut Vec<super::covariant::Pending>);

/// One `C implements I<args>` being checked.
struct Pair<'b> {
    d: DefId,
    self_ty: TyId,
    bound: &'b Bound,
    cname: String,
    iname: String,
    span: velt_common::Span,
}

fn check_impl(
    cx: &mut Ctx,
    d: DefId,
    b: &Bound,
    (cache, pending): State,
) -> Option<(ImplDef, Option<Vec<SetterSrc>>)> {
    let a = cx.adt(d).expect("ICE: adt");
    let (n, span, cname) = (a.generics.len(), a.span, a.name.clone());
    let self_ty = self_type(cx, d, n);
    let iface = cx.iface(b.iface)?;
    let (iname, imethods) = (iface.name.clone(), iface.methods.clone());
    let pair = Pair {
        d,
        self_ty,
        bound: b,
        cname,
        iname,
        span,
    };
    let (getters, setters) = field_getters(cx, &pair, (&mut *cache, &mut *pending));
    let mut methods = vec![];
    for m in &imethods {
        methods.push(impl_method(cx, &pair, m, pending)?);
    }
    methods.extend(getters);
    let imp = ImplDef {
        ty: self_ty,
        generics: n as u32,
        iface: b.iface,
        iface_args: b.args.clone(),
        methods,
    };
    Some((imp, setters))
}

/// The class must have every interface field (same type, or for an optional one its type
/// without `undefined`); each gets a getter and a setter
/// source (`crate::iface_writes`), or the implementation gets none (`None`: a writable field
/// with a getter and no setter).
fn field_getters(
    cx: &mut Ctx,
    p: &Pair,
    (cache, pending): State,
) -> (Vec<DefId>, Option<Vec<SetterSrc>>) {
    let ifields = cx
        .iface(p.bound.iface)
        .map(|i| i.fields.clone())
        .unwrap_or_default();
    let (mut getters, mut setters) = (vec![], Some(vec![]));
    for f in ifields {
        let want = cx.subst(f.ty, &p.bound.args);
        let have = cx
            .adt(p.d)
            .and_then(|a| a.fields.iter().position(|g| g.name == f.name))
            .map(|i| (i, cx.adt(p.d).expect("ICE: adt").fields[i].ty));
        // The same type, or the same but for error-set variables (`throws::vars`), or a
        // mutable array for a read-only one (#3061): the getter gives the same array.
        let fits =
            |cx: &mut Ctx, ty: TyId| cx.same_ty(ty, want) || cx.readonly_field_fits(ty, want);
        if let Some((i, ty)) = have.filter(|(_, ty)| fits(cx, *ty)) {
            let g = match cache.made.get(&(p.d, i)) {
                Some(&g) => g,
                None => super::getters::field_getter(cx, p.d, p.self_ty, i, ty),
            };
            cache.made.insert((p.d, i), g);
            getters.push(g);
            if let Some(setters) = setters.as_mut() {
                setters.push(SetterSrc::Field {
                    d: p.d,
                    self_ty: p.self_ty,
                    index: i,
                    ty,
                });
            }
        } else if let Some((i, ty)) = have.filter(|(_, ty)| {
            f.optional
                && cx
                    .ty
                    .opt_payload(want)
                    .is_some_and(|w| cx.same_ty(*ty, w) || cx.readonly_field_fits(*ty, w))
        }) {
            // A required field provides an optional one (`x: number` for `x?: number`), as in
            // TypeScript and as for an object type (`object_ifaces`): read, it is present;
            // writing `undefined` through the interface stops with a `TypeError`.
            getters.push(super::getters::field_getter_some(
                cx, p.d, p.self_ty, i, ty, want,
            ));
            if let Some(setters) = setters.as_mut() {
                setters.push(SetterSrc::Method {
                    def: super::getters::some_setter(cx, p.d, p.self_ty, i, want),
                    d: p.d,
                    name: f.name.clone(),
                });
            }
        } else if let Some((g, set)) = accessor_slots(cx, p.d, p.self_ty, &f.name, want) {
            // A `get` (and `set`) accessor of the class provides the field (a `readonly` one
            // needs no `set`: its setter slot is used only by part writes, an error then).
            getters.push(g);
            let name = f.name.clone();
            let src = match set {
                Some(def) => Some(SetterSrc::Method { def, d: p.d, name }),
                None if f.readonly => Some(SetterSrc::GetterOnly {
                    d: p.d,
                    self_ty: p.self_ty,
                    name,
                    ty: want,
                }),
                None => None,
            };
            setters = setters.zip(src).map(|(mut v, src)| {
                v.push(src);
                v
            });
        } else if let Some((g, src)) =
            super::optional_members::slots(cx, (p.d, p.self_ty), &f, want, &mut cache.below)
        {
            getters.push(g);
            if let Some(setters) = setters.as_mut() {
                setters.push(src);
            }
        } else {
            let tn = cx.display(want);
            let (cname, iname) = (&p.cname, &p.iname);
            let mut d = Diagnostic::error(
                format!(
                    "`{cname}` must have a field `{}: {tn}` to implement `{iname}`",
                    f.name
                ),
                p.span,
            );
            let below = cache.below.declares(cx, p.d, &f.name);
            if let (true, Some(c)) = (f.optional, below.filter(|c| *c != p.d)) {
                let sub = cx.adt(c).map(|a| a.name.clone()).unwrap_or_default();
                d = d.with_note(format!(
                    "a class may leave out an optional member, but `{sub}`, which extends `{cname}`, declares `{}`, and a `{sub}` used as a `{cname}` would be read as without it: declare the member in `{cname}` too",
                    f.name
                ));
            }
            // Only read through the interface, a `readonly` field may be narrower in the class.
            let entry = match f.readonly {
                true => super::readonly_props::entry(
                    cx,
                    (p.d, p.self_ty),
                    (iname, &f.name),
                    want,
                    &d,
                    pending,
                ),
                false => None,
            };
            let Some(g) = entry else {
                cx.error(d);
                continue;
            };
            getters.push(g);
            if let Some(setters) = setters.as_mut() {
                setters.push(SetterSrc::GetterOnly {
                    d: p.d,
                    self_ty: p.self_ty,
                    name: f.name.clone(),
                    ty: want,
                });
            }
        }
    }
    (getters, setters)
}

/// The slots of field `name` (of type `want`) of an interface implemented by class `d`
/// through its accessors: the `get name()` (own or inherited), and the `set name(v)` when it
/// has one. Each dispatches virtually when it has a vtable slot, as a method does. `None`
/// when the class has no such getter.
pub(crate) fn accessor_slots(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    name: &str,
    want: TyId,
) -> Option<(DefId, Option<DefId>)> {
    // The class's own type parameters, or one instance's arguments.
    let self_args = match cx.ty.kind(self_ty) {
        crate::hir::TyKind::Adt(_, args) => args.clone(),
        _ => vec![],
    };
    let get = lookup_method(cx, d, &self_args, name)
        .filter(|f| matches!(f, Found::Class { .. }) && !f.is_static())
        .filter(|f| cx.fn_info(f.def()).is_getter)?;
    let def = get.def();
    let ret_ok = match super::ret_infer::is_pending(cx, def) {
        true => true,
        false => {
            // A mutable array for a read-only one, as a field may be (`readonly_field_fits`).
            let have = cx.subst(cx.fn_info(def).ret, &get.owner_args());
            let (have, want) = cx.result_pair(have, want);
            have == want
        }
    };
    if !ret_ok {
        return None;
    }
    let getter = accessor_slot(cx, d, self_ty, &get, name, want);
    let key = crate::defs::member_key(name, true);
    let set = lookup_method(cx, d, &self_args, &key)
        .filter(|f| matches!(f, Found::Class { .. }) && !f.is_static())
        .filter(|f| {
            let info = cx.fn_info(f.def());
            let ps: Vec<TyId> = info.params.iter().map(|p| p.ty).collect();
            ps.len() == 1 && cx.subst(ps[0], &f.owner_args()) == want
        });
    let setter = set.map(|f| accessor_slot(cx, d, self_ty, &f, &key, cx.ty.unit));
    Some((getter, setter))
}

/// The impl entry of accessor `f` (method-table key `key`): virtual through a trampoline when
/// it has a vtable slot.
pub(super) fn accessor_slot(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    f: &Found,
    key: &str,
    want: TyId,
) -> DefId {
    let def = f.def();
    cx.fn_info_mut(def).fixed_modes = true;
    match cx.vslot(d, key) {
        Some(slot) => trampoline(cx, d, self_ty, f, (slot, Some(want))),
        None => def,
    }
}

/// The implementation of interface method `m`: the class's own / inherited method (virtual
/// through a trampoline when it has a vtable slot), else the interface default.
fn impl_method(
    cx: &mut Ctx,
    p: &Pair,
    m: &IfaceMethod,
    pending: &mut Vec<super::covariant::Pending>,
) -> Option<DefId> {
    let n = cx.adt(p.d).map_or(0, |a| a.generics.len());
    let self_args: Vec<TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
    let found = lookup_method(cx, p.d, &self_args, &m.name).filter(|f| !f.is_static());
    match found {
        Some(Found::Default { def, iface, .. }) if iface == p.bound.iface => Some(def),
        Some(f @ Found::Class { .. }) => {
            let def = f.def();
            let mut full_args = p.bound.args.clone();
            full_args.push(p.self_ty);
            let mut first = None;
            let shorter = Some(&mut first);
            let owner_args = f.owner_args();
            let imp = super::covariant::Imp {
                def,
                owner_args: &owner_args,
                self_ty: p.self_ty,
            };
            let names = (m, p.iname.as_str());
            let before = cx.diags.len();
            let want =
                check_method_sig(cx, def, &owner_args, names, &full_args, Some(imp), shorter);
            let later = cx.unless_converts.take();
            this_result_impl(cx, p, m, def, before);
            cx.fn_info_mut(def).fixed_modes = true;
            // A method taking only the first parameters of the interface's: an entry with all
            // of them that calls it (`short_overrides`).
            if let (Some(take), Some(ret)) = (first, want) {
                let want: Vec<TyId> = (m.params.iter())
                    .map(|q| cx.subst(q.ty, &full_args))
                    .collect();
                let (host, method) = ((p.d, p.self_ty), (def, owner_args));
                let entry =
                    super::short_overrides::impl_entry(cx, host, method, (m, &want, ret), take);
                return Some(entry);
            }
            let slot = cx.vslot(p.d, &m.name);
            let entry = match slot {
                Some(slot) => trampoline(cx, p.d, p.self_ty, &f, (slot, want)),
                None => crate::hand_back::value_entry(cx, def),
            };
            // A result that converts to the interface's (`super::covariant`).
            let conv = want.and_then(|w| match later.is_some() {
                true => Some(super::covariant::Conv::Later(w)),
                false => super::covariant::conversion(cx, imp, w),
            });
            let Some(conv) = conv else {
                return Some(entry);
            };
            let (host, names) = ((p.d, imp), (p.iname.as_str(), m.name.as_str()));
            let entry = super::covariant::entry(cx, host, names, entry, conv, pending);
            if let Some(d) = later {
                cx.converted_results.push((entry, d));
            }
            Some(entry)
        }
        _ => {
            if let Some(def) = field_accessor(cx, p, m) {
                return Some(def);
            }
            if m.default.is_none() {
                let (cname, iname) = (&p.cname, &p.iname);
                cx.error(
                    Diagnostic::error(
                        format!(
                            "`{cname}` is missing method `{}` required by `{iname}`",
                            m.name
                        ),
                        p.span,
                    )
                    .with_label(m.span, "declared here"),
                );
            }
            m.default
        }
    }
}

/// The implementation of interface accessor `m` (`get v()` or `set v(x)`) by a field `v` of
/// the class of its type, as TypeScript allows (`class C implements T { v = 3 }`): reads or
/// writes the field.
fn field_accessor(cx: &mut Ctx, p: &Pair, m: &IfaceMethod) -> Option<DefId> {
    let (name, setter) = match m.name.strip_prefix("set ") {
        Some(n) => (n, true),
        None if m.is_getter => (m.name.as_str(), false),
        None => return None,
    };
    let mut full_args = p.bound.args.clone();
    full_args.push(p.self_ty);
    let want = match setter {
        true => cx.subst(m.params.first()?.ty, &full_args),
        false => cx.subst(m.ret, &full_args),
    };
    let fields = &cx.adt(p.d)?.fields;
    let i = fields.iter().position(|f| f.name == name)?;
    let ty = fields[i].ty;
    if !cx.same_ty(ty, want) {
        return None;
    }
    Some(match setter {
        true => {
            let borrowed = m.params.first()?.mode == crate::hir::PassMode::Borrow;
            super::getters::field_setter_taking(cx, p.d, p.self_ty, i, ty, borrowed)
        }
        false => super::getters::field_getter(cx, p.d, p.self_ty, i, ty),
    })
}

/// An interface method declared `: this` is implemented by a method returning `this`, as in
/// TypeScript (TS2416): a call through a type parameter gives the receiver itself. When the
/// signature check already reported the method (its diagnostics start at `before`), that
/// error gets the note instead of a second one.
fn this_result_impl(cx: &mut Ctx, p: &Pair, m: &IfaceMethod, def: DefId, before: usize) {
    if !crate::hand_back::iface_returns_this(cx, p.bound.iface, &m.name)
        || cx.fn_info(def).returns_this()
    {
        return;
    }
    let span = cx.fn_info(def).name_span;
    let message = format!(
        "method `{}` has a different signature than required by `{}`",
        m.name, p.iname
    );
    let note = format!(
        "TypeScript's TS2416: `{}.{}` returns `this`, the type that implements it; declare the result as `this` and return `this`",
        p.iname, m.name
    );
    let reported = cx.diags[before..].iter_mut().find(|d| {
        d.is_error() && d.message == message && d.labels.first().is_some_and(|l| l.span == span)
    });
    match reported {
        Some(d) => d.notes.push(note),
        None => cx.error(Diagnostic::error(message, span).with_note(note)),
    }
}

/// Does method `def` always mutate `this` (setters, `[Symbol.dispose]`)? Other methods start borrowing
/// `this`; mutation inference (`crate::ownership`) updates synthesized methods too.
fn mutates_this(cx: &Ctx, def: DefId) -> bool {
    cx.fn_info(def)
        .this
        .as_ref()
        .is_some_and(|t| t.mode == crate::hir::PassMode::BorrowMut)
}

/// The [`trampoline`] of method `key` of class `d`, which has a vtable slot, for an
/// implementation by `self_ty`.
pub(super) fn virtual_entry(cx: &mut Ctx, d: DefId, self_ty: TyId, key: &str) -> Option<DefId> {
    let args = match cx.ty.kind(self_ty) {
        crate::hir::TyKind::Adt(_, args) => args.clone(),
        _ => return None,
    };
    let slot = cx.vslot(d, key)?;
    let found = lookup_method(cx, d, &args, key)
        .filter(|f| matches!(f, Found::Class { .. }) && !f.is_static())?;
    Some(trampoline(cx, d, self_ty, &found, (slot, None)))
}

/// A virtually dispatching impl entry for a method with a vtable slot (a subclass instance
/// boxed as the interface still runs its override); `want` is the interface method's result,
/// used while the method's own is still being inferred.
fn trampoline(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    f: &Found,
    (slot, want): (u32, Option<TyId>),
) -> DefId {
    let def = f.def();
    let owner_args = f.owner_args();
    let (name, params, ret) = {
        let info = cx.fn_info(def);
        let short = info.name.rsplit('.').next().unwrap_or("").to_string();
        (short, info.params.clone(), info.ret)
    };
    let params = params
        .into_iter()
        .map(|mut p| {
            p.ty = cx.subst(p.ty, &owner_args);
            p.default = None;
            p
        })
        .collect();
    let ret = match want.filter(|_| super::ret_infer::is_pending(cx, def)) {
        Some(want) => want,
        None => cx.subst(ret, &owner_args),
    };
    let qual = cx.adt(d).map(|a| a.qual_name.clone()).unwrap_or_default();
    let host = Host::adt(cx, d);
    let entry = synth_method(
        cx,
        &host,
        self_ty,
        format!("{qual}.<dyn {name}>"),
        params,
        ret,
        mutates_this(cx, def),
        Target::Slot(slot),
    );
    // The slot's methods return nothing; the entry returns the receiver.
    if crate::hand_back::hands_back(cx, def) {
        crate::hand_back::return_receiver(cx, entry);
    }
    entry
}

/// Checks `def` against interface method `m`; returns `m`'s result type in the implementing
/// type's context (`None` after a mismatch of the type parameters). With `shorter`, `def` may
/// take only the first of `m`'s parameters, as TypeScript allows: how many is put there, for
/// the caller to make the entry that drops the rest (`short_overrides`).
pub(super) fn check_method_sig(
    cx: &mut Ctx,
    def: DefId,
    owner_args: &[TyId],
    (m, iname): (&IfaceMethod, &str),
    iface_args: &[TyId],
    covariant: Option<super::covariant::Imp>,
    shorter: Option<&mut Option<usize>>,
) -> Option<TyId> {
    let (ps, span, is_getter, is_generator, rest) = {
        let f = cx.fn_info(def);
        (
            f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
            f.name_span,
            f.is_getter,
            f.is_generator,
            f.rest,
        )
    };
    super::unsafe_methods::implements(cx, def, &format!("`{iname}.{}`", m.name));
    // The parameter types it writes hold what the interface's do (`throws::written_params`).
    let own: Vec<velt_common::Span> = cx.fn_info(def).params.iter().map(|p| p.span).collect();
    for (ip, op) in m.params.iter().zip(own) {
        // Unpaired, the signatures differ and the check below refuses the method.
        let _ = cx.link_written_params(ip.span, op);
    }
    let iface_args = own_generics_match(cx, def, owner_args.len(), m, iface_args, iname)?;
    let iface_args = &iface_args[..];
    let ps: Vec<TyId> = ps.into_iter().map(|t| cx.subst(t, owner_args)).collect();
    let want_ps: Vec<TyId> = m
        .params
        .iter()
        .map(|p| cx.subst(p.ty, iface_args))
        .collect();
    let want_ret = cx.subst(m.ret, iface_args);
    let name = &m.name;
    let message = format!("method `{name}` has a different signature than required by `{iname}`");
    let mut converts = false;
    // Whether the result converts is known once bodies are checked (`Conv::Later`).
    let mut later = false;
    let ret_ok = if is_generator {
        // A generator's signature keeps its result with `E = never` and a written `E` as its
        // `throws` (collect/generator_sig.rs): compare the result as written. A generator's
        // result is always written, never inferred.
        let declared = cx.fn_info(def).declared_throws;
        if declared.is_none() {
            cx.iface_generators
                .push((def, format!("{iname}.{}", m.name)));
        }
        let e = declared.and_then(|t| t.ty);
        let ret = cx.fn_info(def).ret;
        let ret = cx.with_generator_error(ret, e.unwrap_or(cx.ty.never));
        let r = cx.subst(ret, owner_args);
        // `Generator<T>` for an `Iterator<T>` or `Iterable<T>`: the table entry converts it.
        let same = cx.same_result(r, want_ret);
        converts = !same
            && covariant
                .is_some_and(|imp| super::covariant::conversion(cx, imp, want_ret).is_some());
        same || converts
    } else if promise_results_unify(cx, (def, owner_args), m, iface_args, want_ret) {
        true
    } else if covariant.is_some_and(|imp| super::covariant::conversion(cx, imp, want_ret).is_some())
    {
        // The table entry converts the result (`super::covariant`).
        converts = true;
        true
    } else {
        super::ret_infer::impl_ret(cx, (def, owner_args), want_ret, (span, message.clone()))
    };
    // A rest parameter takes the arguments one by one, an array parameter as one array.
    let rest_ok = rest == m.rest;
    // An entry that drops parameters does not convert the result too: such a method has to
    // take all of the interface's parameters.
    let first = match shorter.is_some() && !converts {
        true => super::short_overrides::implements_first(cx, (def, &ps), (m, &want_ps)),
        false => None,
    };
    let ps_ok = first.is_some() || (cx.same_params(&ps, &want_ps) && rest_ok);
    if let (false, true, None, Some(imp)) = (ret_ok, ps_ok, first, covariant) {
        later = is_getter == m.is_getter && super::covariant::converts_later(cx, imp, want_ret);
    }
    if let (Some(out), true) = (shorter, ps_ok && ret_ok && is_getter == m.is_getter) {
        *out = first;
    }
    if !ps_ok || !ret_ok {
        let mut d = Diagnostic::error(message, span);
        if !rest_ok {
            let decl = format!("`{iname}.{name}`");
            let (has, lacks) = match m.rest {
                true => (decl.as_str(), "this method"),
                false => ("this method", decl.as_str()),
            };
            d = d.with_note(format!("{has} ends in a rest parameter (`...xs: T[]`) and {lacks} does not: one takes the arguments one by one, the other one array"));
        } else if is_generator && ps_ok {
            let want = cx.display(want_ret);
            d = d.with_note(format!("declare the generator's result as `{want}`: its error type is part of the result type"));
        } else if name == "return" && ps_ok && matches!(iname, "Iterator" | "AsyncIterator") {
            // `return(): void`: an iterator's early exit returns a finished result, as in TS.
            let t = iface_args.first().map_or("T".into(), |t| cx.display(*t));
            let want = match iname {
                "Iterator" => format!("return(): IteratorResult<{t}>"),
                _ => format!("async return(): Promise<IteratorResult<{t}>>"),
            };
            d = d.with_note(format!(
                "`return()` returns a finished result, as in TypeScript: declare it `{want}` and end it with `return {{ done: true }};`"
            ));
        } else if let Some(note) =
            crate::body::defaults::applied_default_note(cx, [(def, &ps, &want_ps); 2])
        {
            d = d.with_note(note);
        } else if let Some(note) = cx.mutable_param_note(&ps, &want_ps) {
            d = d.with_note(note);
        }
        match later {
            true => cx.unless_converts = Some(d),
            false => cx.error(d),
        }
    } else if is_getter != m.is_getter {
        let what = if m.is_getter { "a getter" } else { "a method" };
        cx.err(
            format!("`{name}` must be {what} to implement `{iname}.{name}`"),
            span,
        );
    }
    Some(want_ret)
}

/// A generic interface method is implemented by a method with as many own type params and the
/// same bounds on them. Returns `iface_args` extended so the interface method's own params map
/// onto the implementing method's (`None` after reporting a mismatch).
fn own_generics_match(
    cx: &mut Ctx,
    def: DefId,
    n_owner: usize,
    m: &IfaceMethod,
    iface_args: &[TyId],
    iname: &str,
) -> Option<Vec<TyId>> {
    let f = cx.fn_info(def);
    let (span, total) = (f.name_span, f.generics.len());
    let own_bounds: Vec<Vec<Bound>> = f
        .generics
        .bounds
        .get(n_owner..)
        .unwrap_or_default()
        .to_vec();
    let own = m.generics.len();
    let name = &m.name;
    if total.saturating_sub(n_owner) != own {
        cx.err(
            format!(
                "method `{name}` must have {own} type parameter(s) to implement `{iname}.{name}`"
            ),
            span,
        );
        return None;
    }
    let mut args = iface_args.to_vec();
    args.extend((0..own as u32).map(|k| cx.ty.param(n_owner as u32 + k)));
    let want: Vec<Vec<Bound>> = m
        .generics
        .bounds
        .iter()
        .map(|bs| {
            bs.iter()
                .map(|b| Bound {
                    iface: b.iface,
                    args: b.args.iter().map(|t| cx.subst(*t, &args)).collect(),
                })
                .collect()
        })
        .collect();
    if want != own_bounds {
        cx.err(
            format!(
                "the type parameters of `{name}` must have the same bounds as in `{iname}.{name}`"
            ),
            span,
        );
        return None;
    }
    Some(args)
}

/// A method returning a `Promise<T>` implements an interface method returning one: with the
/// interface's error written out (`next(): Promise<IteratorResult<T>, E>` without `async`), or
/// without an error type, when the two reject with what either is given (`throws::promise_sites`).
fn promise_results_unify(
    cx: &mut Ctx,
    (def, owner_args): (DefId, &[TyId]),
    m: &IfaceMethod,
    iface_args: &[TyId],
    want: TyId,
) -> bool {
    let (ret, ret_span) = (cx.fn_info(def).ret, cx.fn_info(def).ret_span);
    let have_site = ret_span.and_then(|s| cx.site_in(s, ret));
    let have = cx.subst(ret, owner_args);
    // The interface method's promise error is its `throws` (`collect::sigs::promise_throws`),
    // in the implementing type's context (`AsyncIterator<T, E>.next()` rejects with its `E`).
    let want = match (cx.ty.promise_payload(want), m.throws.and_then(|t| t.ty)) {
        (Some(v), Some(e)) => {
            let e = cx.subst(e, iface_args);
            cx.ty.promise_rejecting(v, e)
        }
        _ => want,
    };
    let (have, want) = cx.result_pair(have, want);
    if have == want {
        return true;
    }
    let want_site = cx.written_promise_site(m.span, want);
    cx.unify_promise_results((have, have_site), (want, want_site))
}
