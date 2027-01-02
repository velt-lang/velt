//! The fields of a view (`crate::view_refusal`) that the object lacks: which of them a write
//! may add to it, and the objects that get one (#5791, `Views::extended`). And the types of the
//! fields, had or lacked, that a write can store ([`Ctx::view_writes`]).

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Fit, Known, Uses, Write};
use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

impl Ctx<'_> {
    /// Does the program write one of the fields `names` of a value of object type `t`, or, where
    /// `any` counts them, one of an interface's or of a type parameter's, which may be of `t`?
    pub(super) fn writes_one(&mut self, t: TyId, names: &[&str], uses: &Uses, any: bool) -> bool {
        (names.iter()).flat_map(|n| uses.writes_of(n)).any(|w| {
            !w.delete
                && match w.at {
                    Some(at) => at == t || self.one_type(at, t) || self.may_become(at, t),
                    None => any,
                }
        })
    }

    /// The classes of std's whose instances the program holds as `any`, itself or in what it does, and that get
    /// a field through a view at one of `casts`, at what the elements of an array or the members of a union
    /// are cast to, or at an object type within one of those ([`Self::std_refused`]).
    pub(super) fn std_sources(
        &mut self,
        casts: &[TyId],
        (uses, known): (&Uses, &mut Known),
    ) -> Vec<TyId> {
        let writes = |cx: &mut Self, known: &mut Known, t: TyId| {
            let fields = known.fields_of(cx, t).unwrap_or_default();
            let names: Vec<&str> = fields.iter().map(|f| f.0.as_str()).collect();
            known.written(cx, t, &names, uses)
        };
        let views = &self.object_impls.views;
        let casts = [casts, &views.members, &views.elements].concat();
        let mut casts = self.objects_within(casts, known);
        casts.retain(|&t| writes(self, known, t));
        if casts.is_empty() {
            return vec![];
        }
        let mut todo = crate::any_iface_sites::held_types(self);
        // An `Error` goes into an `any` as what was thrown, by a function of std's
        // (`FnCx::thrown_inside`): held as one there, by nobody's code.
        if crate::any_iface_sites::holds_thrown(self) {
            todo.extend(self.any_error());
        }
        let (mut seen, mut out) = (FxHashSet::default(), vec![]);
        while let Some(t) = todo.pop() {
            if !seen.insert(t) {
                continue;
            }
            if let Some(members) = self.union_members(t) {
                todo.extend(members);
                continue;
            }
            match self.ty.kind(t).clone() {
                TyKind::Adt(_, args) if self.declared_by_std(t) => {
                    if self.object_class(t) {
                        out.push(t);
                    }
                    todo.extend(args);
                }
                TyKind::Adt(d, ref args) if self.grows_without_end(d, args) => {}
                TyKind::Adt(d, args) => {
                    let fields = self.adt(d).map(|a| a.fields.iter().map(|f| f.ty));
                    let fields: Vec<TyId> = fields.into_iter().flatten().collect();
                    todo.extend(fields.into_iter().map(|f| self.subst(f, &args)));
                }
                TyKind::Array(e) | TyKind::Option(e, _) => todo.push(e),
                TyKind::Tuple(es) => todo.extend(es),
                TyKind::Map(k, v) => todo.extend([k, v]),
                _ => {}
            }
        }
        out.retain(|&s| (casts.iter()).any(|&t| !self.std_refused((s, t), (uses, &mut *known))));
        out.sort_unstable_by_key(|t| t.0);
        out
    }

    /// The program's object types among `todo` and within their fields.
    fn objects_within(&mut self, mut todo: Vec<TyId>, known: &mut Known) -> Vec<TyId> {
        let (mut seen, mut out) = (FxHashSet::default(), vec![]);
        while let Some(t) = todo.pop() {
            if !seen.insert(t) || self.declared_by_std(t) {
                continue;
            }
            if let Some(members) = self.union_members(t) {
                todo.extend(members);
                continue;
            }
            match self.ty.kind(t).clone() {
                TyKind::Array(e) | TyKind::Option(e, _) => todo.push(e),
                TyKind::Tuple(es) => todo.extend(es),
                TyKind::Map(_, v) => todo.push(v),
                TyKind::Adt(d, ref args) if self.grows_without_end(d, args) => out.push(t),
                _ if self.view_object(t) => {
                    out.push(t);
                    let fields = known.fields_of(self, t).unwrap_or_default();
                    todo.extend(fields.iter().map(|f| f.1));
                }
                _ => {}
            }
        }
        out
    }

    /// Is `s` a type of std's whose objects are no view at `t`: not a class that `t` has a field beside, one the
    /// program writes (a class of std's is seen as a type of the program's for that alone)?
    pub(super) fn std_refused(
        &mut self,
        (s, t): (TyId, TyId),
        (uses, known): (&Uses, &mut Known),
    ) -> bool {
        if !self.declared_by_std(s) || self.view_record(s).is_some() {
            return false;
        }
        let (s, t) = (self.view_core(s), self.view_core(t));
        let class = matches!(*self.ty.kind(s), TyKind::Adt(d, _) if crate::extra_keys::class_keeps(self, d));
        let (true, Some(have)) = (class, known.fields_of(self, s)) else {
            return true;
        };
        let want = known.fields_of(self, t).unwrap_or_default();
        let mut lacks = want.iter().filter(|w| !have.iter().any(|h| h.0 == w.0));
        !lacks.any(|w| known.written(self, t, &[&w.0], uses))
    }

    /// Is `at` an object type of a generic function (`Marked<T>`) that may be `t` where the function
    /// is instantiated?
    pub(crate) fn may_become(&self, at: TyId, t: TyId) -> bool {
        match (self.ty.kind(at), self.ty.kind(t)) {
            (TyKind::Adt(a, _), TyKind::Adt(b, _)) => {
                self.has_type_params(at) && (a == b || self.alike_anon(*a, *b))
            }
            _ => false,
        }
    }

    /// The type of the value that `w` writes to field `name` of a `to`: what `to` says of the field where a
    /// generic function writes one of a type parameter's (`m.mark = v` of an `m: Marked<T>` and a `v: T`).
    pub(super) fn written_as(
        &mut self,
        w: &Write,
        to: TyId,
        name: &str,
        known: &mut Known,
    ) -> Option<TyId> {
        let v = w.value?;
        let generic = self.has_type_params(v) && w.at.is_some_and(|t| self.may_become(t, to));
        if !generic {
            return Some(v);
        }
        let fields = known.fields_of(self, to)?;
        let want = fields.iter().find(|f| f.0 == name).map(|f| f.1);
        Some(want.map_or(v, |w| self.view_core(w)))
    }

    /// Are `a` and `b` object types without a name (`type Cache<T> = { seen?: T }`, one definition for each
    /// type argument) with the same fields by name?
    fn alike_anon(&self, a: DefId, b: DefId) -> bool {
        let anon = |d: DefId| self.adt(d).filter(|a| a.kind == AdtKind::Anon);
        let (Some(a), Some(b)) = (anon(a), anon(b)) else {
            return false;
        };
        a.fields.len() == b.fields.len()
            && (a.fields.iter()).all(|f| b.fields.iter().any(|g| g.name == f.name))
    }

    /// The pair of an object of type `s` and the type `t` cast to, of values of the types `from`: a view
    /// that adds a field is one of an object such a cast is of, and one that adds a required field, of
    /// an object whose type the cast's value says, or of one that gets the field elsewhere
    /// ([`Known::added`]). `Some(false)`: no pair; `Some(true)`: one that is no view; `None`: one to
    /// look at.
    pub(super) fn adding_pair(
        &mut self,
        (s, t): (TyId, TyId),
        from: &[Option<TyId>],
        made: &mut FxHashMap<TyId, FxHashSet<TyId>>,
        (uses, known): (&Uses, &mut Known),
    ) -> Option<bool> {
        let required = self.lacks_field_of(s, t, known)?;
        if required && from.contains(&None) && self.gets_required(s, t, (uses, &mut *known)) {
            return None;
        }
        let known: Vec<Option<TyId>> = (from.iter().copied())
            .filter(|f| !required || f.is_some())
            .collect();
        let made = !(required && known.is_empty()) && self.cast_makes(s, &known, made);
        (!made).then_some(required)
    }

    /// May an object of type `s` get each required field of `t` that it lacks elsewhere than at `t`?
    pub(super) fn gets_required(
        &mut self,
        s: TyId,
        t: TyId,
        (uses, known): (&Uses, &mut Known),
    ) -> bool {
        let s = self.view_core(s);
        let (Some(have), Some(want)) = (known.fields_of(self, s), known.fields_of(self, t)) else {
            return false;
        };
        let mut lacks = (want.iter()).filter(|w| !w.2 && !have.iter().any(|h| h.0 == w.0));
        lacks.all(|w| known.added_for(self, (s, t), &w.0, uses))
    }

    /// Does the program write each required field of `to` that the object, of type `from`, lacks
    /// (`fits`), and one of them all where it lacks them all? There, or where the object gets it
    /// elsewhere.
    pub(super) fn adds_written(
        &mut self,
        fits: &[(String, TyId, Fit)],
        (from, to): (TyId, TyId),
        (uses, known): (&Uses, &mut Known),
    ) -> bool {
        let required = |f: &&(String, TyId, Fit)| matches!(f.2, Fit::Missing { required: true });
        let lacks_all = fits.iter().all(|f| matches!(f.2, Fit::Missing { .. }));
        let all: Vec<&str> = fits.iter().map(|f| f.0.as_str()).collect();
        let mut names = fits.iter().filter(required).map(|f| f.0.as_str());
        let mut writes =
            |n: &str| known.written(self, to, &[n], uses) || known.added(self, from, n, uses);
        (!lacks_all || all.iter().any(|n| writes(n))) && names.all(writes)
    }

    /// Has object type `to` a field the object of type `from` lacks: `Some`, whether a required one?
    pub(super) fn lacks_field_of(
        &mut self,
        from: TyId,
        to: TyId,
        known: &mut Known,
    ) -> Option<bool> {
        let (have, want) = (known.fields_of(self, from)?, known.fields_of(self, to)?);
        let mut lacks = (want.iter()).filter(|w| !have.iter().any(|h| h.0 == w.0));
        let first = lacks.next()?;
        Some(!first.2 || lacks.any(|w| !w.2))
    }

    /// How a view's field of type `want` fits an object of type `from` that lacks it; `required`: it
    /// isn't optional.
    pub(super) fn missing_fit(&mut self, from: TyId, mut want: TyId, required: bool) -> Fit {
        // `x?: T | null` is an option in an option.
        while let Some(t) = self.ty.opt_payload(want) {
            want = t;
        }
        match self.keeps_added(from) && self.view_writes(want) {
            true => Fit::Missing { required },
            false => Fit::Unwritten(None),
        }
    }

    /// Does an object of type `t` keep a key its type lacks?
    pub(crate) fn keeps_added(&self, t: TyId) -> bool {
        match *self.ty.kind(t) {
            TyKind::Adt(d, _) => {
                crate::extra_keys::keeps(self, d) || crate::extra_keys::class_keeps(self, d)
            }
            _ => false,
        }
    }

    /// Those of the objects of the accepted `pairs` that a write through a view adds a field to, or one
    /// through an `any`, which the view may have become.
    pub(super) fn extended_by(
        &mut self,
        pairs: &[(TyId, TyId)],
        uses: &Uses,
        known: &mut Known,
    ) -> Vec<TyId> {
        let (mut out, mut found) = (vec![], FxHashSet::default());
        for &(from, to) in pairs {
            if found.contains(&from) {
                continue;
            }
            let fits = (self.view_fits(from, to, (&mut *known, true))).unwrap_or_default();
            let missing: Vec<&str> = (fits.iter().filter(|f| matches!(f.2, Fit::Missing { .. })))
                .map(|f| f.0.as_str())
                .collect();
            let dynamic = self.object_impls.views.added_keys.clone();
            let lacks = |n: &String| !n.is_empty() && !self.has_field(from, n);
            let through_any = dynamic.iter().any(lacks) && self.keeps_added(from);
            if through_any {
                // What is written there may be anything.
                for name in uses.dynamic.iter().filter(|n| !n.is_empty()) {
                    let typed = (known.fields_of(self, from).unwrap_or_default().iter())
                        .any(|f| f.0 == *name && self.dynamic(self.view_core(f.1)).is_none());
                    if typed {
                        known.tested.unfit_found(from, name);
                    }
                }
            }
            if through_any || self.writes_one(to, &missing, uses, true) {
                found.insert(from);
                out.push(from);
            }
        }
        out
    }

    /// Does the program copy a value of type `t` with `Object.assign`?
    pub(super) fn assigned_at(&mut self, t: TyId) -> bool {
        let assigned = self.object_impls.views.assigned.clone();
        assigned.into_iter().any(|s| {
            let s = self.view_core(s);
            s == t || self.one_type(s, t)
        })
    }

    /// Does the program spread a value of type `t` (`{ ...x }`)?
    pub(super) fn spread_at(&mut self, t: TyId) -> bool {
        let spread = self.object_impls.views.spreads.clone();
        spread.into_iter().any(|s| {
            let s = self.view_core(s);
            s == t || self.one_type(s, t)
        })
    }

    /// Can a view write a field of type `t` (velt_vir's `any_unboxable`)? Not one of a generic
    /// function, or a union with one.
    pub(super) fn view_writes(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        if let Some(members) = self.union_members(core) {
            return members.into_iter().all(|m| self.view_writes(m));
        }
        if self.dynamic(core).is_some() {
            return true;
        }
        match *self.ty.kind(core) {
            TyKind::Adt(d, _) => self.adt(d).is_some() || self.enum_info(d).is_some(),
            // An interface value: the object it holds.
            TyKind::Dyn(..) => !self.is_generic_fn(core),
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
            | TyKind::Literal(_)
            | TyKind::Unit => true,
            _ => false,
        }
    }
}
