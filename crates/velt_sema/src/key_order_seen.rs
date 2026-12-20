//! The types whose key order the program may observe (#5228): a type `JSON.parse<T>` reads carries
//! each object's own order (`key_order::note_parsed`, a word in every object) only when some code
//! can list its keys. Without that, the word is memory nothing reads: 8 bytes in every object,
//! often more once an array element or the allocator rounds it up.
//!
//! Conservative: a type is observed when a value whose type reaches it (through fields, elements,
//! payloads and type arguments) is
//! - converted to an interface or dynamic value (`ToDyn`: `any`, `unknown`, `object`, an
//!   interface), from where anything can list its keys;
//! - listed, printed or reflected by an intrinsic (`Object.keys` and `for...in`, a spread, a
//!   print or inspection, `String(x)`, `velt/reflect`, `__keyOrder` in generated code);
//! - the source of a spread literal (its result's order is built from the source's word);
//! - the type argument of a generated writer (`JSON.stringify`, its replacer forms);
//! - a type argument of a generic function, at a parameter whose values the function observes,
//!   directly or through the generic functions it calls and the closures it makes.
//!
//! Anything the analysis can't attribute (an observation through a type parameter of a body that
//! no call instantiates by its parameters: a closure nobody's list names, an interface's default
//! method) makes every type observed, so the program keeps every word.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::types::collect_params;

/// The generators whose code lists a value's keys in its own order (`__keyOrder`).
const WRITERS: [&str; 2] = [
    "velt/encoding/json/generate/write",
    "velt/encoding/json/generate/replace",
];

/// The types the program may observe the key order of ([`observed`]).
pub(crate) enum Observed {
    /// Every type: an observation the analysis can't attribute.
    All,
    Some(FxHashSet<DefId>),
}

impl Observed {
    pub(crate) fn contains(&self, d: DefId) -> bool {
        match self {
            Observed::All => true,
            Observed::Some(s) => s.contains(&d),
        }
    }
}

/// The types whose key order the checked program may observe (module docs); `instances` are the
/// generated functions' instances it reaches.
pub(crate) fn observed(cx: &mut Ctx, instances: &[(DefId, Vec<TyId>)]) -> Observed {
    let uses = crate::inst_sites::collect_from(cx, false, 0, false);
    let mut roots: Vec<TyId> = vec![];
    // Per body: the indices of its type parameters whose values it observes.
    let mut params: FxHashMap<DefId, FxHashSet<u32>> = FxHashMap::default();
    let mut look = |d: DefId, t: TyId, roots: &mut Vec<TyId>, cx: &Ctx| {
        let mut ps = vec![];
        collect_params(&cx.ty, t, &mut ps);
        if !ps.is_empty() {
            params.entry(d).or_default().extend(ps);
        }
        roots.push(t);
    };
    for (d, u) in &uses {
        for &(from, _, _) in &u.converts {
            look(*d, from, &mut roots, cx);
        }
    }
    // The intrinsics that list, print or reflect a value, in bodies and module initializers.
    let mut seen_by: Vec<(DefId, TyId)> = vec![];
    let mut direct: Vec<DefId> = vec![];
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        if !crate::body::lazy_std::walks(cx, d) {
            continue;
        }
        let mut at = |e: &Expr| looked_at(e, d, &mut seen_by, &mut direct);
        if let Some(Def::Fn(f)) = &cx.defs[i] {
            crate::visit_ref::exprs(&f.body.block, &mut at);
        }
        if let Some(DefInfo::Global(g)) = cx.info.get(i) {
            if let Some(init) = g.init.as_ref() {
                crate::visit_ref::exprs_in(init, &mut at);
            }
        }
    }
    for (d, t) in seen_by {
        look(d, t, &mut roots, cx);
    }
    // A spread's sources: the result's word is built from theirs.
    for (_, order) in &cx.key_orders {
        if order.first() == Some(&crate::key_order::SPREAD_PLAN) {
            direct.extend(crate::key_order::plan_sources(&order[1..]));
        }
    }
    for (d, args) in instances {
        if cx.generator_of(*d).is_some_and(|g| WRITERS.contains(&g.spec.as_str())) {
            roots.extend(args.iter().copied());
        }
    }
    // The bodies' observed parameters, through the generic functions they call and the closures
    // they make, until nothing changes.
    let generics = |cx: &Ctx, d: DefId| match cx.defs.get(d.0 as usize) {
        Some(Some(Def::Fn(f))) => f.generics,
        _ => 0,
    };
    let mut made_in: FxHashSet<DefId> = FxHashSet::default();
    loop {
        let mut changed = false;
        for (f, u) in &uses {
            let mut add: Vec<u32> = vec![];
            for (g, targs, _) in &u.calls {
                for &i in params.get(g).into_iter().flatten() {
                    if let Some(&t) = targs.get(i as usize) {
                        let mut ps = vec![];
                        collect_params(&cx.ty, t, &mut ps);
                        add.extend(ps);
                    }
                }
            }
            for c in &u.closures {
                made_in.insert(*c);
                add.extend(params.get(c).into_iter().flatten().copied());
            }
            let mine = params.entry(*f).or_default();
            for p in add {
                changed |= mine.insert(p);
            }
        }
        if !changed {
            break;
        }
    }
    // An observed parameter no call can name: of a body that is no generic function's or
    // closure's (an interface's default method, whose `this` is a parameter), or past the type
    // arguments a call gives.
    for (f, ps) in &params {
        if !ps.is_empty() && generics(cx, *f) == 0 && !made_in.contains(f) {
            return Observed::All;
        }
    }
    for (_, u) in &uses {
        for (g, targs, _) in &u.calls {
            for &i in params.get(g).into_iter().flatten() {
                match targs.get(i as usize) {
                    Some(&t) => roots.push(t),
                    None => return Observed::All,
                }
            }
        }
    }
    let mut out: FxHashSet<DefId> = FxHashSet::default();
    reach(cx, roots, &mut out);
    out.extend(direct);
    with_twins(cx, &mut out);
    Observed::Some(out)
}

/// The intrinsic call `e` lists, prints or reflects its arguments: their types, as `d`'s (and,
/// for `Object.keys` of a struct, whose argument is the names, the struct in `defs`).
fn looked_at(e: &Expr, d: DefId, out: &mut Vec<(DefId, TyId)>, defs: &mut Vec<DefId>) {
    let E::Call {
        callee: Callee::Intrinsic(i),
        args,
    } = &e.kind
    else {
        return;
    };
    let looks = matches!(
        i,
        Intrinsic::Print
            | Intrinsic::PrintErr
            | Intrinsic::ToString
            | Intrinsic::Inspect
            | Intrinsic::InspectNested
            | Intrinsic::SpreadObject
            | Intrinsic::ToAny
            | Intrinsic::AnyReflectInfo
            | Intrinsic::AnyReflectCount
            | Intrinsic::AnyReflectName
            | Intrinsic::AnyReflectOptional
            | Intrinsic::AnyReflectValue
            | Intrinsic::AnyReflectHook
            | Intrinsic::AnyKeys
            | Intrinsic::KeysInOrder(_)
            | Intrinsic::KeyOrderWord
    );
    if looks {
        out.extend(args.iter().map(|a| (d, a.ty)));
    }
    if let Intrinsic::KeysInOrder(k) = i {
        defs.push(*k);
    }
}

/// Every struct, object and enum type `roots` reach, through fields, payloads, elements and type
/// arguments, into `out`.
fn reach(cx: &mut Ctx, mut todo: Vec<TyId>, out: &mut FxHashSet<DefId>) {
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, args) => {
                out.insert(d);
                todo.extend(args.iter().copied());
                if let Some(a) = cx.adt(d) {
                    let fields: Vec<_> = a.fields.iter().map(|f| f.ty).collect();
                    todo.extend(fields.into_iter().map(|f| cx.subst(f, &args)));
                } else if let Some(e) = cx.enum_info(d) {
                    let payloads: Vec<_> =
                        e.variants.iter().flat_map(|v| v.payload.clone()).collect();
                    todo.extend(payloads.into_iter().map(|p| cx.subst(p, &args)));
                }
            }
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => todo.push(e),
            TyKind::Map(k, v) => todo.extend([k, v]),
            TyKind::Tuple(es) => todo.extend(es),
            TyKind::Result(a, b) => todo.extend([a, b]),
            TyKind::Promise(a, b) => todo.extend([a, b]),
            _ => {}
        }
    }
}

/// The readonly and array twins of the types in `out`, both ways (the model and lowering lay out
/// a type's twin: velt_sema `readonly`).
fn with_twins(cx: &Ctx, out: &mut FxHashSet<DefId>) {
    let mut more: Vec<DefId> = vec![];
    for (&d, &(t, _)) in &cx.readonly_twins {
        if out.contains(&d) || out.contains(&t) {
            more.extend([d, t]);
        }
    }
    for (&d, &t) in &cx.array_twins {
        if out.contains(&d) || out.contains(&t) {
            more.extend([d, t]);
        }
    }
    out.extend(more);
}
