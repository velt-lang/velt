//! What std's generic code gives the program as a value of a dynamic type (#6679): the reason a
//! `catch` callback gets, the value `new Promise<any>` was settled with, what `reduce` gives. The
//! graph has one node for std's `T`, not one per instantiation, so nothing flows from there into
//! the program's `any`: when that crosses, it takes what the program made dynamic with it, or what
//! it threw where std has it from a promise's error.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, Expr, ExprKind as E, TyId, TyKind};

use rustc_hash::{FxHashMap, FxHashSet};

use super::call_sites::Indirect;
use super::graph::{Graph, Node, Why};
use super::unknown_callees::std_node;
use super::{outermost, types, Propagation};

impl Propagation {
    /// Node `n` crosses for `w`: a parameter of a callback that std calls gets what std passes.
    pub(super) fn cross_given(&mut self, cx: &Ctx, g: &Graph, n: usize, w: Why) {
        for &(a, _) in &g.srcs[n] {
            if let Node::Arg(call, _) = g.nodes[a] {
                self.cross_passed(cx, g, &g.indirect[call as usize], a, n, w);
            }
        }
    }

    /// `call`, which passes argument `a` to the crossing parameter `n`, is std's.
    pub(super) fn cross_passed(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        call: &Indirect,
        a: usize,
        n: usize,
        w: Why,
    ) {
        let ty = g.tys[n];
        // The elements of a container are what was put in it (`Graph::given`).
        if !(types::mentions_dynamic(cx, ty) || types::throws_dynamic(cx, ty))
            || types::mentions_param(cx, ty)
            || g.given.contains(&n)
            || g.parts.contains(&n)
            || std_node(cx, g, n)
            || !is_std(cx, call.owner)
            || !types::mentions_param(cx, g.tys[a])
            || !self.passed.insert((a, n, w.error))
        {
            return;
        }
        if types::mentions_dynamic(cx, ty) && !an_error(cx, outermost(g, call.owner), g.tys[a]) {
            self.dynamic.push(passed(g, n, w));
        } else {
            self.thrown.push(w);
        }
    }

    /// Objects with the fields `fields` cross: what std filled in them does.
    pub(super) fn cross_filled(&mut self, g: &Graph, fields: &[(String, Why)]) {
        for (_, w) in fields {
            match w.field.and_then(|f| g.std_fields.get(&f)) {
                Some(true) => self.thrown.push(*w),
                Some(false) => self.dynamic.push(*w),
                None => {}
            }
        }
    }
}

/// `w` for the value of node `n`, naming the variable std gave it ([`Graph::std_given`]), or what a
/// callback returned that `n` is the result of.
pub(super) fn given_by_std(g: &Graph, n: usize, w: Why) -> Why {
    match g.returned_to.get(&n) {
        _ if g.std_given.contains(&n) => passed(g, n, w),
        Some(&to) => passed(g, to, w),
        None => w,
    }
}

/// `w` for the value std gave variable `n`.
fn passed(g: &Graph, n: usize, w: Why) -> Why {
    match g.nodes[n] {
        Node::Local(d, l) => Why {
            given: Some((d, l)),
            ..w
        },
        _ => w,
    }
}

/// What the call of std's function `f` with the type arguments `targs` gives where its result has a
/// value of a dynamic type from the program.
#[derive(Default)]
pub(super) struct Gives {
    /// The closures among the arguments that return it (`p.then((s) => JSON.parse(s))`).
    pub returned: Vec<DefId>,
    /// It comes from elsewhere: a promise's value, an element, what a callback is given.
    pub other: bool,
}

/// [`Gives`] of the call of `f` with `args`. A type parameter that no argument mentions
/// (`JSON.parse<T>(text)`) gives nothing of the program's.
pub(super) fn gives(cx: &Ctx, f: DefId, targs: &[TyId], args: &[Expr]) -> Gives {
    let mut out = Gives::default();
    let (Some(info), Some(Def::Fn(def))) = (cx.try_fn(f), &cx.defs[f.0 as usize]) else {
        return out;
    };
    let mut given = vec![];
    crate::types::collect_params(&cx.ty, info.ret, &mut given);
    given.retain(|&p| (targs.get(p as usize)).is_some_and(|&t| types::mentions_dynamic(cx, t)));
    if given.is_empty() {
        return out;
    }
    let skip = def.params.len().saturating_sub(args.len());
    for (a, p) in args.iter().zip(&def.params[skip..]) {
        let ty = def.body.locals[p.local.0 as usize].ty;
        let of: Vec<u32> = (given.iter().copied())
            .filter(|&p| mentions(cx, ty, p))
            .collect();
        if of.is_empty() || literal(a) {
            continue;
        }
        match (closure(a), cx.ty.kind(ty)) {
            // What the callback is given (`(acc: U, x: T) => U`) says nothing: std got it from
            // another argument. A function it is given (`resolve`) takes values.
            (Some(c), TyKind::FnPtr { params, .. })
                if of.iter().all(|&q| {
                    (params.iter())
                        .all(|&t| matches!(cx.ty.kind(t), TyKind::Param(_)) || !mentions(cx, t, q))
                }) =>
            {
                out.returned.push(c)
            }
            _ => out.other = true,
        }
    }
    out
}

fn mentions(cx: &Ctx, t: TyId, param: u32) -> bool {
    let mut all = vec![];
    crate::types::collect_params(&cx.ty, t, &mut all);
    all.contains(&param)
}

fn literal(e: &Expr) -> bool {
    match &e.kind {
        E::Lit(_) => true,
        E::ToDyn { expr, .. } | E::WrapSome(expr) => literal(expr),
        _ => false,
    }
}

fn closure(e: &Expr) -> Option<DefId> {
    match &e.kind {
        E::Closure(c) => Some(*c),
        E::Cast(x) | E::Upcast(x) => closure(x),
        _ => None,
    }
}

/// What the type parameters that a declared type mentions are in the function: one of its own, or
/// (none) something else. None at all: they are the function's.
type Params = Option<Vec<Option<TyId>>>;

/// The fields of a dynamic type in the objects std's function `f` gives, of type `ty` at a call,
/// that `f` fills with a value of one of its type parameters: the `reason` of
/// `Promise.allSettled`'s results. No store in the program shows what they hold.
pub(super) fn filled_fields(cx: &Ctx, f: DefId, ty: TyId, out: &mut FxHashMap<(DefId, u32), bool>) {
    let Some(ret) = cx.try_fn(f).map(|i| i.ret) else {
        return;
    };
    if !cx.ty.mentions_param(ret) {
        return;
    }
    let mut seen = FxHashSet::default();
    let mut work: Vec<(TyId, TyId, Params)> = vec![(ret, ty, None)];
    while let Some((decl, ty, env)) = work.pop() {
        if decl == ty || !seen.insert((decl, ty)) {
            continue;
        }
        let of = |t: TyId| match (cx.ty.kind(t), &env) {
            (TyKind::Param(_), None) => Some(t),
            (TyKind::Param(i), Some(env)) => env.get(*i as usize).copied().flatten(),
            _ => None,
        };
        let (d, args, e, targs) = match (cx.ty.kind(decl), cx.ty.kind(ty)) {
            (TyKind::Param(_), _) => continue,
            (TyKind::Adt(d, args), TyKind::Adt(e, targs)) => (*d, args, *e, targs),
            // What an async function gives is declared without its promise.
            (k, &TyKind::Promise(v, _)) if !matches!(k, TyKind::Promise(..)) => {
                work.push((decl, v, env));
                continue;
            }
            (k, t) => {
                let (a, b) = (crate::types::children(k), crate::types::children(t));
                work.extend(a.into_iter().zip(b).map(|(a, b)| (a, b, env.clone())));
                continue;
            }
        };
        let both = args.iter().zip(targs);
        work.extend(both.map(|(&a, &b)| (a, b, env.clone())));
        // A type without parameters of its own is written with those of where it is.
        let inner = match args.is_empty() {
            true => env.clone(),
            false => Some(args.iter().map(|&a| of(a)).collect::<Vec<_>>()),
        };
        match (&cx.info[d.0 as usize], &cx.info[e.0 as usize]) {
            (DefInfo::Enum(a), DefInfo::Enum(b)) => {
                let a = a.variants.iter().flat_map(|v| &v.payload);
                let b: Vec<TyId> = (b.variants.iter())
                    .flat_map(|v| v.payload.iter().copied())
                    .collect();
                // The members of a union are in an order of their types: an object type's is the
                // one with its fields.
                work.extend(a.zip(&b).map(|(&a, &at)| {
                    let same =
                        |&b: &TyId| fields(cx, a).is_some() && fields(cx, a) == fields(cx, b);
                    let b = b.iter().copied().find(same).unwrap_or(at);
                    (a, b, inner.clone())
                }));
            }
            (DefInfo::Adt(a), DefInfo::Adt(b)) if d != e => {
                for (i, (x, y)) in a.fields.iter().zip(&b.fields).enumerate() {
                    if matches!(cx.ty.kind(x.ty), TyKind::Param(_)) && types::is_dynamic(cx, y.ty) {
                        let own = match (cx.ty.kind(x.ty), &inner) {
                            (TyKind::Param(i), Some(env)) => {
                                env.get(*i as usize).copied().flatten()
                            }
                            _ => Some(x.ty),
                        };
                        // One type may be filled by several functions: a value goes first.
                        let error = own.is_some_and(|t| an_error(cx, f, t));
                        *out.entry((e, i as u32)).or_insert(error) &= error;
                    }
                    work.push((x.ty, y.ty, inner.clone()));
                }
            }
            _ => {}
        }
    }
}

/// The names of the fields of class or object type `t`.
fn fields<'c>(cx: &'c Ctx, t: TyId) -> Option<Vec<&'c str>> {
    let TyKind::Adt(d, _) = cx.ty.kind(t) else {
        return None;
    };
    let a = cx.adt(*d)?;
    Some(a.fields.iter().map(|f| f.name.as_str()).collect())
}

/// Is `t` a type parameter of function `d` that is only what the promises `d` takes reject with
/// (the `E` of `promiseCatch<T, E, G>(p: Promise<T, E>, …)`)?
fn an_error(cx: &Ctx, d: DefId, t: TyId) -> bool {
    let (TyKind::Param(_), Some(Def::Fn(f))) = (cx.ty.kind(t), &cx.defs[d.0 as usize]) else {
        return false;
    };
    let (mut error, mut value) = (false, false);
    for p in &f.params {
        cx.ty.visit(f.body.locals[p.local.0 as usize].ty, &mut |k| {
            if let TyKind::Promise(v, e) = k {
                error |= *e == t;
                value |= *v == t;
            }
        });
    }
    error && !value
}

fn is_std(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_some_and(|i| cx.scopes[i.module].is_std)
}
