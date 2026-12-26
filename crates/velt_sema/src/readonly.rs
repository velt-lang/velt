//! Object types that are one type for lowering (docs/internals/design/shared-models.md):
//! `readonly` fields in object types are a check, not a layout, and a field-only interface's
//! object type is the anonymous object type of its fields.
//!
//! `{ readonly id: number }` and `{ id: number }` are different types while bodies are checked
//! (an assignment through the first is an error), and a value converts between them with an
//! `Upcast` that keeps its identity. Before the program goes to lowering, every object type with
//! readonly fields, and every field-only interface's object type, is replaced by its twin
//! ([`Ctx::readonly_twins`]), so lowering sees one type per layout: the conversion is a no-op
//! and both views share one object.

use std::collections::HashMap;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{AdtKind, Def, DefId, TyId, TyKind};
use crate::types::Types;
use crate::visit;

/// Replace every readonly object type in the finished program by its plain twin. The result
/// names the erased types messages call by a name (`Program::type_names`): type aliases'
/// structural types and field-only interfaces' object types, left out where two names meet.
pub(crate) fn erase(
    cx: &mut Ctx,
    generated: &mut crate::generated::bind::Bound,
) -> HashMap<TyId, String> {
    let mut named: Vec<(TyId, String)> = (cx.alias_names.iter())
        .map(|(t, n)| (*t, crate::namespaces::written(n).into_owned()))
        .collect();
    // Union names show function types written without `throws` as written
    // (`Ctx::name_unions_as_written`); with variables, once they are solved (below).
    if cx.fn_sites.vars.is_empty() {
        cx.name_unions_as_written(&[]);
    }
    // A read-only array is a twin of `T[]` of the same kind, which `erase_ty` interns as `T[]`;
    // a `T | void` the twin of `T | undefined`, an `any` that remembers a type one of `any`.
    if cx.readonly_twins.is_empty()
        && !cx.ty.has_readonly_arrays()
        && !cx.ty.has_void_unions()
        && !cx.ty.has_any_fallbacks()
        && cx.brands.is_empty()
        && cx.fn_sites.vars.is_empty()
        && !cx.any_unknown_views
        && cx.recursive.same.is_empty()
        && cx.fn_sites.rejecting.is_empty()
    {
        return unique_names(named);
    }
    let mut twins = cx.readonly_twins.clone();
    // An object type holding read-only arrays is its twin with mutable ones (`Ctx::array_twins`),
    // also as the twin of a `readonly` field's (`{ readonly xs: readonly T[] }`).
    for (t, _) in twins.values_mut() {
        if let Some(&a) = cx.array_twins.get(t) {
            *t = a;
        }
    }
    for (&d, &a) in &cx.array_twins {
        twins.entry(d).or_insert((a, None));
    }
    // An anonymous object type holding error-set variables is the one of its solved shape.
    // A readonly one is that def's plain twin, not its own (whose fields hold the variables).
    for (d, twin) in cx.solved_anon_twins() {
        cx.fn_sites.solved_anons.insert(d);
        let twin = twins.get(&twin).map_or(twin, |t| t.0);
        if !matches!(twins.get(&d), Some((_, Some(_)))) {
            twins.insert(d, (twin, None));
        }
    }
    cx.unify_promise_objects(&mut twins);
    follow_chains(&mut twins);
    follow_twins(cx, &twins);
    let mut cache: FxHashMap<TyId, TyId> = FxHashMap::default();
    // `unknown` is `any` for lowering (the same values, the same layout) where a container of
    // one is used as one of the other (`Ctx::same_but_any_unknown`).
    if let (true, Some(defs)) = (cx.any_unknown_views, cx.any) {
        let unknown = cx.ty.intern(TyKind::Dyn(defs.unknown, vec![]));
        let any = cx.ty.intern(TyKind::Dyn(defs.any, vec![]));
        cache.insert(unknown, any);
    }
    // A branded type is its primitive from here on (`crate::brands`), and a record with named
    // members its record, of `any` values where it was one of `unknown` ones.
    let mut parts = cache.clone();
    for (&d, &base) in &cx.brands {
        let brand = cx.ty.intern(TyKind::Adt(d, vec![]));
        let base = erase_ty(&mut cx.ty, &twins, &mut parts, base);
        cache.insert(brand, base);
    }
    // A type with error-set variables is its solved type (`throws::vars`), erased; unions of
    // one erased member list are one def, of one erased member that member.
    let solved = cx.solved_types();
    cx.unify_promises(&twins, &mut cache);
    let var_union_matches = cx.var_union_matches;
    // The unions of types with error-set variables: a `match` over one that solving left one
    // type is collapsed below (`crate::solved_matches`).
    let solved_unions: FxHashSet<DefId> = (solved.iter())
        .filter(|_| var_union_matches)
        .filter_map(|&(t, _)| match cx.ty.kind(t) {
            TyKind::Adt(d, _) if matches!(&cx.defs[d.0 as usize], Some(Def::Enum(en)) if en.is_union) => {
                Some(*d)
            }
            _ => None,
        })
        .collect();
    cx.name_solved_defs();
    if !cx.fn_sites.vars.is_empty() {
        cx.name_unions_as_written(&solved);
    }
    // The unions and object types the program has: by units, std's of the modules it loads.
    let mut cands = crate::body::lazy_std::defs_of(cx, crate::units::kind::ENUM);
    cands.extend(crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT));
    cands.sort_unstable();
    let same = std::mem::take(&mut cx.recursive.same);
    let mut plan = crate::union_layouts::plan(
        &mut cx.ty, &twins, &mut cache, &cx.defs, &cands, &solved, &same,
    );
    let merged = std::mem::take(&mut plan.merged);
    // So are the orders noted for an object type merged into another.
    let objects: FxHashMap<DefId, DefId> = plan.objects.iter().copied().collect();
    let more = twin_orders(cx, |x| objects.get(&x).copied());
    cx.key_orders.extend(more);
    cx.replaced_unions = std::mem::take(&mut plan.replaced);
    // Unions solving made (first written with an unsolved member) get their defs, erased below.
    crate::finalize::build_late_enums(cx);
    // A field-only interface's object type is called by the interface's name.
    for d in twins.keys() {
        if let Some(Def::Adt(a)) = &cx.defs[d.0 as usize] {
            if a.kind == AdtKind::Struct && a.generics == 0 {
                let t = cx.ty.intern(TyKind::Adt(*d, vec![]));
                named.push((t, crate::namespaces::written(&a.name).into_owned()));
            }
        }
    }
    for (t, _) in named.iter_mut() {
        *t = erase_ty(&mut cx.ty, &twins, &mut cache, *t);
    }
    crate::array_rest::instances::check_one_entry(cx, &mut |ty, t| {
        erase_ty(ty, &twins, &mut cache, t)
    });
    let Ctx {
        ty,
        defs,
        impls,
        counted_objects,
        assigned_objects,
        type_level,
        object_impls,
        ..
    } = cx;
    for def in defs.iter_mut().flatten() {
        match def {
            Def::Fn(f) => crate::union_layouts::renumber_block(&mut f.body.block, ty, &merged),
            Def::Global(g) => crate::union_layouts::renumber_expr(&mut g.init, ty, &merged),
            Def::Adt(a) => (a.fields.iter_mut().filter_map(|f| f.default.as_mut()))
                .for_each(|d| crate::union_layouts::renumber_expr(d, ty, &merged)),
            _ => {}
        }
    }
    let never = ty.never;
    // Each type's erased form by id: the walk below looks most types up many times.
    let mut memo: Vec<u32> = vec![u32::MAX; ty.table.len()];
    let mut e = |t: TyId| {
        if let Some(&m) = memo.get(t.0 as usize).filter(|m| **m != u32::MAX) {
            return TyId(m);
        }
        let r = erase_ty(ty, &twins, &mut cache, t);
        if let Some(m) = memo.get_mut(t.0 as usize) {
            *m = r.0;
        }
        r
    };
    // A twin must know a field is assigned if its readonly view's is (it never is today).
    let twin_of = (twins.keys()).filter_map(|&ro| Some((ro, last_twin(&twins, ro)?)));
    // An object type merged into another (`crate::union_layouts`) shares its values.
    let merged_into = plan.objects.iter().map(|&(d, rep)| (d, rep));
    let also: Vec<DefId> = (twin_of.chain(merged_into))
        .filter(|(from, _)| assigned_objects.contains(from))
        .map(|(_, to)| to)
        .collect();
    assigned_objects.extend(also);
    let unions: FxHashSet<DefId> = (defs.iter().enumerate())
        .filter(|(_, d)| matches!(d, Some(Def::Enum(en)) if en.is_union))
        .map(|(i, _)| DefId(i as u32))
        .collect();
    let is_union = |d: DefId| unions.contains(&d);
    for def in defs.iter_mut().flatten() {
        match def {
            Def::Fn(f) => {
                for p in &mut f.params {
                    p.ty = e(p.ty);
                }
                f.ret = e(f.ret);
                f.self_ty = f.self_ty.map(&mut e);
                // An error type that was only error-set variables solved empty: nothing.
                f.throws = f.throws.map(&mut e).filter(|t| *t != never);
                for l in &mut f.body.locals {
                    l.ty = e(l.ty);
                }
                visit::map_block_types(&mut f.body.block, &mut e);
            }
            Def::ExternFn(f) => {
                for p in &mut f.params {
                    *p = e(*p);
                }
                f.ret = e(f.ret);
            }
            Def::Adt(a) => {
                for f in &mut a.fields {
                    f.ty = e(f.ty);
                    if let Some(d) = &mut f.default {
                        visit::map_expr_types(d, &mut e);
                    }
                }
                a.base = a.base.map(&mut e);
            }
            Def::Enum(en) => {
                for v in &mut en.variants {
                    for p in &mut v.payload {
                        *p = e(*p);
                    }
                }
            }
            Def::Global(g) => {
                g.ty = e(g.ty);
                visit::map_expr_types(&mut g.init, &mut e);
            }
            Def::Interface(i) => {
                for f in &mut i.fields {
                    f.ty = e(f.ty);
                }
                for m in &mut i.methods {
                    m.throws = m.throws.map(&mut e).filter(|t| *t != never);
                }
            }
            Def::Absent => {}
        }
    }
    for t in counted_objects.iter_mut() {
        *t = e(*t);
    }
    let views = &mut object_impls.views;
    for (s, t) in (views.accepted.iter_mut()).chain(&mut views.literal_pairs) {
        (*s, *t) = (e(*s), e(*t));
    }
    for (s, t, _) in views.tested.iter_mut() {
        (*s, *t) = (e(*s), e(*t));
    }
    for t in object_impls.views.uncopied.iter_mut() {
        *t = e(*t);
    }
    // The instances of generated functions, by the type arguments lowering sees.
    *generated = erase_instances(std::mem::take(generated), &mut e);
    type_level.reduced = std::mem::take(&mut type_level.reduced)
        .into_iter()
        .map(|(k, v)| (e(k), e(v)))
        .collect();
    for imp in impls.iter_mut() {
        imp.ty = e(imp.ty);
        for a in &mut imp.iface_args {
            *a = e(*a);
        }
    }
    // Then the captures of the closures those bodies make name their renumbered locals.
    let mut renumbered = vec![];
    for def in defs.iter_mut().flatten() {
        if let Def::Fn(f) = def {
            if let Some(r) =
                crate::solved_matches::collapse_body(&mut f.body, ty, &solved_unions, &is_union)
            {
                renumbered.push(r);
            }
        }
    }
    for r in &renumbered {
        for d in &r.closures {
            if let Some(Def::Fn(c)) = &mut defs[d.0 as usize] {
                for cap in &mut c.captures {
                    cap.outer = r.local(cap.outer);
                }
            }
        }
    }
    cx.erasure = Some(Erasure {
        twins,
        cache,
        merged,
    });
    unique_names(named)
}

/// What [`erase`] replaced, for the program parts made after it: the `any` table's entries take
/// a method's defaults and result from its declaration (`crate::any_defaults`).
#[derive(Clone)]
pub(crate) struct Erasure {
    twins: FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>,
    cache: FxHashMap<TyId, TyId>,
    merged: crate::union_layouts::Merged,
}

/// The types [`Ctx::without_readonly`] made, kept while [`Ctx::readonly_twins`] is what they were
/// made with.
#[derive(Clone, Default)]
pub(crate) struct WithoutReadonly {
    /// How many twins there were; none is replaced before [`erase`].
    twins: usize,
    made: FxHashMap<TyId, TyId>,
}

impl Ctx<'_> {
    /// `t` with the twins (`Ctx::readonly_twins`) of the object types in it, as [`erase`] will
    /// leave it, while the program is still checked.
    pub(crate) fn without_readonly(&mut self, t: TyId) -> TyId {
        let kept = &mut self.without_readonly;
        if kept.twins != self.readonly_twins.len() {
            *kept = WithoutReadonly {
                twins: self.readonly_twins.len(),
                made: FxHashMap::default(),
            };
        }
        erase_ty(&mut self.ty, &self.readonly_twins, &mut kept.made, t)
    }

    /// `t` as [`erase`] left it in the program.
    pub(crate) fn erase_type(&mut self, t: TyId) -> TyId {
        match &mut self.erasure {
            Some(e) => erase_ty(&mut self.ty, &e.twins, &mut e.cache, t),
            None => t,
        }
    }

    /// Function `f`, checked before [`erase`], as it would have left it.
    pub(crate) fn erase_fn(&mut self, f: &mut crate::hir::FnDef) {
        let Some(e) = &mut self.erasure else {
            return;
        };
        let ty = &mut self.ty;
        crate::union_layouts::renumber_block(&mut f.body.block, ty, &e.merged);
        let never = ty.never;
        let mut m = |t: TyId| erase_ty(ty, &e.twins, &mut e.cache, t);
        for p in &mut f.params {
            p.ty = m(p.ty);
        }
        f.ret = m(f.ret);
        f.self_ty = f.self_ty.map(&mut m);
        f.throws = f.throws.map(&mut m).filter(|t| *t != never);
        for l in &mut f.body.locals {
            l.ty = m(l.ty);
        }
        visit::map_block_types(&mut f.body.block, &mut m);
    }

    /// The types of `x`, checked before [`erase`], as it left them in the program.
    pub(crate) fn erase_expr(&mut self, x: &mut crate::hir::Expr) {
        let Some(e) = &mut self.erasure else {
            return;
        };
        let ty = &mut self.ty;
        crate::union_layouts::renumber_expr(x, ty, &e.merged);
        visit::map_expr_types(x, &mut |t| erase_ty(ty, &e.twins, &mut e.cache, t));
    }
}

/// Each type's name, when only one name calls it.
fn unique_names(named: Vec<(TyId, String)>) -> HashMap<TyId, String> {
    let mut out: HashMap<TyId, Option<String>> = HashMap::new();
    for (t, n) in named {
        let short = n.rsplit([':', '.', '/']).next().unwrap_or(&n).to_string();
        out.entry(t)
            .and_modify(|e| {
                if e.as_deref() != Some(short.as_str()) {
                    *e = None;
                }
            })
            .or_insert(Some(short));
    }
    out.into_iter().filter_map(|(t, n)| Some((t, n?))).collect()
}

/// The instances of generated functions under erased type arguments. Instances that erase to one
/// (`Record<string, any>` and `Record<string, unknown>`) have the same code: the first generated
/// is kept, whatever the map's order, which depends on `TyId`s.
fn erase_instances(
    generated: crate::generated::bind::Bound,
    mut e: impl FnMut(TyId) -> TyId,
) -> crate::generated::bind::Bound {
    let mut erased = crate::generated::bind::Bound::default();
    for ((g, targs), body) in generated {
        let kept = (erased.entry((g, targs.into_iter().map(&mut e).collect()))).or_insert(body);
        *kept = (*kept).min(body);
    }
    erased
}

/// A twin that has a twin itself (`{ f: () => void; xs: readonly T[] }`, whose form with mutable
/// arrays is another def of the shape `{ f: () => void; xs: T[] }` that the program writes, once
/// what `f` throws is known) gives way to that one: [`erase_ty`] looks up one step.
fn follow_chains(twins: &mut FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>) {
    let next = |t: &FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>, d: DefId| match t.get(&d) {
        Some(&(x, None)) if x != d => Some(x),
        _ => None,
    };
    let plain: Vec<DefId> = (twins.iter())
        .filter(|(_, (_, template))| template.is_none())
        .map(|(&d, _)| d)
        .collect();
    for d in plain {
        let Some(mut to) = next(twins, d) else {
            continue;
        };
        // A chain is as long as the kinds of twins there are; a ring would be an error of theirs.
        for _ in 0..8 {
            match next(twins, to).filter(|&x| x != d) {
                Some(x) => to = x,
                None => break,
            }
        }
        twins.insert(d, (to, None));
    }
}

/// The def `d` is from here on: a field-only interface's twin may be replaced by another def of its
/// solved shape (`Ctx::solved_anon_twins`), which lowering sees in its place.
fn last_twin(twins: &FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>, d: DefId) -> Option<DefId> {
    let mut to = twins.get(&d)?.0;
    // As many steps as there are kinds of twins, as in [`follow_chains`].
    for _ in 0..8 {
        match twins.get(&to) {
            Some(&(x, _)) if x != to && x != d => to = x,
            _ => break,
        }
    }
    Some(to)
}

/// The orders the program's literals write keys in (`hir::Program::key_orders`), also for the
/// twins that replace their types here, the field indices matched by name (#1593).
fn follow_twins(cx: &mut Ctx, twins: &FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>) {
    let more = twin_orders(cx, |x| last_twin(twins, x));
    cx.key_orders.extend(more);
}

/// The key orders (`Ctx::key_orders`) the twins (`twin_of`) of the types they are noted for
/// take, the field indices matched by name: the entries [`follow_twins`] adds, which the model
/// generators see also needs before the types are erased (`generated::model`).
pub(crate) fn twin_orders(
    cx: &Ctx,
    twin_of: impl Fn(DefId) -> Option<DefId>,
) -> Vec<(DefId, Vec<u32>)> {
    let index = |cx: &Ctx, d: DefId, i: u32, to: DefId| -> Option<u32> {
        let name = &cx.adt(d)?.fields.get(i as usize)?.name;
        let at = cx.adt(to)?.fields.iter().position(|f| f.name == *name)?;
        Some(at as u32)
    };
    let mut more = vec![];
    for (d, order) in &cx.key_orders {
        match order.as_slice() {
            // A spread's plan (`key_order::SPREAD_PLAN`): its keys and sources mapped.
            [m, plan @ ..] if *m == crate::key_order::SPREAD_PLAN => {
                use crate::key_order::{plan_parts, PlanPart, PLAN_SOURCE};
                let twinned = |p: &PlanPart| match p {
                    PlanPart::Source { def, .. } => twin_of(*def).is_some(),
                    PlanPart::Key(_) | PlanPart::Proxy { .. } => false,
                };
                if twin_of(*d).is_none() && !plan_parts(plan).any(|p| twinned(&p)) {
                    continue;
                }
                let r = twin_of(*d).unwrap_or(*d);
                let mut o = vec![*m];
                for part in plan_parts(plan) {
                    match part {
                        PlanPart::Key(i) => o.extend(index(cx, *d, i, r)),
                        // Gives a type no order (`key_order::PLAN_PROXY`).
                        PlanPart::Proxy { .. } => {}
                        PlanPart::Source {
                            def: src,
                            local,
                            path,
                            pairs,
                        } => {
                            let s = twin_of(src).unwrap_or(src);
                            let mapped: Vec<[u32; 2]> = (pairs.iter())
                                .filter_map(|p| {
                                    Some([index(cx, *d, p[0], r)?, index(cx, src, p[1], s)?])
                                })
                                .collect();
                            // The path's types are the program's: lowering finds each field
                            // by name.
                            o.extend([PLAN_SOURCE, s.0, local, path.len() as u32]);
                            o.extend(path.iter().flatten());
                            o.extend([mapped.len() as u32]);
                            o.extend(mapped.into_iter().flatten());
                        }
                    }
                }
                more.push((r, o));
            }
            _ => {
                let Some(t) = twin_of(*d) else {
                    continue;
                };
                let o: Option<Vec<u32>> = (order.iter())
                    .map(|&i| match i {
                        u32::MAX => Some(i),
                        i => index(cx, *d, i, t),
                    })
                    .collect();
                more.extend(o.map(|o| (t, o)));
            }
        }
    }
    more
}

/// `t` with every readonly object type replaced by its twin, at any depth.
pub(crate) fn erase_ty(
    ty: &mut Types,
    twins: &FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>,
    cache: &mut FxHashMap<TyId, TyId>,
    t: TyId,
) -> TyId {
    if let Some(&r) = cache.get(&t) {
        return r;
    }
    let sub =
        |ty: &mut Types, cache: &mut FxHashMap<TyId, TyId>, x: TyId| erase_ty(ty, twins, cache, x);
    let k = ty.kind(t).clone();
    let nk = match k {
        TyKind::Adt(d, args) => {
            let args: Vec<TyId> = args.iter().map(|a| sub(ty, cache, *a)).collect();
            match twins.get(&d) {
                None => TyKind::Adt(d, args),
                Some((twin, None)) => TyKind::Adt(*twin, args),
                Some((twin, Some(template))) => {
                    let args = template
                        .iter()
                        .map(|p| {
                            let p = ty.subst(*p, &args);
                            sub(ty, cache, p)
                        })
                        .collect();
                    TyKind::Adt(*twin, args)
                }
            }
        }
        TyKind::Dyn(d, args) => TyKind::Dyn(d, args.iter().map(|a| sub(ty, cache, *a)).collect()),
        TyKind::Op(o, args) => TyKind::Op(o, args.iter().map(|a| sub(ty, cache, *a)).collect()),
        TyKind::Array(x) => TyKind::Array(sub(ty, cache, x)),
        TyKind::Map(a, b) => TyKind::Map(sub(ty, cache, a), sub(ty, cache, b)),
        TyKind::Tuple(xs) => TyKind::Tuple(xs.iter().map(|a| sub(ty, cache, *a)).collect()),
        TyKind::Option(x, n) => TyKind::Option(sub(ty, cache, x), n),
        TyKind::Result(a, b) => TyKind::Result(sub(ty, cache, a), sub(ty, cache, b)),
        TyKind::Promise(v, x) => TyKind::Promise(sub(ty, cache, v), sub(ty, cache, x)),
        TyKind::Shared(x) => TyKind::Shared(sub(ty, cache, x)),
        TyKind::Ptr(x) => TyKind::Ptr(sub(ty, cache, x)),
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } => TyKind::FnPtr {
            params: params.iter().map(|a| sub(ty, cache, *a)).collect(),
            ret: sub(ty, cache, ret),
            throws: sub(ty, cache, throws),
            rest,
        },
        _ => {
            cache.insert(t, t);
            return t;
        }
    };
    let r = ty.intern(nk);
    // A twin, or a type holding erased parts, may itself be replaced (`crate::union_layouts`).
    let r = match cache.get(&r) {
        Some(&s) if r != t => s,
        _ => r,
    };
    cache.insert(t, r);
    r
}

impl Ctx<'_> {
    /// Are `a` and `b` anonymous defs with the same field names, in order?
    pub(crate) fn same_anon_shape(&self, a: DefId, b: DefId) -> bool {
        let names = |d: DefId| {
            self.adt(d)
                .filter(|x| x.kind == AdtKind::Anon)
                .map(|x| x.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>())
        };
        a != b && names(a).is_some_and(|n| Some(n) == names(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whichever instance the map's order gives last, the first generated stays: both orders of
    /// the bodies are tried, since a map's order can't be chosen.
    #[test]
    fn instances_that_erase_to_one_keep_the_first_generated() {
        let (g, any, unknown, plain) = (DefId(1), TyId(10), TyId(11), TyId(12));
        let (first, later) = (DefId(100), DefId(200));
        for (a, b) in [(first, later), (later, first)] {
            let bound = crate::generated::bind::Bound::from_iter([
                ((g, vec![any]), a),
                ((g, vec![unknown]), b),
            ]);
            let erased =
                erase_instances(bound, |t| if t == any || t == unknown { plain } else { t });
            assert_eq!(erased.len(), 1);
            assert_eq!(erased[&(g, vec![plain])], first);
        }
    }
}
