//! An object type written in two places (`{ value?: Promise<T> }` in a function's result and in a
//! cast, `Map<K, { value?: Promise<T> }>`) is one type in TypeScript. Each `Promise<T>` in it is a
//! site of its own (`promise_sites`), so once a promise that rejects is stored through one of them,
//! the two are types whose promises reject differently. An object is shared by reference: where a
//! value of one goes to the other, what is stored through either is read through both, so the sites
//! of the two get each other's errors, and the next check has one type. As the members of a written
//! union have it (`site_twins`).

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::resolve::TyEnv;
use velt_common::Span;
use velt_syntax::ast;

/// How many places of one object type are kept, and how deep two types are compared.
const MOST_PLACES: usize = 64;
const MAX_DEPTH: u32 = 8;

/// A field: its name, whether it is optional and read-only, and its type.
type Field = (String, (bool, bool), TyId);

impl Ctx<'_> {
    /// Resolves the object type written with `fields`, and keeps the sites it resolved through as
    /// one place of the type it is.
    pub(crate) fn resolve_object_place(
        &mut self,
        fields: &[ast::ObjectTypeField],
        env: &TyEnv,
    ) -> TyId {
        if self.fn_sites.is_last() {
            return self.resolve_object(fields, env);
        }
        let outer = self.fn_sites.resolving.replace(vec![]);
        let t = self.resolve_object(fields, env);
        let own = std::mem::replace(&mut self.fn_sites.resolving, outer).unwrap_or_default();
        self.fn_sites.add_resolved(&own);
        if !own.is_empty() && !self.ty.has_error(t) {
            let places = self.fn_sites.object_places.entry(t).or_default();
            if places.len() < MOST_PLACES && !places.contains(&own) {
                places.push(own);
            }
        }
        t
    }

    /// A value of type `from` goes where `to` is expected: the object types at the same places of
    /// both that are one type but for what their promises reject with get each other's errors.
    /// True when the program is checked again with them.
    pub(crate) fn join_object_sites(&mut self, from: TyId, to: TyId) -> bool {
        if from == to || self.fn_sites.is_last() || self.fn_sites.object_places.is_empty() {
            return false;
        }
        let mut pairs = vec![];
        self.object_twins(from, to, &mut pairs, 0);
        let before = self.fn_sites.added;
        for (a, b) in pairs {
            let ys = self.places_of(b);
            for x in self.places_of(a) {
                for y in &ys {
                    if x.len() != y.len() {
                        continue;
                    }
                    for (&s, &t) in x.iter().zip(y) {
                        self.site_flow(s, t);
                        self.site_flow(t, s);
                    }
                }
            }
        }
        let grew = self.fn_sites.added != before;
        // As for the result of an overriding method (`Ctx::unify_promise_results`).
        if grew {
            self.vars_cant_say();
        }
        grew
    }

    /// The promises' sites at each place object type `t` is written, in order.
    fn places_of(&mut self, t: TyId) -> Vec<Vec<Span>> {
        let mut places = self.fn_sites.object_places.get(&t).cloned();
        for g in self.generic_places(t) {
            let more = self.fn_sites.object_places.get(&g).cloned();
            places
                .get_or_insert_default()
                .extend(more.into_iter().flatten());
        }
        let promises = |sites: Vec<Span>| -> Vec<Span> {
            (sites.into_iter())
                .filter(|s| self.is_promise_site(*s))
                .collect()
        };
        if let Some(places) = places {
            return places.into_iter().map(promises).collect();
        }
        // An interface of fields only: where it declares them.
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return vec![];
        };
        let Some(a) = self.adt(*d) else {
            return vec![];
        };
        let ranges = a.fields.iter().filter_map(|f| self.written_range(f.span));
        let sites: Vec<Span> = ranges.flat_map(|r| self.sites_within(r, 0)).collect();
        vec![promises(sites)]
    }

    /// The object types written with type parameters (`type Slot<T> = { value?: Promise<T> }`) that
    /// `t` is an instance of, in what its promises reject with too.
    fn generic_places(&mut self, t: TyId) -> Vec<TyId> {
        let mut generic: Vec<TyId> = (self.fn_sites.object_places.keys().copied())
            .filter(|&g| g != t && self.has_type_params(g) && self.site_matches(g, t, 0))
            .collect();
        generic.sort_by_key(|g| g.0);
        let want = self.canon(t);
        generic.retain(|&g| {
            let mut params = vec![];
            crate::types::collect_params(&self.ty, g, &mut params);
            let n = params.iter().max().map_or(0, |p| *p as usize + 1);
            let mut slots = vec![None; n];
            self.match_ty(g, t, &mut slots);
            let of = self.subst_known(g, &slots);
            self.canon(of) == want
        });
        generic
    }

    /// The object types at the same places of `a` and `b` that are one but for their promises'
    /// errors, into `out`.
    fn object_twins(&mut self, a: TyId, b: TyId, out: &mut Vec<(TyId, TyId)>, depth: u32) {
        let (a, b) = (self.ty.core(a).unwrap_or(a), self.ty.core(b).unwrap_or(b));
        if a == b || depth > MAX_DEPTH {
            return;
        }
        if self.is_object_type(a) && self.is_object_type(b) {
            if self.alike_but_rejections(a, b, 0) {
                out.push((a, b));
            }
            return;
        }
        let (x, y) = (self.ty.kind(a).clone(), self.ty.kind(b).clone());
        if std::mem::discriminant(&x) != std::mem::discriminant(&y) {
            return;
        }
        if let (TyKind::Adt(d, _), TyKind::Adt(e, _)) = (&x, &y) {
            if d != e {
                return;
            }
        }
        let (xs, ys) = (crate::types::children(&x), crate::types::children(&y));
        if xs.len() == ys.len() {
            for (p, q) in xs.into_iter().zip(ys) {
                self.object_twins(p, q, out, depth + 1);
            }
        }
    }

    /// Are `a` and `b` one type but for what the promises in them reject with?
    fn alike_but_rejections(&mut self, a: TyId, b: TyId, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if depth > MAX_DEPTH {
            return false;
        }
        if self.is_object_type(a) && self.is_object_type(b) {
            let (Some(fs), Some(gs)) = (self.shape_of(a), self.shape_of(b)) else {
                return false;
            };
            return fs.len() == gs.len()
                && fs.into_iter().zip(gs).all(|(f, g)| {
                    f.0 == g.0 && f.1 == g.1 && self.alike_but_rejections(f.2, g.2, depth + 1)
                });
        }
        let (x, y) = (self.ty.kind(a).clone(), self.ty.kind(b).clone());
        match (&x, &y) {
            (&TyKind::Promise(v, _), &TyKind::Promise(w, _)) => {
                return self.alike_but_rejections(v, w, depth + 1);
            }
            (TyKind::Option(_, n), TyKind::Option(_, m)) if n != m => return false,
            (TyKind::Adt(d, _), TyKind::Adt(e, _)) if d != e => return false,
            (TyKind::Array(_), TyKind::Array(_))
            | (TyKind::Tuple(_), TyKind::Tuple(_))
            | (TyKind::Map(..), TyKind::Map(..))
            | (TyKind::Option(..), TyKind::Option(..))
            | (TyKind::Adt(..), TyKind::Adt(..)) => {}
            _ => return false,
        }
        let (xs, ys) = (crate::types::children(&x), crate::types::children(&y));
        xs.len() == ys.len()
            && (xs.into_iter().zip(ys)).all(|(p, q)| self.alike_but_rejections(p, q, depth + 1))
    }

    /// The fields of object type `t`.
    fn shape_of(&mut self, t: TyId) -> Option<Vec<Field>> {
        let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return None;
        };
        let fields = self.adt(d)?.fields.clone();
        Some(
            (fields.into_iter())
                .map(|f| (f.name, (f.optional, f.readonly), self.subst(f.ty, &args)))
                .collect(),
        )
    }
}
