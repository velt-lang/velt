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
use super::impl_sigs::check_method_sig;
use super::lookup::{lookup_method, Found};
use super::shapes::self_type;
use crate::body::expr::converted_results::ConvertedResult;
use crate::ctx::Ctx;
use crate::defs::{is_setter_key, key_member_name, member_key, Bound, IfaceMethod};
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

/// The implementation of `b` for class or struct `d`, made after those of its `implements`
/// (`crate::synth_ifaces` `partial.rs`).
pub(crate) fn impl_of(cx: &mut Ctx, d: DefId, b: &Bound) -> Option<u32> {
    let (mut getters, mut pending) = (Getters::default(), vec![]);
    let (imp, setters) = check_impl(cx, d, b, (&mut getters, &mut pending))?;
    cx.impls.push(imp);
    let index = cx.impls.len() as u32 - 1;
    if let Some(setters) = setters {
        cx.note_setters(index, setters);
    }
    super::covariant::finish(cx, pending);
    Some(index)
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
            if let Some((_, ty)) = have {
                // `kind = "circle" as const` is a `string` until something needs the literal.
                cx.ask_literals(want, ty, p.span);
            }
            let tn = cx.display(want);
            let (cname, iname) = (&p.cname, &p.iname);
            let mut d = Diagnostic::error(
                format!(
                    "`{cname}` must have a field `{}: {tn}` to implement `{iname}`",
                    f.name
                ),
                p.span,
            );
            // A class has the members it declares, in every round.
            if have.is_none() {
                cx.settle(&d);
            }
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
    cx.fix_modes(def);
    match cx.vslot(d, key) {
        Some(slot) => trampoline(cx, d, self_ty, f, (slot, Some(want))),
        None => def,
    }
}

/// The implementation of interface method `m`: the class's own / inherited method (virtual
/// through a trampoline when it has a vtable slot), else the interface default (#7173).
fn impl_method(
    cx: &mut Ctx,
    p: &Pair,
    m: &IfaceMethod,
    pending: &mut Vec<super::covariant::Pending>,
) -> Option<DefId> {
    let n = cx.adt(p.d).map_or(0, |a| a.generics.len());
    let self_args: Vec<TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
    let mut found = lookup_method(cx, p.d, &self_args, &m.name).filter(|f| !f.is_static());
    // A default another interface gives a base class is the method of the class, which `p.bound`'s
    // doesn't change.
    if let Some(Found::Default {
        iface, implementor, ..
    }) = &found
    {
        let base = cx.class_of(*implementor).filter(|(b, _)| *b != p.d);
        if let Some((b, _)) = base.filter(|_| *iface != p.bound.iface) {
            let n = cx.adt(b).map_or(0, |a| a.generics.len());
            let args: Vec<TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
            super::default_forwarders::default_forwarder(cx, b, &args, &m.name);
            found = lookup_method(cx, p.d, &self_args, &m.name);
        }
    }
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
            cx.fix_modes(def);
            // A result that converts to the interface's (`super::covariant`).
            let conv = want.and_then(|w| match later.is_some() {
                true => Some(super::covariant::Conv::Later(w)),
                false => super::covariant::conversion(cx, imp, w),
            });
            // A method taking only the first parameters of the interface's, or wider ones: an
            // entry with the interface's that calls it (`short_overrides`).
            let (entry, imp) = if let (Some(takes), Some(want)) = (first, want) {
                let ret = match conv.is_some() {
                    true => cx.subst(cx.fn_info(def).ret, &owner_args),
                    false => want,
                };
                let want: Vec<TyId> = (m.params.iter())
                    .map(|q| cx.subst(q.ty, &full_args))
                    .collect();
                let (host, method) = ((p.d, p.self_ty), (def, owner_args.clone()));
                let e =
                    super::short_overrides::impl_entry(cx, host, method, (m, &want, ret), takes);
                let imp = super::covariant::Imp {
                    def: e,
                    owner_args: &self_args,
                    self_ty: p.self_ty,
                };
                (e, imp)
            } else {
                let entry = match cx.vslot(p.d, &m.name) {
                    Some(slot) => trampoline(cx, p.d, p.self_ty, &f, (slot, want)),
                    None => crate::hand_back::value_entry(cx, def),
                };
                (entry, imp)
            };
            let Some(conv) = conv else {
                return Some(entry);
            };
            let (host, names) = ((p.d, imp), (p.iname.as_str(), m.name.as_str()));
            let entry = super::covariant::entry(cx, host, names, entry, conv, pending);
            if let Some(unless) = later {
                cx.converted_results.push(ConvertedResult {
                    entry,
                    method: def,
                    site: cx.written_range(m.span),
                    unless,
                });
            }
            Some(entry)
        }
        _ => {
            if let Some(field) = field_accessor(cx, p, m, pending) {
                return field;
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
/// the class, as TypeScript allows (`class C implements T { v = 3 }`): reads or writes the
/// field. `None` when the class has no such field; `Some(None)`, reported, when it has another type:
/// one that is only read may be narrower.
fn field_accessor(
    cx: &mut Ctx,
    p: &Pair,
    m: &IfaceMethod,
    pending: &mut Vec<super::covariant::Pending>,
) -> Option<Option<DefId>> {
    let setter = is_setter_key(&m.name);
    if !setter && !m.is_getter {
        return None;
    }
    let name = key_member_name(&m.name);
    let fields = &cx.adt(p.d)?.fields;
    let i = fields.iter().position(|f| f.name == name)?;
    let ty = fields[i].ty;
    let mut full_args = p.bound.args.clone();
    full_args.push(p.self_ty);
    let want = match setter {
        true => cx.subst(m.params.first()?.ty, &full_args),
        false => cx.subst(m.ret, &full_args),
    };
    if cx.same_ty(ty, want) {
        return Some(Some(match setter {
            true => {
                let borrowed = m.params.first()?.mode == crate::hir::PassMode::Borrow;
                super::getters::field_setter_taking(cx, p.d, p.self_ty, i, ty, borrowed)
            }
            false => super::getters::field_getter(cx, p.d, p.self_ty, i, ty),
        }));
    }
    let other = member_key(name, !setter);
    let paired = cx
        .iface(p.bound.iface)
        .is_some_and(|i| i.methods.iter().any(|m| m.name == other));
    if setter && paired {
        // Reported for the getter, or its type is the field's and only the setter's is another.
        let getter = (cx.iface(p.bound.iface)?.methods.iter()).find(|m| m.name == other)?;
        let read = cx.subst(getter.ret, &full_args);
        if !cx.same_ty(ty, read) {
            return Some(None);
        }
    }
    let (cname, iname, tn) = (&p.cname, &p.iname, cx.display(want));
    let d = Diagnostic::error(
        format!("`{cname}` must have a field `{name}: {tn}` to implement `{iname}`"),
        p.span,
    )
    .with_label(m.span, "declared here");
    if !setter && !paired {
        let host = (p.d, p.self_ty);
        let entry = super::readonly_props::entry(cx, host, (iname, name), want, &d, pending);
        if entry.is_some() {
            return Some(entry);
        }
    }
    cx.error(d);
    Some(None)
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
            // It calls through the table, which borrows what it is given: to own it (as an async
            // method does) would only count it up and down again.
            if p.mode == crate::hir::PassMode::Owned {
                p.mode = crate::hir::PassMode::Borrow;
            }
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
