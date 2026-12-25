//! The sites a function type may come from ([`Ctx::site_matches`]), found by its shape: a site of
//! another number of parameters, or whose first is of another class or
//! interface, matches no value of it, and sites
//! of one type match alike. A user
//! interface with 500 components asked for each of its function types at every site, 3.8 million
//! times in a round.

use rustc_hash::FxHashMap;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// What a function type's value must have in common with it to match: the number of parameters,
/// whether the last is a rest one, and the class the first is of ([`Ctx::shape_class`]).
type Shape = (usize, bool, Option<DefId>);

/// The types of `FnSites::sites`, by what a value's type must have to match.
#[derive(Clone, Default)]
pub(crate) struct SiteIndex {
    /// How many of the sites are in here: they are only ever added to.
    pub(super) read: usize,
    /// The sites of each type, as indices, in order.
    pub(super) by_type: FxHashMap<TyId, Vec<usize>>,
    /// The function types.
    pub(super) fns: FxHashMap<Shape, Vec<TyId>>,
    /// The other types (a type parameter, which matches anything, a promise's).
    pub(super) others: Vec<TyId>,
}

impl Ctx<'_> {
    /// The sites whose type matches `used` ([`Ctx::site_matches`]), in the order they were recorded.
    pub(in crate::throws) fn sites_matching(&mut self, used: TyId) -> Vec<Span> {
        self.index_sites();
        let index = &self.fn_sites.index;
        let mut ids: Vec<usize> = (self.may_match(used).into_iter())
            .filter(|g| self.site_matches(*g, used, 0))
            .filter_map(|g| index.by_type.get(&g))
            .flatten()
            .copied()
            .collect();
        ids.sort_unstable();
        let sites = &self.fn_sites.sites;
        ids.into_iter().map(|i| sites[i].0).collect()
    }

    /// The types of the sites that may match `used`, by its shape.
    fn may_match(&self, used: TyId) -> Vec<TyId> {
        let index = &self.fn_sites.index;
        let shape = self.site_shape(used);
        // A site whose first parameter is of no class matches one that is (a type parameter).
        let any_class = shape.map(|(n, rest, _)| (n, rest, None));
        let same_class = shape.filter(|s| s.2.is_some());
        (any_class.iter().chain(&same_class))
            .filter_map(|s| index.fns.get(s))
            .flatten()
            .chain(&index.others)
            .copied()
            .collect()
    }

    /// The shape of function type `t`.
    fn site_shape(&self, t: TyId) -> Option<Shape> {
        let TyKind::FnPtr { params, rest, .. } = self.ty.kind(t) else {
            return None;
        };
        let first = params.first().and_then(|p| self.shape_class(*p));
        Some((params.len(), *rest, first))
    }

    /// The class, interface of fields or `struct` of the program that `t` is of, which matches no
    /// other type. (Std's generators match by what they give, `generator_site_matches`, and object
    /// types and unions by their parts.)
    fn shape_class(&self, t: TyId) -> Option<DefId> {
        match self.ty.kind(t) {
            TyKind::Adt(d, _) if self.adt(*d).is_some_and(|a| a.kind != AdtKind::Anon) => {
                (!self.declared_in_std(*d)).then_some(*d)
            }
            _ => None,
        }
    }

    /// Adds the sites recorded since the last question to the index.
    fn index_sites(&mut self) {
        let sites = &self.fn_sites;
        for i in sites.index.read..sites.sites.len() {
            let t = self.fn_sites.sites[i].1;
            let shape = self.site_shape(t);
            let index = &mut self.fn_sites.index;
            let ids = index.by_type.entry(t).or_default();
            if ids.is_empty() {
                match shape {
                    Some(shape) => index.fns.entry(shape).or_default().push(t),
                    None => index.others.push(t),
                }
            }
            ids.push(i);
        }
        self.fn_sites.index.read = self.fn_sites.sites.len();
    }
}

#[cfg(test)]
mod tests {
    use velt_common::FileId;

    use super::*;

    /// A call's type is compared with the sites of its own shape alone, and those of no class
    /// (a type parameter's), one time for all sites of one type; the ones found are in order.
    #[test]
    fn a_type_is_compared_with_the_sites_of_its_shape() {
        let mut cx = Ctx::new(&[], 0);
        let ty = &mut cx.ty;
        let (never, f64_, str_) = (ty.never, ty.f64, ty.str_);
        let open = ty.intern(TyKind::Param(0));
        let mut fnptr = |params: Vec<TyId>, ret: TyId, rest: bool| {
            ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws: never,
                rest,
            })
        };
        let (none, one, text) = (
            fnptr(vec![], f64_, false),
            fnptr(vec![f64_], f64_, false),
            fnptr(vec![str_], f64_, false),
        );
        let (generic, rest) = (
            fnptr(vec![open], f64_, false),
            fnptr(vec![f64_], f64_, true),
        );
        let at = |lo: u32| Span::new(FileId(0), lo, lo + 1);
        let types = [none, one, rest, text, one, generic, none, open, one];
        cx.fn_sites.sites = types.iter().zip(0..).map(|(&t, i)| (at(i), t)).collect();
        assert_eq!(cx.sites_matching(one), [1, 4, 5, 7, 8].map(at));
        assert_eq!(
            cx.may_match(one).len(),
            4,
            "of `one`, `text`, `generic`, `open`"
        );
        assert_eq!(cx.sites_matching(none), [0, 6, 7].map(at));
        assert_eq!(cx.may_match(none).len(), 2);
        // A site recorded later is found too.
        cx.fn_sites.sites.push((at(9), none));
        assert_eq!(cx.sites_matching(none), [0, 6, 7, 9].map(at));
    }
}
