//! A view (`Ctx::field_views`, #4705, #4709) is one object at two types: the object's own, and
//! the type it was cast to through `unknown` or `any`. Which pairs of types may be such a view is
//! decided here, once every body is checked, by one list of what is known to work
//! ([`Ctx::accepted_views`]). A cast makes a view of an object of an accepted pair only; any
//! other conversion is what it is in a program without views.
//!
//! **The fields.** Each field of the view's type must be, a literal's getter counting as a field
//! of the type it returns:
//! - of the type of the object's;
//! - of an object type for an object type whose fields fit in turn, both or neither optional;
//! - an optional field of the type of the object's, which the object always has (`x?: T` of an
//!   `x: T`);
//! - an optional field the object lacks, which no write names (at least one isn't).
//!
//! A field of the object's type that a view can't write (`Ctx::view_writes`: one of a union of
//! literals, say) is one no write names either, and one of an enum, which it can't read, fits
//! none. A write to a getter without a setter is a `TypeError`: none may name one either.
//!
//! Any other field of another type would be converted at each read, so a write into it would
//! go to a value nothing else holds.
//!
//! **The writes.** A write to a field of the same type works as in a program without views. A
//! write to one of the others must store a value of the object's own field's type
//! ([`Ctx::takes_write`]): `c.x = v`, or an interface's or a bound's setter. A write through a
//! key known only at run time (`c[k] = v` in a generic body), or through `any` where a value of
//! the view's type may have become one, has no such value.
//!
//! **Copied keys.** A spread of a value of the view's type (`{ ...v }`, a rest pattern) and
//! `Object.assign` from one copy that type's fields, where Node copies the object's own keys: no
//! pair whose object has fields the type lacks is one where the program copies the keys of a
//! value of that type ([`Ctx::spread_at`]). The readers of a whole object (`Object.keys`, `in`,
//! `for...in`, `JSON.stringify`, `structuredClone`, `console.log`) read a view's object itself.
//!
//! **Frozen objects.** A view's write goes to the object through `any`, which a frozen object's
//! own writes' test doesn't see, so no pair holding a type the program freezes is one
//! ([`Ctx::may_hold_frozen`]).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::{is_setter_key, key_member_name, DefInfo};
use crate::hir::{AdtKind, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::object_copies::{holds_by, related};
use crate::visit_ref as visit;

/// A write to a field of an object type, or to an interface's member of that name (no type).
struct Write {
    at: Option<TyId>,
    /// Empty: a key known only at run time, which may name any field.
    name: String,
    /// The type of the value stored, out of the option or the union it is wrapped in; `None`
    /// where it isn't known.
    value: Option<TyId>,
    /// `delete o.f`.
    delete: bool,
}

/// What the program's own code does that a view could tell from a copy.
#[derive(Default)]
struct Uses {
    writes: Vec<Write>,
    /// The names of the fields written through `any` (empty: any name).
    dynamic: Vec<String>,
    /// The types converted to `any`.
    to_any: Vec<TyId>,
}

/// How a field of a view's type fits the object's field of that name (module docs).
enum Fit {
    /// One type: every write works as without views.
    Same,
    /// A type whose writes are checked (the two types, where both are object types).
    Checked(Option<(TyId, TyId)>),
    /// An optional field the object lacks, or a getter without a setter (its part, as in
    /// `Checked`), which no write may name.
    Unwritten(Option<(TyId, TyId)>),
    /// One type, which a view can't write yet ([`Ctx::view_writes`]): no write may name it.
    Read,
}

impl Ctx<'_> {
    /// Once every body is checked: must the program be checked again, expecting views (a pair was
    /// accepted that the bodies weren't checked for), or with none (no pair was, or one an
    /// interface's getter reads was not)?
    pub(crate) fn views_changed(&mut self, assumed: &mut crate::body::lazy_std::Assumed) -> bool {
        let views = &self.object_impls.views;
        if views.refused || !views.expected && !views.asked() {
            return false;
        }
        let (accepted, all) = self.accepted_views();
        self.object_impls.views.accepted = accepted;
        let any = !self.object_impls.views.accepted.is_empty();
        if self.object_impls.views.expected && !(any && all) {
            assumed.no_views = true;
            return true;
        }
        if any && all && !self.object_impls.views.expected {
            assumed.views = true;
            return true;
        }
        if !all {
            // The bodies weren't checked for the others either.
            self.object_impls.views.accepted.clear();
        }
        false
    }

    /// The pairs (object type, view type) a cast may make a view of: those of the types cast to
    /// and the object types converted to `any`, those the getters read, and those of their
    /// object fields. And whether every pair a getter reads is one.
    fn accepted_views(&mut self) -> (Vec<(TyId, TyId)>, bool) {
        let mut casts = self.object_impls.views.targets.clone();
        casts.extend(self.instantiated_view_targets());
        casts.retain(|&t| !self.declared_by_std(t));
        let getters = self.object_impls.views.pairs.clone();
        let mut pairs: Vec<(TyId, TyId)> = getters.clone();
        if !casts.is_empty() {
            let sources = self.view_sources();
            for &t in &casts {
                pairs.extend(sources.iter().map(|&s| (s, t)));
            }
        }
        pairs.retain(|&(s, _)| !self.declared_by_std(s));
        if pairs.is_empty() {
            return (vec![], true);
        }
        let uses = self.view_uses();
        let mut out: Vec<(TyId, TyId)> = vec![];
        let mut all = true;
        for (i, (s, t)) in pairs.into_iter().enumerate() {
            let (s, t) = (self.view_core(s), self.view_core(t));
            let getter = i < getters.len();
            if s == t || out.contains(&(s, t)) || !getter && self.one_type(s, t) {
                continue;
            }
            if getter && self.setter_stores(s, t, &uses) {
                all = false;
                continue;
            }
            let mut seen = FxHashSet::default();
            if (self.view_object(s) || self.literal_struct(s) || self.view_class(s))
                && self.view_object(t)
                && !self.may_hold_frozen(s)
                && !self.may_hold_frozen(t)
                && self.views_as(s, t, &uses, &mut seen)
            {
                let mut seen: Vec<_> = seen.into_iter().collect();
                seen.sort_unstable();
                out.extend(
                    seen.into_iter()
                        .filter(|p| !out.contains(p))
                        .collect::<Vec<_>>(),
                );
            } else {
                all &= !getter;
            }
        }
        (out, all)
    }

    /// Is object type `t` (or the core of an optional one) an interface or a class of std? An
    /// anonymous one isn't: its definition is the first of its shape, std's or the program's.
    pub(crate) fn declared_by_std(&self, t: TyId) -> bool {
        match self.ty.kind(self.ty.opt_payload(t).unwrap_or(t)) {
            TyKind::Adt(d, _) => {
                std_def(self, *d) && self.adt(*d).is_some_and(|a| a.kind != AdtKind::Anon)
            }
            _ => false,
        }
    }

    /// May an object of type `from` be a view at `to` (module docs)? `seen`: the pairs found
    /// to fit on the way (recursive types: one met again is taken to).
    fn views_as(
        &mut self,
        from: TyId,
        to: TyId,
        uses: &Uses,
        seen: &mut FxHashSet<(TyId, TyId)>,
    ) -> bool {
        let (from, to) = (self.view_core(from), self.view_core(to));
        if !seen.insert((from, to)) {
            return true;
        }
        let Some(fits) = self.view_fits(from, to) else {
            return false;
        };
        let names: Vec<&str> = fits.iter().map(|f| f.0.as_str()).collect();
        // A spread lists the type's fields, where Node lists the object's own keys.
        let more = (self.view_fields(from))
            .is_some_and(|fs| fs.iter().any(|f| !names.contains(&f.0.as_str())));
        if more && self.spread_at(to) {
            return false;
        }
        let (mut parts, mut dynamic) = (vec![], None);
        for (name, have, fit) in &fits {
            let part = match fit {
                // Nothing deletes a dynamic field through `any` yet.
                Fit::Same if self.dynamic(self.view_core(*have)).is_some() => {
                    if uses.writes.iter().any(|w| w.delete && w.name == *name) {
                        return false;
                    }
                    continue;
                }
                Fit::Same => continue,
                Fit::Read => &None,
                Fit::Checked(part) | Fit::Unwritten(part) => part,
            };
            let hit = |n: &str| n.is_empty() || n == name;
            for w in uses.writes.iter().filter(|w| hit(&w.name)) {
                let here = match w.at {
                    None => true,
                    Some(t) if t == to => true,
                    Some(t) => (self.view_fields(t))
                        .is_some_and(|fs| fs.iter().all(|f| names.contains(&f.0.as_str()))),
                };
                let never = matches!(fit, Fit::Unwritten(_) | Fit::Read);
                if here && (never || !w.value.is_some_and(|v| self.takes_write(*have, v))) {
                    return false;
                }
            }
            if uses.dynamic.iter().any(|n| hit(n))
                && *dynamic.get_or_insert_with(|| self.may_be_any(to, uses))
            {
                return false;
            }
            parts.extend(*part);
        }
        (parts.into_iter()).all(|(h, w)| self.views_as(h, w, uses, seen))
    }

    /// Does the program spread a value of type `t` (`{ ...x }`)?
    fn spread_at(&mut self, t: TyId) -> bool {
        let spread = self.object_impls.views.spreads.clone();
        spread.into_iter().any(|s| {
            let s = self.view_core(s);
            s == t || self.one_type(s, t)
        })
    }

    /// The fields of `to` with the object's types of them and how each fits; `None` where one
    /// doesn't.
    fn view_fits(&mut self, from: TyId, to: TyId) -> Option<Vec<(String, TyId, Fit)>> {
        let (have, want) = (self.view_fields(from)?, self.view_fields(to)?);
        let (mut out, mut shared) = (vec![], false);
        for (name, w, optional) in want {
            let (h, fit) = match have.iter().find(|h| h.0 == name) {
                Some(&(_, h, o)) => {
                    shared = true;
                    let fit = match self.view_fit((h, o), (w, optional))? {
                        Fit::Same if self.getter_alone(from, &name) => Fit::Unwritten(None),
                        Fit::Checked(p) if self.getter_alone(from, &name) => Fit::Unwritten(p),
                        fit => fit,
                    };
                    (h, fit)
                }
                None if optional && self.undefined_option(w) => (w, Fit::Unwritten(None)),
                None => return None,
            };
            out.push((name, h, fit));
        }
        // An object with none of the type's fields (all optional) is no object of that type.
        shared.then_some(out)
    }

    /// How a view's field of type `want` fits the object's, of type `have`, if it does.
    /// Each with whether it is optional: a field that always is there can't be deleted.
    fn view_fit(&mut self, (have, ho): (TyId, bool), (want, wo): (TyId, bool)) -> Option<Fit> {
        if self.enum_in(have) || self.enum_in(want) {
            return None;
        }
        if self.one_type(have, want) {
            return (ho == wo).then_some(match self.view_writes(have) {
                true => Fit::Same,
                false => Fit::Read,
            });
        }
        let (h, w) = (self.view_core(have), self.view_core(want));
        let optional = match (h != have, w != want) {
            (false, false) => false,
            (true, true) if ho == wo && self.ty.nothing_of(have) == self.ty.nothing_of(want) => {
                false
            }
            (false, true) if wo && !ho && self.undefined_option(want) => true,
            _ => return None,
        };
        if self.one_type(h, w) {
            return optional.then_some(match self.view_writes(have) {
                true => Fit::Checked(None),
                false => Fit::Read,
            });
        }
        let h = match self.view_object(h) || self.view_class(h) {
            true => h,
            false => self.literal_object(h)?,
        };
        (self.view_object(w)).then_some(Fit::Checked(Some((h, w))))
    }

    /// Is `t` (or its payload) an enum, or a union with one: nothing reads such a field through
    /// `any` yet?
    fn enum_in(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        match self.union_members(core) {
            Some(members) => members.into_iter().any(|m| self.enum_in(m)),
            None => match *self.ty.kind(core) {
                TyKind::Adt(d, _) => self.enum_info(d).is_some(),
                _ => false,
            },
        }
    }

    /// Can a view write a field of type `t` (velt_vir's `any_unboxable`)? Not one of an
    /// interface, or a union with a literal or one.
    fn view_writes(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        if let Some(members) = self.union_members(core) {
            return members.into_iter().all(|m| self.view_writes(m));
        }
        if self.dynamic(core).is_some() {
            return true;
        }
        match *self.ty.kind(core) {
            TyKind::Adt(d, _) => self.adt(d).is_some(),
            TyKind::Bool
            | TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Str
            | TyKind::Symbol
            | TyKind::Array(_)
            | TyKind::Tuple(_)
            | TyKind::FnPtr { .. }
            | TyKind::Promise(..)
            | TyKind::Never
            | TyKind::Unit => true,
            _ => false,
        }
    }

    /// Is `t` a `T | undefined` (an optional field's type), `T` no `null` either?
    fn undefined_option(&self, t: TyId) -> bool {
        self.ty.nothing_of(t) == Some(crate::hir::Nothing::Undefined)
            && self.ty.nothing_of(self.view_core(t)).is_none()
    }

    /// `t` without its option.
    fn view_core(&self, t: TyId) -> TyId {
        self.ty.opt_payload(t).unwrap_or(t)
    }

    /// May a value of object type `t` (or one that holds one) have become an `any`?
    fn may_be_any(&mut self, t: TyId, uses: &Uses) -> bool {
        uses.to_any.iter().any(|&x| {
            let mut is = |cx: &mut Ctx, x: TyId| x == t || cx.same_plain(x, t);
            holds_by(self, x, &mut is, &mut FxHashSet::default())
        })
    }

    /// May a value of type `t`, or one it holds, be one the program froze?
    fn may_hold_frozen(&mut self, t: TyId) -> bool {
        let frozen = self.object_impls.views.frozen.clone();
        if frozen.is_empty() {
            return false;
        }
        let mut is = |cx: &mut Ctx, x: TyId| {
            (frozen.iter()).any(|&f| related(cx, x, f) || cx.one_type(x, f))
        };
        holds_by(self, t, &mut is, &mut FxHashSet::default())
    }

    /// Does the program store a value that may be of type `to`, which an object's field of type
    /// `from` can't hold as it is, into a field of an interface, whose object's field it may be?
    fn setter_stores(&mut self, from: TyId, to: TyId, uses: &Uses) -> bool {
        // The fields the getters read that the source assigns: other setter calls are those of
        // the accessors made for implementations.
        let mut fields = self.object_impls.views.fields.clone();
        let noted = &self.object_impls.views.writes;
        fields.retain(|f| {
            noted
                .iter()
                .any(|(at, n, any)| at.is_none() && !any && n == f)
        });
        let stores = |w: &&Write| w.at.is_none() && fields.contains(&w.name);
        uses.writes.iter().filter(stores).any(|w| match w.value {
            Some(v) if !self.has_type_params(v) => {
                let v = self.view_core(v);
                self.one_type(v, to) && !self.one_type(v, from)
            }
            Some(_) => true,
            None => false,
        })
    }

    /// Is a value of type `value` one an object's field of type `have` holds as it is?
    fn takes_write(&mut self, have: TyId, value: TyId) -> bool {
        self.one_type(have, value)
    }

    /// Are `a` and `b` one type once lowered, so that a value of one is a value of the other?
    pub(crate) fn one_type(&mut self, a: TyId, b: TyId) -> bool {
        if self.same_plain(a, b) {
            return true;
        }
        let twins = self.readonly_twins.clone();
        let mut cache = FxHashMap::default();
        let mut erased = |t: TyId| crate::readonly::erase_ty(&mut self.ty, &twins, &mut cache, t);
        let (a, b) = (erased(a), erased(b));
        self.one_shape(a, b, &mut vec![])
    }

    /// Are erased types `a` and `b` one, anonymous object types by their fields? Not by their
    /// canonical types: making one of a shape the program has none of changes how the types
    /// made before it are lowered. `seen`: the pairs being compared (recursive types).
    fn one_shape(&mut self, a: TyId, b: TyId, seen: &mut Vec<(TyId, TyId)>) -> bool {
        if a == b || seen.contains(&(a, b)) {
            return true;
        }
        let (ka, kb) = (self.ty.kind(a).clone(), self.ty.kind(b).clone());
        seen.push((a, b));
        let never = self.ty.never;
        let children = |k: &TyKind| {
            let mut out = vec![];
            let k = crate::types::map_children(k, &mut |x| {
                out.push(x);
                never
            });
            (k, out)
        };
        let ((sa, ca), (sb, cb)) = (children(&ka), children(&kb));
        let same = match (&ka, &kb) {
            _ if sa == sb => ca
                .into_iter()
                .zip(cb)
                .all(|(x, y)| self.one_shape(x, y, seen)),
            (TyKind::Adt(d, x), TyKind::Adt(e, y)) => {
                match (self.shape_fields(*d, x), self.shape_fields(*e, y)) {
                    (Some(x), Some(y)) if x.len() == y.len() => x
                        .into_iter()
                        .zip(y)
                        .all(|(x, y)| (x.0, x.2) == (y.0, y.2) && self.one_shape(x.1, y.1, seen)),
                    _ => false,
                }
            }
            _ => false,
        };
        seen.pop();
        same
    }

    /// Are `a` and `b` one type, error-set variables aside?
    fn same_plain(&mut self, a: TyId, b: TyId) -> bool {
        a == b || self.plain_type(a) == self.plain_type(b)
    }

    /// The types of the objects converted to `any`: those noted, a literal with accessors as
    /// the type of its object ([`Self::literal_object`]), also where its function is
    /// instantiated.
    fn view_sources(&mut self) -> Vec<TyId> {
        let mut sources = self.object_impls.sources.clone();
        sources.extend(self.object_impls.views.classes.iter().copied());
        let literal = |cx: &Self, t: TyId| matches!(cx.ty.kind(t), TyKind::Dyn(..));
        if sources
            .iter()
            .any(|&t| literal(self, t) && self.has_type_params(t))
        {
            let held = crate::any_iface_sites::held_types(self);
            let held = held.into_iter().filter(|&t| literal(self, t));
            sources.extend(held.filter(|t| !sources.contains(t)).collect::<Vec<_>>());
        }
        (sources.into_iter())
            .filter_map(|t| match literal(self, t) {
                true => self.literal_object(t),
                false => Some(t),
            })
            .collect()
    }

    /// The type of the object an `any` made of a `t` holds, where `t` is the own interface of
    /// an object literal with accessors (`body::expr::literal_iface`): the hidden struct of the
    /// one literal that makes such values.
    fn literal_object(&mut self, t: TyId) -> Option<TyId> {
        let TyKind::Dyn(i, args) = self.ty.kind(t).clone() else {
            return None;
        };
        if !self.literal_ifaces.contains(&i) || self.has_type_params(t) {
            return None;
        }
        let mut made: Vec<DefId> = (self.literal_structs.iter().copied())
            .filter(|&d| {
                self.adt(d)
                    .is_some_and(|a| a.implements.iter().any(|b| b.iface == i))
            })
            .collect();
        made.sort_unstable_by_key(|d| d.0);
        let [d] = made.as_slice() else {
            return None;
        };
        let a = self.adt(*d)?;
        let bound = a.implements.iter().find(|b| b.iface == i)?;
        // The struct's type parameters, as the interface's arguments name them.
        let own: Option<Vec<TyId>> = (0..a.generics.names.len() as u32)
            .map(|k| {
                let at = |b: &TyId| matches!(self.ty.kind(*b), TyKind::Param(p) if *p == k);
                args.get(bound.args.iter().position(at)?).copied()
            })
            .collect();
        Some(self.ty.intern(TyKind::Adt(*d, own?)))
    }

    /// Is `t` the hidden struct of an object literal with accessors?
    fn literal_struct(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(d, _) if self.literal_structs.contains(d))
            && !self.has_type_params(t)
    }

    /// Is `t` a class of the program's, whose instances an object type may be a view of?
    fn view_class(&self, t: TyId) -> bool {
        let class = self.class_of(t).map(|c| c.0);
        class.is_some_and(|d| !std_def(self, d)) && !self.has_type_params(t)
    }

    /// The classes from `t` to its last base.
    fn class_chain(&mut self, t: TyId) -> Vec<TyId> {
        let mut out = vec![t];
        while let Some(base) = self.base_of(out[out.len() - 1]) {
            if out.contains(&base) {
                break;
            }
            out.push(base);
        }
        out
    }

    /// The accessors and methods of class `t` that another class of its chain does not hide:
    /// each member's name, and the types of its getter and of its setter's parameter.
    fn class_members(&mut self, t: TyId) -> Vec<(String, Option<TyId>, Option<TyId>)> {
        let mut out: Vec<(String, Option<TyId>, Option<TyId>)> = vec![];
        for c in self.class_chain(t) {
            let Some((d, args)) = self.class_of(c) else {
                break;
            };
            let Some(a) = self.adt(d) else { break };
            let mut own: Vec<(String, DefId)> = (a.methods.iter())
                .filter(|(_, m)| !m.is_static)
                .map(|(k, m)| (k.clone(), m.def))
                .collect();
            own.sort();
            let mut here: Vec<(String, Option<TyId>, Option<TyId>)> = vec![];
            for (key, def) in own {
                let name = key_member_name(&key).to_string();
                let f = self.fn_info(def);
                let (get, set) = match (is_setter_key(&key), f.is_getter) {
                    (true, _) => (None, f.params.last().map(|p| p.ty)),
                    (false, true) => (Some(f.ret), None),
                    (false, false) => (None, None),
                };
                let mut put = |t: Option<TyId>| t.map(|t| self.subst(t, &args));
                let (get, set) = (put(get), put(set));
                match here.iter_mut().find(|m| m.0 == name) {
                    Some(m) => (m.1, m.2) = (m.1.or(get), m.2.or(set)),
                    None => here.push((name, get, set)),
                }
            }
            here.retain(|m| !out.iter().any(|o| o.0 == m.0));
            out.extend(here);
        }
        out
    }

    /// The properties of class `t`, as [`Self::view_fields`] gives an object type's: its fields
    /// and accessors, a method or any other member as a `never`.
    fn class_fields(&mut self, t: TyId) -> Vec<(String, TyId, bool)> {
        let mut out: Vec<(String, TyId, bool)> = vec![];
        if let Some((d, args)) = self.class_of(t) {
            let fields: Vec<_> = (self.adt(d).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| (f.name.clone(), f.ty, f.optional)))
                .collect();
            out.extend(
                fields
                    .into_iter()
                    .map(|(n, f, o)| (n, self.subst(f, &args), o)),
            );
        }
        for (name, get, set) in self.class_members(t) {
            if out.iter().any(|f| f.0 == name) {
                continue;
            }
            let ty = match (get, set) {
                (Some(g), Some(s)) if !self.one_type(g, s) => self.ty.never,
                (Some(g), _) => g,
                (None, _) => self.ty.never,
            };
            out.push((name, ty, false));
        }
        out
    }

    /// Is `name` a getter without a setter of class `t`, or of the literal with accessors that
    /// makes objects of type `t`? A write to it is a `TypeError`.
    fn getter_alone(&mut self, t: TyId, name: &str) -> bool {
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return false;
        };
        let d = *d;
        if self.view_class(t) {
            let field = |a: &crate::defs::AdtInfo| a.fields.iter().any(|f| f.name == name);
            return !self.adt(d).is_some_and(field)
                && (self.class_members(t).iter())
                    .any(|m| m.0 == name && m.1.is_some() && m.2.is_none());
        }
        let d = &d;
        if !self.literal_structs.contains(d) {
            return false;
        }
        let iface = (self.adt(*d))
            .and_then(|a| a.implements.first())
            .and_then(|b| self.iface(b.iface));
        iface.is_some_and(|i| {
            let has = |setter: bool| {
                (i.methods.iter()).any(|m| match m.name.strip_prefix("set ") {
                    Some(n) => setter && n == name,
                    None => !setter && m.is_getter && m.name == name,
                })
            };
            has(false) && !has(true)
        })
    }

    /// The properties of the literal with accessors whose hidden struct is `d<args>`, as
    /// [`Self::view_fields`] gives an object type's: its fields, and its getters by what they
    /// return. A property no field stands for (a method, a setter alone, or one that takes another
    /// type than the getter returns) is a `never`, which fits nothing.
    fn literal_fields(&mut self, d: DefId, args: &[TyId]) -> Option<Vec<(String, TyId, bool)>> {
        let bound = self.adt(d)?.implements.first()?.clone();
        let i = self.iface(bound.iface)?;
        let mut out: Vec<(String, TyId, bool)> = (i.fields.iter())
            .map(|f| (f.name.clone(), f.ty, f.optional))
            .collect();
        let mut setters = vec![];
        for m in &i.methods {
            match m.name.strip_prefix("set ") {
                Some(n) => setters.push((n.to_string(), m.params.first().map(|p| p.ty))),
                None if m.is_getter => out.push((m.name.clone(), m.ret, false)),
                None => out.push((m.name.clone(), self.ty.never, false)),
            }
        }
        for (name, takes) in setters {
            let same = (out.iter().position(|f| f.0 == name))
                .filter(|&k| takes.is_some_and(|t| self.one_type(t, out[k].1)));
            if same.is_none() {
                out.retain(|f| f.0 != name);
                out.push((name, self.ty.never, false));
            }
        }
        let iargs: Vec<TyId> = (bound.args.iter()).map(|&a| self.subst(a, args)).collect();
        for f in &mut out {
            f.1 = self.subst(f.1, &iargs);
        }
        Some(out)
    }

    /// The fields of object type `t`, its type arguments put in, and which are optional.
    fn view_fields(&mut self, t: TyId) -> Option<Vec<(String, TyId, bool)>> {
        let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return None;
        };
        if self.literal_structs.contains(&d) {
            return self.literal_fields(d, &args);
        }
        if self.view_class(t) {
            return Some(self.class_fields(t));
        }
        if !self.is_object_type(t) {
            return None;
        }
        let fields = &self.adt(d)?.fields;
        let fields: Vec<_> = (fields.iter())
            .map(|f| (f.name.clone(), f.ty, f.optional))
            .collect();
        Some(
            fields
                .into_iter()
                .map(|(n, f, o)| (n, self.subst(f, &args), o))
                .collect(),
        )
    }

    /// What the program's own code does (module docs).
    fn view_uses(&mut self) -> Uses {
        let mut out = Uses::default();
        if self.object_impls.views.writes.iter().any(|w| w.2) {
            // The setters made for an implementation convert a value through an `any` nothing sees.
            let setters = self.object_impls.assign_setters.clone();
            out.to_any = crate::any_iface_sites::held_types_but(self, &setters);
        }
        let mut scan = |e: &Expr| {
            out.writes.extend(self.field_write(e));
        };
        for (i, d) in self.defs.iter().enumerate() {
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            match d {
                Some(Def::Fn(f)) => visit::exprs(&f.body.block, &mut scan),
                Some(Def::Global(g)) => visit::exprs_in(&g.init, &mut scan),
                _ => {}
            }
        }
        for (i, info) in self.info.iter().enumerate() {
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            match info {
                DefInfo::Global(g) => {
                    if let Some(init) = &g.init {
                        visit::exprs_in(init, &mut scan);
                    }
                }
                DefInfo::Adt(a) => {
                    for e in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        visit::exprs_in(e, &mut scan);
                    }
                }
                _ => {}
            }
        }
        let mut known: FxHashSet<String> = out.writes.iter().map(|w| w.name.clone()).collect();
        for (at, name, dynamic) in &self.object_impls.views.writes {
            if *dynamic {
                if !out.dynamic.contains(name) {
                    out.dynamic.push(name.clone());
                }
            } else if known.insert(name.clone()) {
                // Noted as a write, in a form the scan doesn't read.
                out.writes.push(Write {
                    at: *at,
                    name: name.clone(),
                    value: None,
                    delete: false,
                });
            }
        }
        out
    }

    fn field_write(&self, e: &Expr) -> Option<Write> {
        let back = || self.object_impls.views.write_backs.contains(&e.span);
        let (place, value) = match &e.kind {
            E::Call { .. } if back() => return None,
            E::Assign { place, value } => (place, stored(value)),
            E::CompoundAssign { place, .. } => (place, place.ty),
            E::Call {
                callee: Callee::Dyn { slot, .. },
                args,
            } => {
                let TyKind::Dyn(i, _) = self.ty.kind(args.first()?.ty) else {
                    return None;
                };
                return self.setter_write(*i, *slot, args);
            }
            E::Call {
                callee: Callee::ParamMethod { iface, slot, .. },
                args,
            } => return self.setter_write(*iface, *slot, args),
            _ => return None,
        };
        let mut place = &**place;
        while let E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) =
            &place.kind
        {
            place = x;
        }
        let E::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let mut t = base.ty;
        while let Some(inner) = match self.ty.kind(t) {
            TyKind::Option(inner, _) | TyKind::Shared(inner) => Some(*inner),
            _ => None,
        } {
            t = inner;
        }
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return None;
        };
        if !self.is_object_type(t) {
            return None;
        }
        let name = self.adt(*d)?.fields.get(*index as usize)?.name.clone();
        Some(Write {
            at: Some(t),
            name,
            value: Some(value),
            delete: matches!(&e.kind, E::Assign { value, .. } if absent(value)),
        })
    }

    /// A call of slot `slot` of interface `iface`: a write where it is a setter.
    fn setter_write(&self, iface: DefId, slot: u32, args: &[Expr]) -> Option<Write> {
        let (i, slot) = (self.iface(iface)?, slot as usize);
        let name = match i.methods.get(slot) {
            Some(m) => m.name.strip_prefix("set ")?.to_string(),
            // A field's (`Ctx::setter_slot`).
            None => {
                let field = slot.checked_sub(i.methods.len() + i.fields.len())?;
                i.fields.get(field)?.name.clone()
            }
        };
        Some(Write {
            at: None,
            name,
            value: Some(stored(args.last()?)),
            delete: false,
        })
    }
}

/// Is `e` what `delete o.f` stores?
fn absent(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::FieldAbsent),
            ..
        }
    )
}

/// The type of the value `e` stores, out of the option or the union it is wrapped in.
fn stored(e: &Expr) -> TyId {
    match &e.kind {
        E::WrapSome(inner) => stored(inner),
        E::Variant { args, .. } if args.len() == 1 => stored(&args[0]),
        _ => e.ty,
    }
}
