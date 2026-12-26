//! Types that name themselves and are one type but for their names (#6357): `type W = number |
//! ((x: number) => W)` and `type V = number | ((x: number) => V)`, or two interfaces whose
//! methods return their own. TypeScript compares them by structure, a pair met again inside
//! itself taken as equal. Converting one to the other part by part has no end (the wrapper of
//! the function converts its result, which holds that function), and would make another
//! function or object than the one stored. So a value of one is a value of the other as it is
//! ([`Ctx::one_recursive`]), and lowering has one type for the two ([`seeds`], `crate::union_layouts::plan`).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::readonly::erase_ty;
use crate::types::Types;

/// How many pairs of types one comparison looks at, at most.
const MOST_PAIRS: u32 = 4096;

/// How many conversions of functions between types that name themselves nest, at most: ones that
/// grow in themselves (`F<T> = () => F<T[]>`) meet no pair twice. Any others end by themselves.
const MOST_NESTED: usize = 24;

/// How many of those are made inside one, at most, however they nest: each level may convert the next
/// more than once (a trial, then the conversion; two methods), which doubles them per level.
const MOST_INSIDE: u32 = 512;

/// What the checks of bodies note about types that name themselves.
#[derive(Clone, Default)]
pub(crate) struct Recursive {
    /// The unions and object types a value was converted between as it is.
    pub(crate) same: Vec<(TyId, TyId)>,
    /// The function conversions being made: from, to, and whether both types name themselves.
    pub(crate) wrapping: Vec<(TyId, TyId, bool)>,
    /// How many between types that name themselves are around the one being made.
    pub(crate) deep: usize,
    /// How many of those were started inside the outermost.
    pub(crate) inside: u32,
    /// The pairs that didn't convert inside the outermost: no other way to them tries again.
    pub(crate) refused: FxHashSet<(TyId, TyId)>,
    /// The patterns and types being matched around the one being matched (`Ctx::match_ty`).
    pub(crate) matching: Vec<(TyId, TyId)>,
}

/// One comparison.
#[derive(Default)]
struct Pairs {
    /// The pairs compared, or being compared, and found equal so far.
    met: Vec<(TyId, TyId)>,
    /// One was met again inside itself.
    cycle: bool,
    /// The object types and unions both hold in one place.
    shared: Vec<TyId>,
    /// The function types equal but for what they throw, or reject with.
    throws: Vec<(TyId, TyId)>,
    steps: u32,
}

impl Ctx<'_> {
    /// Are `a` and `b` two types that name themselves and are equal but for their names? Then a
    /// value of `a` is one of `b` from here on.
    pub(crate) fn one_recursive(&mut self, a: TyId, b: TyId) -> bool {
        let mut p = Pairs::default();
        if a == b || !self.equal_parts(a, b, &mut p) {
            return false;
        }
        // Down to a type that names itself: `{ next: T } | string` for a `T` that is that union.
        let shared = std::mem::take(&mut p.shared);
        let names = p.cycle || shared.into_iter().any(|t| self.holds_itself(t));
        if !names || !self.one_throws(&p.throws) {
            return false;
        }
        for pair in p.met {
            if !self.recursive.same.contains(&pair) {
                self.recursive.same.push(pair);
            }
        }
        true
    }

    /// The functions of each pair throw one set from the next check on; true when they do in
    /// this one. A type that names itself keeps the error-set variables in it unsolved, so with
    /// variables the program is checked again with their sets.
    fn one_throws(&mut self, pairs: &[(TyId, TyId)]) -> bool {
        if pairs.is_empty() {
            return true;
        }
        let mut vars = false;
        for &(a, b) in pairs {
            vars |= self.mentions_err_var(a) || self.mentions_err_var(b);
        }
        if vars {
            self.fn_sites.var_sets.unsupported = true;
            return true;
        }
        if !self.fn_sites.is_last() {
            let sites = |cx: &Self, t: TyId| -> Vec<velt_common::Span> {
                let of = cx.fn_sites.sites.iter().filter(|(_, g)| *g == t);
                of.map(|(s, _)| *s).collect()
            };
            for &(a, b) in pairs {
                let (from, to) = (sites(self, a), sites(self, b));
                for (&x, &y) in from.iter().flat_map(|x| to.iter().map(move |y| (x, y))) {
                    self.site_flow(x, y);
                    self.site_flow(y, x);
                }
            }
        }
        false
    }

    fn equal_parts(&mut self, a: TyId, b: TyId, p: &mut Pairs) -> bool {
        if a == b {
            if matches!(self.ty.kind(a), TyKind::Adt(..)) && !p.shared.contains(&a) {
                p.shared.push(a);
            }
            return true;
        }
        if p.met.contains(&(a, b)) {
            p.cycle = true;
            return true;
        }
        p.steps += 1;
        if p.steps > MOST_PAIRS {
            return false;
        }
        let (ka, kb) = (self.ty.kind(a), self.ty.kind(b));
        match (ka, kb) {
            (TyKind::Adt(d, x), TyKind::Adt(e, y)) if d != e => {
                // Only types without arguments: lowering has a generic one per use.
                if !x.is_empty() || !y.is_empty() {
                    return false;
                }
                let (d, e) = (*d, *e);
                let mark = (p.met.len(), p.cycle, p.throws.len());
                p.met.push((a, b));
                let same = match (self.union_members(a), self.union_members(b)) {
                    (Some(x), Some(y)) => self.equal_members(&x, y, p),
                    (None, None) => self.equal_fields(d, e, p),
                    _ => false,
                };
                if !same {
                    // What was found equal may rest on this pair.
                    p.met.truncate(mark.0);
                    p.cycle = mark.1;
                    p.throws.truncate(mark.2);
                }
                same
            }
            _ if std::mem::discriminant(ka) != std::mem::discriminant(kb) => false,
            _ => {
                let ((sa, ea, ca), (sb, eb, cb)) =
                    (self.parts_but_errors(a), self.parts_but_errors(b));
                if sa != sb || !(ca.into_iter().zip(cb)).all(|(x, y)| self.equal_parts(x, y, p)) {
                    return false;
                }
                if ea != eb {
                    p.throws.push((a, b));
                }
                true
            }
        }
    }

    /// Is each of the members `xs` equal to one of `ys`, and no two to the same?
    fn equal_members(&mut self, xs: &[TyId], mut ys: Vec<TyId>, p: &mut Pairs) -> bool {
        // A union still being resolved has no members yet.
        !xs.is_empty()
            && xs.len() == ys.len()
            && xs.iter().all(|&x| {
                let mark = (p.met.len(), p.cycle, p.throws.len());
                let found = ys.iter().position(|&y| {
                    let same = self.equal_parts(x, y, p);
                    if !same {
                        p.met.truncate(mark.0);
                        p.cycle = mark.1;
                        p.throws.truncate(mark.2);
                    }
                    same
                });
                found.map(|i| ys.swap_remove(i)).is_some()
            })
    }

    /// Are `d` and `e` object types of the same fields, in order?
    fn equal_fields(&mut self, d: DefId, e: DefId, p: &mut Pairs) -> bool {
        let fields = |cx: &Self, d: DefId| {
            let object = cx.adt(d).filter(|a| {
                a.kind == crate::hir::AdtKind::Anon || cx.field_only_of.contains_key(&d)
            })?;
            let presence = |f| crate::anon::has_presence(&cx.ty, object.kind, f);
            let of = object.fields.iter();
            Some(
                of.map(|f| (f.name.clone(), f.optional, presence(f), f.ty))
                    .collect::<Vec<_>>(),
            )
        };
        let (Some(x), Some(y)) = (fields(self, d), fields(self, e)) else {
            return false;
        };
        x.len() == y.len()
            && (x.into_iter().zip(y))
                .all(|(f, g)| (f.0, f.1, f.2) == (g.0, g.1, g.2) && self.equal_parts(f.3, g.3, p))
    }

    /// The kind of `t` with `never` for its parts, what it throws and rejects with when it is a
    /// function type, and the other parts.
    fn parts_but_errors(&mut self, t: TyId) -> (TyKind, [Option<TyId>; 2], Vec<TyId>) {
        let never = self.ty.never;
        let mut k = self.ty.kind(t).clone();
        let mut errors = [None, None];
        if let TyKind::FnPtr { ret, throws, .. } = &mut k {
            let rejects = self.rejection_error(*ret);
            if rejects.is_some() {
                *ret = self.with_rejection_error(*ret, never);
            }
            errors = [Some(std::mem::replace(throws, never)), rejects];
        }
        let mut out = vec![];
        let shape = crate::types::map_children(&k, &mut |x| {
            out.push(x);
            never
        });
        (shape, errors, out)
    }

    /// Is `t` a union or an object type that holds itself?
    pub(crate) fn names_itself(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Option(p, _) => self.names_itself(*p),
            TyKind::Adt(d, _) if self.union_def(t).is_none() => {
                self.is_object_type(t) && self.reaches_itself(*d)
            }
            // `string | { next: T }` for a `T` that is that union names itself in a member.
            TyKind::Adt(d, _) => {
                let object = |p: &TyId| self.union_def(*p).is_none() && self.names_itself(*p);
                self.recursive_unions.values().any(|u| *u == Some(t))
                    || self.recursive_union_insts.values().any(|u| *u == t)
                    || self.union_payloads(*d).iter().any(object)
            }
            _ => false,
        }
    }

    /// Is `t`, or a type written in it, one that names itself (`(x: number) => W`)?
    pub(crate) fn holds_itself(&self, t: TyId) -> bool {
        (self.ty).any_in(t, &mut |x, _| self.names_itself(x))
    }

    /// Starts converting a function of type `from` to `to` by a wrapper; false when that is
    /// being done already around it (the wrapper would hold itself), was found not to convert, or
    /// has no end in sight. [`Self::wrapped_fn`] ends it.
    pub(crate) fn wraps_fn(&mut self, from: TyId, to: TyId) -> bool {
        if self.recursive.wrapping.is_empty() {
            self.recursive.inside = 0;
            self.recursive.refused.clear();
        }
        let pair = (from, to);
        let open = (self.recursive.wrapping.iter()).any(|w| (w.0, w.1) == pair);
        if open || self.recursive.refused.contains(&pair) {
            return false;
        }
        let recursive = self.holds_itself(from) && self.holds_itself(to);
        let r = &mut self.recursive;
        if recursive {
            r.inside += 1;
            if r.deep >= MOST_NESTED || r.inside > MOST_INSIDE {
                return false;
            }
        }
        r.deep += usize::from(recursive);
        r.wrapping.push((from, to, recursive));
        true
    }

    /// Ends the conversion [`Self::wraps_fn`] started last; `made`: there is a wrapper.
    pub(crate) fn wrapped_fn(&mut self, made: bool) {
        let r = &mut self.recursive;
        if let Some((from, to, recursive)) = r.wrapping.pop() {
            r.deep -= usize::from(recursive);
            if !made {
                r.refused.insert((from, to));
            }
        }
    }

    /// [`Self::unify_parts`] of two unions of values: their type arguments, or each member with
    /// the one it is but for its variables (`(() => number) | { run: () => number }` written
    /// twice), wherever that is in the other's order.
    pub(super) fn unify_members(&mut self, a: TyId, b: TyId, depth: u32) {
        let (xs, ys) = match (self.union_def(a), self.union_def(b)) {
            (Some((d, xs)), Some((e, ys))) if d == e => {
                for (x, y) in xs.into_iter().zip(ys) {
                    self.unify_parts(x, y, depth + 1);
                }
                return;
            }
            _ => (self.union_members(a), self.union_members(b)),
        };
        let ys = ys.unwrap_or_default();
        for x in xs.unwrap_or_default() {
            for &y in &ys {
                if x != y && self.plain_type(x) == self.plain_type(y) {
                    self.unify_parts(x, y, depth + 1);
                }
            }
        }
    }
}

/// The types `same` (`Recursive::same`), erased with `cache`, that another stands for: each with
/// the first made of those equal to it. The object types among them are added to `objects`.
pub(crate) fn seeds(
    ty: &mut Types,
    twins: &FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>,
    cache: &FxHashMap<TyId, TyId>,
    same: &[(TyId, TyId)],
    is_union: &dyn Fn(DefId) -> bool,
    objects: &mut Vec<(DefId, DefId)>,
) -> FxHashMap<TyId, TyId> {
    let mut cache = cache.clone();
    let mut to: FxHashMap<TyId, TyId> = FxHashMap::default();
    let end = |to: &FxHashMap<TyId, TyId>, mut t: TyId| {
        while let Some(&u) = to.get(&t) {
            t = u;
        }
        t
    };
    for &(a, b) in same {
        let (a, b) = (
            erase_ty(ty, twins, &mut cache, a),
            erase_ty(ty, twins, &mut cache, b),
        );
        let (a, b) = (end(&to, a), end(&to, b));
        let (TyKind::Adt(d, _), TyKind::Adt(e, _)) = (ty.kind(a), ty.kind(b)) else {
            continue;
        };
        let ((first, rep), (later, gone)) = match d.0 <= e.0 {
            true => ((a, *d), (b, *e)),
            false => ((b, *e), (a, *d)),
        };
        if first == later {
            continue;
        }
        to.insert(later, first);
        if !is_union(gone) {
            objects.push((gone, rep));
        }
    }
    let froms: Vec<TyId> = to.keys().copied().collect();
    (froms.into_iter()).map(|t| (t, end(&to, t))).collect()
}
