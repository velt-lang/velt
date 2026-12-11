//! A view (`Ctx::field_views`, #4705, #4709) is one object at two types: the object's own, and
//! the type it was converted to through `unknown` or `any`. What a program can do with it is
//! decided here by one list of what is known to work; a program that does anything else makes no
//! views at all: it is checked again (`Assumed::no_views`, `crate::rounds`), and its conversions
//! stay what they are without views.
//!
//! **The fields** ([`Fit`]). Each field of the view's type must be:
//! - of the type of the object's, also an optional one in the view (`x?: T` of an `x: T`, or the reverse);
//! - an optional field the object lacks, which no write names;
//! - of an object type for an object type whose fields fit in turn;
//! - a function (one without properties) for another function type;
//! - a string, number or boolean for a wider type of them (`number | string`, `"a" | "b"`), or
//!   anything for an `any`.
//!
//! Any other field of another type (a record, an array, a function with properties, ...) would be
//! converted at each read, so a write into it would go to a value nothing else holds.
//!
//! **The writes.** A write to a field of the same type works as in a program without views. A
//! write to one of the others must be `c.x = v` or `c.x op= v` (or an interface's or a bound's
//! setter) of a value the object's own field takes ([`Ctx::takes_write`]). A write through a key
//! known only at run time (`c[k] = v` in a generic body), or through `any` where a value of the
//! view's type may have become one, has no such value.

use rustc_hash::FxHashSet;

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::object_copies::holds_by;
use crate::visit_ref as visit;

/// A write to a field of an object type, or to an interface's member of that name (no type).
struct Write {
    at: Option<TyId>,
    /// Empty: a key known only at run time, which may name any field.
    name: String,
    /// The type of the value stored, out of the option or the union it is wrapped in; `None`
    /// where it isn't known.
    value: Option<TyId>,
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
    /// An optional field the object lacks, which no write may name.
    Absent,
    /// Not a field a view can have.
    Unfit,
    /// A value of the one type is never one of the other: the object doesn't convert.
    Never,
}

impl Ctx<'_> {
    /// Once every body is checked: does the program write to a field in a way an object it may
    /// view can't take (module docs)? Then it is checked again with no views.
    pub(crate) fn views_refused(&mut self, assumed: &mut crate::body::lazy_std::Assumed) -> bool {
        if assumed.no_views || !self.nothing_slots || self.object_impls.views.pairs.is_empty() {
            return false;
        }
        let mut pairs = self.object_impls.views.pairs.clone();
        for &t in &self.object_impls.views.targets {
            pairs.extend(self.object_impls.sources.iter().map(|&s| (s, t)));
        }
        // Not std's own types (the `PropertyDescriptor` of the `Proxy` module).
        pairs.retain(|&(s, t)| !self.declared_by_std(s) && !self.declared_by_std(t));
        if pairs.is_empty() {
            return false;
        }
        let uses = self.view_uses();
        let mut seen = FxHashSet::default();
        let refused = (pairs.into_iter()).any(|(s, t)| self.view_refuses(s, t, &uses, &mut seen));
        assumed.no_views |= refused;
        refused
    }

    /// Is object type `t` (or the core of an optional one) an interface or a class of std? An
    /// anonymous one isn't: its definition is the first of its shape, std's or the program's.
    fn declared_by_std(&self, t: TyId) -> bool {
        match self.ty.kind(self.ty.opt_payload(t).unwrap_or(t)) {
            TyKind::Adt(d, _) => {
                std_def(self, *d) && self.adt(*d).is_some_and(|a| a.kind != AdtKind::Anon)
            }
            _ => false,
        }
    }

    /// Can a value of object type `from` not be a view at `to`, or is there a use in `uses` that
    /// such a view, or a view of a field of it, can't take (module docs)?
    fn view_refuses(
        &mut self,
        from: TyId,
        to: TyId,
        uses: &Uses,
        seen: &mut FxHashSet<(TyId, TyId)>,
    ) -> bool {
        let (from, to) = (self.view_core(from), self.view_core(to));
        if self.same_plain(from, to) || !seen.insert((from, to)) {
            return false;
        }
        let Some(fits) = self.view_fits(from, to, &mut FxHashSet::default()) else {
            return false;
        };
        let names: Vec<&str> = fits.iter().map(|f| f.0.as_str()).collect();
        let (mut parts, mut dynamic) = (vec![], None);
        for (name, have, want, fit) in &fits {
            let part = match fit {
                Fit::Same => continue,
                Fit::Unfit | Fit::Never => return true,
                Fit::Absent => &None,
                Fit::Checked(part) => part,
            };
            let hit = |n: &str| n.is_empty() || n == name;
            for w in uses.writes.iter().filter(|w| hit(&w.name)) {
                let here = match w.at {
                    None => true,
                    Some(t) if t == to => true,
                    Some(t) => (self.view_fields(t))
                        .is_some_and(|fs| fs.iter().all(|f| names.contains(&f.0.as_str()))),
                };
                let takes = |cx: &mut Self, v| cx.takes_write(*have, *want, v);
                let absent = matches!(fit, Fit::Absent);
                if here && (absent || !w.value.is_some_and(|v| takes(self, v))) {
                    return true;
                }
            }
            if uses.dynamic.iter().any(|n| hit(n))
                && *dynamic.get_or_insert_with(|| self.may_be_any(to, uses))
            {
                return true;
            }
            parts.extend(*part);
        }
        (parts.into_iter()).any(|(h, w)| self.view_refuses(h, w, uses, seen))
    }

    /// The fields of `to` with the object's and their own types, and how each fits; `None` where
    /// a value of `from` doesn't convert to `to`. `pairs`: the pairs of types compared so far
    /// (recursive types): one compared again is taken to convert.
    #[allow(clippy::type_complexity)]
    fn view_fits(
        &mut self,
        from: TyId,
        to: TyId,
        pairs: &mut FxHashSet<(TyId, TyId)>,
    ) -> Option<Vec<(String, TyId, TyId, Fit)>> {
        let (have, want) = (self.view_fields(from)?, self.view_fields(to)?);
        let mut out = vec![];
        for (name, w) in want {
            let Some(h) = have.iter().find(|h| h.0 == name).map(|h| h.1) else {
                // An object without a field the view's type requires doesn't convert to it.
                let optional = self.ty.opt_payload(w).is_some() || self.dynamic(w).is_some();
                if !optional {
                    return None;
                }
                out.push((name, w, w, Fit::Absent));
                continue;
            };
            let fit = self.view_fit(h, w, pairs);
            if matches!(fit, Fit::Never) {
                return None;
            }
            out.push((name, h, w, fit));
        }
        Some(out)
    }

    /// How a view's field of type `want` fits the object's, of type `have`.
    fn view_fit(&mut self, have: TyId, want: TyId, pairs: &mut FxHashSet<(TyId, TyId)>) -> Fit {
        if self.same_plain(have, want) {
            return Fit::Same;
        }
        let (h, w) = (self.view_core(have), self.view_core(want));
        if self.dynamic(w).is_some() {
            return Fit::Checked(None);
        }
        if self.same_plain(h, w) {
            return Fit::Checked(None);
        }
        // Functions without properties: each read gives one that calls the object's own.
        let function = |cx: &Self, t: TyId| matches!(cx.ty.kind(t), TyKind::FnPtr { .. });
        if function(self, h) && function(self, w) {
            return Fit::Checked(None);
        }
        let callable = |cx: &Self, t: TyId| cx.typeof_tag(t) == "function";
        if callable(self, h) && callable(self, w) {
            return Fit::Unfit;
        }
        if self.is_object_type(h) && self.is_object_type(w) {
            if !pairs.insert((h, w)) {
                return Fit::Checked(Some((h, w)));
            }
            return match self.view_fits(h, w, pairs) {
                // The object doesn't convert, so neither does what holds it.
                None => match w == want {
                    true => Fit::Never,
                    false => Fit::Unfit,
                },
                Some(_) => Fit::Checked(Some((h, w))),
            };
        }
        if self.dynamic(h).is_some() {
            return Fit::Unfit;
        }
        // An optional field the view's type requires: what is read may be missing.
        if h != have && w == want {
            return Fit::Unfit;
        }
        let tag = self.typeof_tag(h);
        let scalar = matches!(tag, "string" | "number" | "boolean" | "bigint");
        let members = self.union_members(w).unwrap_or_else(|| vec![w]);
        let tags: Vec<&str> = members.iter().map(|&m| self.typeof_tag(m)).collect();
        let union = self.union_members(h).is_some();
        if w == want && h == have && !union && !tags.contains(&tag) {
            return Fit::Never;
        }
        let numbers = |cx: &Self, t: TyId| !matches!(cx.ty.kind(t), TyKind::Int(_));
        let plain = members.iter().all(|&m| {
            let t = self.typeof_tag(m);
            matches!(t, "string" | "number" | "boolean" | "bigint") && numbers(self, m)
        });
        match scalar && !union && plain && numbers(self, h) && tags.contains(&tag) {
            true => Fit::Checked(None),
            false => Fit::Unfit,
        }
    }

    /// `t` without its option.
    fn view_core(&self, t: TyId) -> TyId {
        self.ty.opt_payload(t).unwrap_or(t)
    }

    /// May a value of object type `t` (or one that holds one) have become an `any`?
    fn may_be_any(&mut self, t: TyId, uses: &Uses) -> bool {
        uses.to_any.iter().any(|&x| {
            let mut is = |cx: &mut Ctx, x: TyId| {
                x == t || cx.has_type_params(x) || cx.dynamic(x).is_some() || cx.same_plain(x, t)
            };
            holds_by(self, x, &mut is, &mut FxHashSet::default())
        })
    }

    /// Does an object's field of type `have`, seen as a `want`, take a value of type `value`?
    fn takes_write(&mut self, have: TyId, want: TyId, value: TyId) -> bool {
        if self.same_plain(have, want) {
            return true;
        }
        let core = |cx: &Self, t: TyId| cx.ty.opt_payload(t).unwrap_or(t);
        let nothing = matches!(self.ty.kind(value), TyKind::Unit | TyKind::Never)
            || self.ty.opt_payload(value).is_some();
        if nothing && self.ty.opt_payload(have).is_none() {
            return false;
        }
        let (h, w, v) = (core(self, have), core(self, want), core(self, value));
        if self.same_plain(h, w) || self.same_plain(h, v) {
            return true;
        }
        // Another object: converted to the object's type, as at the cast.
        if self.is_object_type(h) && self.is_object_type(w) {
            return true;
        }
        // A string (or number, or boolean) field seen as a union of literals.
        let members = self.union_members(w).unwrap_or_else(|| vec![w]);
        matches!(
            self.ty.kind(h),
            TyKind::Str | TyKind::Bool | TyKind::Float(_)
        ) && members
            .iter()
            .all(|&m| self.lit_value(m).is_some() && self.typeof_tag(m) == self.typeof_tag(h))
    }

    /// Are `a` and `b` one type, error-set variables aside?
    fn same_plain(&mut self, a: TyId, b: TyId) -> bool {
        a == b || self.plain_type(a) == self.plain_type(b)
    }

    /// The fields of object type `t`, its type arguments put in.
    fn view_fields(&mut self, t: TyId) -> Option<Vec<(String, TyId)>> {
        let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return None;
        };
        if !self.is_object_type(t) {
            return None;
        }
        let fields = &self.adt(d)?.fields;
        let fields: Vec<_> = fields.iter().map(|f| (f.name.clone(), f.ty)).collect();
        Some(
            fields
                .into_iter()
                .map(|(n, f)| (n, self.subst(f, &args)))
                .collect(),
        )
    }

    /// What the program's own code does (module docs).
    fn view_uses(&self) -> Uses {
        let mut out = Uses::default();
        let mut scan = |e: &Expr| {
            out.writes.extend(self.field_write(e));
            if let E::ToDyn { expr, .. } = &e.kind {
                if !out.to_any.contains(&expr.ty) {
                    out.to_any.push(expr.ty);
                }
            }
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
                });
            }
        }
        out
    }

    fn field_write(&self, e: &Expr) -> Option<Write> {
        let (place, value) = match &e.kind {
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
        })
    }

    /// A call of slot `slot` of interface `iface`: a write where it is a setter.
    fn setter_write(&self, iface: DefId, slot: u32, args: &[Expr]) -> Option<Write> {
        let m = self.iface(iface)?.methods.get(slot as usize)?;
        Some(Write {
            at: None,
            name: m.name.strip_prefix("set ")?.to_string(),
            value: Some(stored(args.last()?)),
        })
    }
}

/// The type of the value `e` stores, out of the option or the union it is wrapped in.
fn stored(e: &Expr) -> TyId {
    match &e.kind {
        E::WrapSome(inner) => stored(inner),
        E::Variant { args, .. } if args.len() == 1 => stored(&args[0]),
        _ => e.ty,
    }
}
