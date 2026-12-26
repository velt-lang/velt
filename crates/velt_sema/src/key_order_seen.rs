//! The types whose key order the program may observe (#5228): a type carries each object's own
//! order (`key_order::KeyOrders::per_object`, a word in every object) only when some code can list
//! its keys. Without that, the word is memory nothing reads, 8 bytes in every object, often more
//! once an array element or the allocator rounds it up, and work: a spread (`{ ...a, ...b }`)
//! builds its result's word key by key from its sources'. So the types `JSON.parse<T>` reads are
//! marked by it (`key_order::note_parsed`), and a program built whole forgets the orders noted for
//! the other types ([`forget_unseen`]).
//!
//! Conservative: a type is observed when a value whose type reaches it (through fields, elements,
//! payloads and type arguments) is
//! - converted to an interface or dynamic value (`ToDyn`: `any`, `unknown`, `object`, an
//!   interface), from where anything can list its keys;
//! - listed, printed or reflected by an intrinsic (`Object.keys` and `for...in`, a spread, a
//!   print or inspection, `String(x)`, `velt/reflect`, `__keyOrder` in generated code);
//! - the source of a spread literal, or of a conversion that copies an object, whose result is
//!   observed (the result's order is built from the source's word);
//! - thrown: an error nothing catches is printed;
//! - the type argument of a generated writer (`JSON.stringify`, its replacer forms);
//! - a type argument of a generic function, at a parameter whose values the function observes,
//!   directly or through the generic functions it calls and the closures it makes.
//!
//! Anything the analysis can't attribute (an observation through a type parameter of a body that
//! no call instantiates by its parameters: a closure nobody's list names, an interface's default
//! method) makes every type observed, so the program keeps every word.

use rustc_hash::{FxHashMap, FxHashSet};

#[path = "key_order_unit.rs"]
pub(crate) mod of_unit;

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::types::collect_params;

/// The generators whose code lists a value's keys in its own order (`__keyOrder`).
const WRITERS: [&str; 2] = [
    "velt/encoding/json/generate/write",
    "velt/encoding/json/generate/replace",
];

/// The types the program may observe the key order of ([`observed`]).
#[derive(Clone, Debug, PartialEq)]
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
    // Asked again in each round of the generated functions' demand: the same until the program
    // has more definitions.
    let key = (
        cx.defs.len(),
        cx.info.len(),
        cx.key_orders.len(),
        instances.len(),
    );
    if let Some((k, o)) = &cx.key_order_seen {
        if *k == key {
            return o.clone();
        }
    }
    let o = of_unit::compute(cx, instances);
    cx.key_order_seen = Some((key, o.clone()));
    o
}

/// What one body does that matters here: the generic functions it calls or names (with their
/// type arguments), the closures it makes, and the types of the values it observes.
#[derive(Clone, Default)]
struct Body {
    calls: Vec<(DefId, Vec<TyId>)>,
    closures: Vec<DefId>,
    looks: Vec<TyId>,
    /// The object types whose keys it lists by their names (`Object.keys` of a struct).
    direct: Vec<DefId>,
}

/// The bodies by definition, and per body the indices of its type parameters whose values it
/// observes.
type Bodies = FxHashMap<DefId, Body>;
type Params = FxHashMap<DefId, FxHashSet<u32>>;

/// One expression of a body into `b`.
fn visit(tys: &crate::types::Types, e: &Expr, b: &mut Body) {
    match &e.kind {
        E::Call {
            callee: Callee::Def(d, targs),
            ..
        }
        | E::FnRef(d, targs)
            if !targs.is_empty() =>
        {
            b.calls.push((*d, targs.clone()))
        }
        E::Closure(c) => b.closures.push(*c),
        E::ToDyn { expr, .. } => b.looks.push(expr.ty),
        // One nothing catches is printed in the `Uncaught ...` report.
        E::Throw(e) => b.looks.push(e.ty),
        E::Upcast(inner) if matches!(tys.kind(inner.ty), TyKind::Dyn(..)) => b.looks.push(inner.ty),
        E::Call {
            callee: Callee::Intrinsic(i),
            args,
        } => looked_at(i, args, b),
        _ => {}
    }
}

/// What the bodies of the definitions `wanted` do: functions, module and field initializers.
/// Asked before a definition is read, as reading one of a finished unit's decodes it.
fn bodies_of(cx: &Ctx, wanted: &dyn Fn(DefId) -> bool) -> Bodies {
    let mut bodies: Bodies = FxHashMap::default();
    for d in (0..cx.defs.len() as u32).map(DefId).filter(|&d| wanted(d)) {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let b = bodies.entry(d).or_default();
            crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| visit(&cx.ty, e, b));
        }
    }
    crate::inst_sites::for_each_init_of(&cx.ty, &cx.info, true, wanted, &mut |tys, d, e| {
        visit(tys, e, bodies.entry(d).or_default())
    });
    bodies
}

/// The bodies' observed parameters, through the generic functions they call and the closures they
/// make, until nothing changes; and the closures made.
fn params_of(cx: &Ctx, bodies: &Bodies) -> (Params, FxHashSet<DefId>) {
    let mut params: Params = FxHashMap::default();
    for (d, b) in bodies {
        let mut ps = vec![];
        b.looks
            .iter()
            .for_each(|&t| collect_params(&cx.ty, t, &mut ps));
        if !ps.is_empty() {
            params.entry(*d).or_default().extend(ps);
        }
    }
    let mut made_in: FxHashSet<DefId> = FxHashSet::default();
    loop {
        let mut changed = false;
        for (f, u) in bodies {
            let mut add: Vec<u32> = vec![];
            for (g, targs) in &u.calls {
                for &i in params.get(g).into_iter().flatten() {
                    if let Some(&t) = targs.get(i as usize) {
                        collect_params(&cx.ty, t, &mut add);
                    }
                }
            }
            for c in &u.closures {
                made_in.insert(*c);
                add.extend(params.get(c).into_iter().flatten().copied());
            }
            if add.is_empty() {
                continue;
            }
            let mine = params.entry(*f).or_default();
            for p in add {
                changed |= mine.insert(p);
            }
        }
        if !changed {
            return (params, made_in);
        }
    }
}

/// [`observed`] of a program with these `bodies`.
fn compute(
    cx: &mut Ctx,
    instances: &[(DefId, Vec<TyId>)],
    bodies: &Bodies,
    (params, made_in): (&Params, &FxHashSet<DefId>),
) -> Observed {
    let mut roots: Vec<TyId> = bodies.values().flat_map(|b| b.looks.clone()).collect();
    for (d, args) in instances {
        if cx
            .generator_of(*d)
            .is_some_and(|g| WRITERS.contains(&g.spec.as_str()))
        {
            roots.extend(args.iter().copied());
        }
    }
    let generics = |cx: &Ctx, d: DefId| match cx.defs.get(d.0 as usize) {
        Some(Some(Def::Fn(f))) => f.generics,
        _ => 0,
    };
    // An observed parameter no call can name: of a body that is no generic function's or
    // closure's (an interface's default method, whose `this` is a parameter), or past the type
    // arguments a call gives.
    for (f, ps) in params {
        if !ps.is_empty() && generics(cx, *f) == 0 && !made_in.contains(f) {
            return Observed::All;
        }
    }
    for u in bodies.values() {
        for (g, targs) in &u.calls {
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
    out.extend(bodies.values().flat_map(|b| b.direct.iter().copied()));
    let shapes = crate::key_order_shapes::Shapes::new(cx);
    loop {
        with_twins(cx, &mut out);
        // An instance of a generic object type is another definition (key_order_shapes.rs).
        let instances: Vec<DefId> = out.iter().flat_map(|&d| shapes.related(d)).collect();
        out.extend(instances);
        // An observed spread's sources: its result's word is built from theirs.
        let before = out.len();
        for (d, order) in &cx.key_orders {
            if order.first() == Some(&crate::key_order::SPREAD_PLAN) && out.contains(d) {
                out.extend(crate::key_order::plan_sources(&order[1..]));
            }
        }
        if out.len() == before {
            return Observed::Some(out);
        }
    }
}

/// Forgets the orders noted for types no code can observe the key order of, once the program is
/// checked: their objects are laid out without a word, and list their keys as declared, which
/// nothing sees. `instances` as for [`observed`].
///
/// Only in a program checked whole: by units, std's objects are laid out before the app that may
/// observe them is known.
pub(crate) fn forget_unseen(cx: &mut Ctx, instances: &[(DefId, Vec<TyId>)]) {
    if cx.units || cx.key_orders.is_empty() {
        return;
    }
    if let Observed::Some(seen) = observed(cx, instances) {
        cx.key_orders.retain(|(d, _)| seen.contains(d));
    }
}

/// An intrinsic call of `i` that lists, prints or reflects its `args`: their types into `b` (and,
/// for `Object.keys` of a struct, whose argument is the names, the struct).
fn looked_at(i: &Intrinsic, args: &[Expr], b: &mut Body) {
    if matches!((i, args), (Intrinsic::KeysInOrder(_), [_, names]) if one_name(names)) {
        return; // it has one order
    }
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
        b.looks.extend(args.iter().map(|a| a.ty));
    }
    if let Intrinsic::KeysInOrder(k) = i {
        b.direct.push(*k);
    }
}

/// Are `names`, the keys of an object type, a single one?
fn one_name(names: &Expr) -> bool {
    let mut found: FxHashSet<String> = FxHashSet::default();
    crate::visit_ref::exprs_in(names, &mut |e| {
        if let E::Lit(crate::hir::Lit::Str(s)) = &e.kind {
            found.insert(s.to_string());
        }
    });
    found.len() < 2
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
