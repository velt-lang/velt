//! A round that goes on from a round before, instead of checking the program from the start
//! (#5671).
//!
//! While the throws sets of function types grow (`throws::fn_types`), a round finds little new:
//! in a program on a large reactive library the later ones changed 1 to 10 of 12,000 declarations
//! and gave another result for 1 to 30 of 5,700 bodies. Such a round starts from the context
//! kept after a whole round's bodies ([`Kept`]):
//!
//! 1. The program is collected again with the grown sets into a context of its own, whose type
//!    table starts as the kept one's. Equal types are then the same `TyId`, so a declaration
//!    changed exactly when its record differs ([`keys`]). Where the two did not make the same
//!    definitions, or many differ, the round is a whole one.
//! 2. The changed records replace the kept ones ([`patch`]).
//! 3. The bodies that name a changed definition, or hold a site whose set grew, are forgotten
//!    (`body::recheck::forget_all`) and checked again, and those that name a function whose
//!    result is another one now ([`again`]).
//! 4. The passes after the bodies run, which find what the sets grow by.
//!
//! What such a round reports is dropped: once the sets grow no more, a whole round with them
//! gives the program and its diagnostics. A body wrongly left as it was can only hide growth,
//! which that round finds; the rounds then go on from it.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::body::recheck;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FieldInfo, FnSource, ParamSig};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, Pat, TyId, TyKind};
use crate::kept_reload::hash_of;
use crate::throws::FnTypeSeeds;
use crate::visit_ref::{self, Visit};

/// More than one in this many declarations changed: a whole round costs less than looking for
/// what they reach.
const MANY: usize = 20;

/// How many times the bodies to check again may turn out to be more, by the results of those
/// checked again.
const WIDENED: usize = 4;

/// A whole round's context from after its bodies' check, and what it takes to go on from it.
pub(crate) struct Kept<'m> {
    cx: Ctx<'m>,
    /// The bodies that name each definition, once asked for.
    named_by: std::cell::OnceCell<FxHashMap<DefId, Vec<DefId>>>,
}

impl<'m> Kept<'m> {
    pub(crate) fn new(cx: &Ctx<'m>) -> Self {
        Kept {
            cx: cx.clone(),
            named_by: Default::default(),
        }
    }

    /// The type table a program is collected with to go on from here.
    pub(crate) fn types(&self) -> crate::types::Types {
        self.cx.ty.clone()
    }

    /// Can a round with `seeds` go on from here: do they add to the sets, and nothing else?
    pub(crate) fn serves(&self, seeds: &FnTypeSeeds) -> bool {
        self.cx.fn_sites.seeds.only_sets_differ(seeds)
    }

    /// The context of the round with the program collected in `fresh`, its bodies checked:
    /// `None` when it takes a whole round.
    pub(crate) fn go_on(&self, fresh: Ctx<'m>) -> Option<Ctx<'m>> {
        let before = self.cx.collected_keys.as_deref()?;
        let now = keys(&fresh);
        if before.len() != now.len() || fresh.load_refused() {
            eprintln!("PROBE refused: {} definitions, {} before; first other at {:?}", now.len(), before.len(), before.iter().zip(&now).position(|(a, b)| a != b).map(|i| (i, format!("{:?}", self.cx.def_spans[i]), match (&self.cx.info[i], &fresh.info[i]) { (DefInfo::Fn(a), DefInfo::Fn(b)) => (a.name.clone(), b.name.clone()), (DefInfo::Adt(a), DefInfo::Adt(b)) => (a.name.clone(), b.name.clone()), (DefInfo::Enum(a), DefInfo::Enum(b)) => (a.name.clone(), b.name.clone()), (DefInfo::Iface(a), DefInfo::Iface(b)) => (a.name.clone(), b.name.clone()), _ => Default::default() })));
            return None;
        }
        let changed: Vec<DefId> = (before.iter().zip(&now).enumerate())
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| DefId(i as u32))
            .collect();
        if changed.len() > now.len() / MANY {
            eprintln!("PROBE refused: {} changed", changed.len());
            return None;
        }
        let named_by = self.named_by.get_or_init(|| named_by(&self.cx));
        let mut again: FxHashSet<DefId> = Default::default();
        let recorded = |d: DefId| recheck::recorded_at(&self.cx, d).is_some();
        let mut add = |d: DefId| {
            let readers = named_by.get(&d).into_iter().flatten().copied();
            let new = readers.chain([d]).filter(|&b| recorded(b));
            new.fold(false, |more, b| again.insert(b) || more)
        };
        for &d in &changed {
            add(d);
        }
        let hinted = self.cx.fn_sites.seeds.other_hints(&fresh.fn_sites.seeds);
        for d in holding(&self.cx, &fresh.fn_sites.seeds).into_iter().chain(hinted) {
            add(d);
        }
        let mut sets = Some(fresh);
        for _ in 0..WIDENED {
            let mut cx = self.cx.clone();
            (cx.goes_on, cx.went_on) = (false, true);
            let fresh = sets.take()?;
            cx.ty = fresh.ty.clone();
            patch(&mut cx, &fresh, &changed);
            cx.fn_sites.go_on(&fresh.fn_sites);
            sets = Some(fresh);
            let mut bodies: Vec<DefId> = again.iter().copied().collect();
            bodies.sort_by_key(|&d| (recheck::recorded_at(&self.cx, d), d.0));
            check_again(&mut cx, sets.as_ref()?, &bodies, &changed)?;
            let results = |cx: &Ctx, d: DefId| match cx.global(d) {
                Some(g) => (g.ty, None),
                None => (cx.fn_info(d).ret, cx.fn_info(d).throws),
            };
            let mut more = false;
            for d in bodies {
                if results(&cx, d) != results(&self.cx, d) {
                    let readers = named_by.get(&d).into_iter().flatten().copied();
                    for b in readers.filter(|&b| recorded(b)) {
                        more |= again.insert(b);
                    }
                }
            }
            if !more {
                crate::round_probe::went_on(&cx, &again.iter().copied().collect::<Vec<_>>(), &changed);
                return Some(cx);
            }
        }
        None
    }
}

/// Checks the bodies of `bodies` again in `cx`, whose records of `changed` are `fresh`'s, and walks
/// what they reach of std; `None` when that takes std code this context has not got.
fn check_again<'m>(
    cx: &mut Ctx<'m>,
    fresh: &Ctx<'m>,
    bodies: &[DefId],
    changed: &[DefId],
) -> Option<()> {
    recheck::forget_all(cx, bodies).ok()?;
    // A module constant is as it was collected: without a type of its own, unless it is written.
    for &d in bodies {
        if let Some(new @ DefInfo::Global(_)) = fresh.info.get(d.0 as usize) {
            cx.info[d.0 as usize] = new.clone();
        }
    }
    for &d in changed {
        if let (DefInfo::Fn(f), DefInfo::Fn(new)) =
            (&mut cx.info[d.0 as usize], &fresh.info[d.0 as usize])
        {
            // A body left as it is (it was never checked, or not by itself) keeps its result.
            if f.state == BodyState::Unchecked {
                f.ret = new.ret;
                f.throws = new.throws;
            }
        }
    }
    for &d in bodies {
        match cx.global(d) {
            Some(_) => crate::body::ensure_global(cx, d),
            None => crate::body::ensure_body(cx, d),
        }
    }
    crate::body::lazy_std::reach_again(cx, bodies);
    (!cx.std_missed && !cx.load_refused()).then_some(())
}

/// What the bodies' check reads of each declaration that holds types, as a hash, right after the
/// program was collected: two contexts with one type table have equal hashes for equal ones.
pub(crate) fn keys(cx: &Ctx) -> Vec<u64> {
    (0..cx.defs.len())
        .map(|i| match &cx.info[i] {
            DefInfo::Fn(f) => {
                let head = (&f.name, f.span, params(&f.params), f.ret, f.throws);
                let this = f.this.as_ref().map(|t| t.ty);
                hash_of(&(head, this, &f.generics, &f.declared_throws))
            }
            DefInfo::Adt(a) => hash_of(&(
                (&a.name, a.span, fields(&a.fields)),
                (a.base, &a.implements, &a.generics),
            )),
            DefInfo::Enum(e) => {
                let payloads: Vec<_> = e.variants.iter().map(|v| (&v.name, &v.payload)).collect();
                hash_of(&(&e.name, e.span, payloads, &e.generics))
            }
            DefInfo::Iface(x) => {
                let methods: Vec<_> = (x.methods.iter())
                    .map(|m| (&m.name, params(&m.params), m.ret, &m.throws, &m.generics))
                    .collect();
                let head = (&x.name, x.span, fields(&x.fields), methods);
                hash_of(&(head, &x.parents, &x.generics))
            }
            DefInfo::Global(g) => hash_of(&(&g.name, g.span, g.ty)),
        })
        .collect()
}

fn params(ps: &[ParamSig]) -> Vec<TyId> {
    ps.iter().map(|p| p.ty).collect()
}

fn fields(fs: &[FieldInfo]) -> Vec<(&str, TyId, TyId)> {
    let one = |f| -> (&str, TyId, TyId) {
        let f: &FieldInfo = f;
        (&f.name, f.ty, f.declared)
    };
    fs.iter().map(one).collect()
}

/// Gives the declarations `changed` of `cx` the types they have in `fresh`. What the bodies'
/// check added to their records (defaults, modes) stays.
fn patch<'m>(cx: &mut Ctx<'m>, fresh: &Ctx<'m>, changed: &[DefId]) {
    let set_params = |to: &mut [ParamSig], from: &[ParamSig]| {
        for (p, n) in to.iter_mut().zip(from) {
            p.ty = n.ty;
        }
    };
    let set_fields = |to: &mut [FieldInfo], from: &[FieldInfo]| {
        for (f, n) in to.iter_mut().zip(from) {
            (f.ty, f.declared) = (n.ty, n.declared);
        }
    };
    for &d in changed {
        match (&mut cx.info[d.0 as usize], &fresh.info[d.0 as usize]) {
            (DefInfo::Fn(f), DefInfo::Fn(n)) => {
                set_params(&mut f.params, &n.params);
                f.generics = n.generics.clone();
                f.declared_throws = n.declared_throws.clone();
                if let (Some(t), Some(n)) = (&mut f.this, &n.this) {
                    t.ty = n.ty;
                }
            }
            (DefInfo::Adt(a), DefInfo::Adt(n)) => {
                set_fields(&mut a.fields, &n.fields);
                (a.base, a.implements) = (n.base, n.implements.clone());
                a.generics = n.generics.clone();
            }
            (DefInfo::Enum(e), DefInfo::Enum(n)) => {
                e.variants = n.variants.clone();
                e.generics = n.generics.clone();
            }
            (DefInfo::Iface(x), DefInfo::Iface(n)) => {
                set_fields(&mut x.fields, &n.fields);
                for (m, n) in x.methods.iter_mut().zip(&n.methods) {
                    set_params(&mut m.params, &n.params);
                    (m.ret, m.throws) = (n.ret, n.throws.clone());
                    m.generics = n.generics.clone();
                }
                x.parents = n.parents.clone();
                x.generics = n.generics.clone();
            }
            (DefInfo::Global(g), DefInfo::Global(n)) => g.ty = n.ty,
            _ => {}
        }
    }
    for (i, n) in cx.impls.iter_mut().zip(&fresh.impls) {
        if i.iface == n.iface && i.methods == n.methods {
            (i.ty, i.iface_args) = (n.ty, n.iface_args.clone());
        }
    }
    // Answers about types that depend on what the declarations hold.
    cx.impl_index = Default::default();
    cx.canon_memo.clear();
    cx.canon_errors.clear();
    cx.error_member_memo.clear();
    cx.error_outside_memo.clear();
    cx.ext_memo.clear();
    cx.ext_exists_memo.clear();
    cx.never_call_memo.clear();
    cx.shared_memo.clear();
    cx.canon_parts.borrow_mut().clear();
}

/// The bodies (by their function; a closure counts for the one it is in) that hold a site whose
/// set in `seeds` is not the one `cx` was checked with.
fn holding(cx: &Ctx, seeds: &FnTypeSeeds) -> Vec<DefId> {
    let grown = cx.fn_sites.seeds.grown_sites(seeds);
    if grown.is_empty() {
        return vec![];
    }
    let mut by_file: FxHashMap<velt_common::FileId, Vec<Span>> = Default::default();
    for s in grown {
        by_file.entry(s.file).or_default().push(s);
    }
    (0..cx.defs.len())
        .map(|i| DefId(i as u32))
        .filter(|&d| {
            let spans = match &cx.info[d.0 as usize] {
                DefInfo::Fn(f) => match f.source.get() {
                    Some(FnSource::Decl(d)) => vec![d.body.span],
                    Some(FnSource::Default(_, b)) => vec![b.span],
                    None => vec![],
                },
                DefInfo::Global(g) => {
                    let written = [g.src.ann.map(|t| t.span), g.src.init.map(|e| e.span)];
                    written.into_iter().flatten().collect()
                }
                _ => vec![],
            };
            spans.iter().any(|at| {
                let inside = |s: &Span| at.lo <= s.lo && s.hi <= at.hi;
                (by_file.get(&at.file)).is_some_and(|sites| sites.iter().any(inside))
            })
        })
        .collect()
}

/// The bodies that name each definition: in a call, a value or a pattern, or in the type of an
/// expression or a local. A closure's body counts for the function it is in.
fn named_by(cx: &Ctx) -> FxHashMap<DefId, Vec<DefId>> {
    let mut out: FxHashMap<DefId, Vec<DefId>> = Default::default();
    let mut in_types: FxHashMap<TyId, std::rc::Rc<[DefId]>> = Default::default();
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        if recheck::recorded_at(cx, d).is_none() {
            continue;
        }
        let mut names = Names {
            cx,
            in_types: &mut in_types,
            found: Default::default(),
        };
        match (&cx.defs[i], &cx.info[i]) {
            (Some(Def::Fn(f)), _) => names.function(f, 0),
            (_, DefInfo::Global(g)) => {
                names.ty(g.ty);
                if let Some(e) = &g.init {
                    names.code(0, &mut |w| visit_ref::expr(e, w));
                }
            }
            _ => {}
        }
        for n in names.found {
            out.entry(n).or_default().push(d);
        }
    }
    out
}

/// Closures nested deeper than this in one another are not looked into.
const MAX_CLOSURES: u32 = 64;

struct Names<'a, 'm> {
    cx: &'a Ctx<'m>,
    in_types: &'a mut FxHashMap<TyId, std::rc::Rc<[DefId]>>,
    found: FxHashSet<DefId>,
}

impl Names<'_, '_> {
    fn function(&mut self, f: &FnDef, depth: u32) {
        self.ty(f.ret);
        for l in &f.body.locals {
            self.ty(l.ty);
        }
        self.code(depth, &mut |w| visit_ref::block(&f.body.block, w));
    }

    /// What `walk` goes over, and the closures made there.
    fn code(&mut self, depth: u32, walk: &mut dyn FnMut(&mut Walk)) {
        let mut closures = vec![];
        walk(&mut Walk {
            names: self,
            closures: &mut closures,
        });
        for c in closures {
            if let (Some(Def::Fn(f)), true) = (&self.cx.defs[c.0 as usize], depth < MAX_CLOSURES) {
                self.function(f, depth + 1);
            }
        }
    }

    fn ty(&mut self, t: TyId) {
        let defs = defs_in(self.cx, t, self.in_types);
        self.found.extend(defs.iter().copied());
    }

    fn tys(&mut self, ts: &[TyId]) {
        ts.iter().for_each(|&t| self.ty(t));
    }
}

/// The definitions named in type `t` (not in what they declare).
fn defs_in(
    cx: &Ctx,
    t: TyId,
    memo: &mut FxHashMap<TyId, std::rc::Rc<[DefId]>>,
) -> std::rc::Rc<[DefId]> {
    if let Some(v) = memo.get(&t) {
        return v.clone();
    }
    memo.insert(t, [].into());
    let kind = cx.ty.kind(t);
    let mut out: Vec<DefId> = match kind {
        TyKind::Adt(d, _) | TyKind::Dyn(d, _) => vec![*d],
        _ => vec![],
    };
    for c in crate::types::contents(kind) {
        out.extend(defs_in(cx, c, memo).iter().copied());
    }
    out.sort_unstable();
    out.dedup();
    let out: std::rc::Rc<[DefId]> = out.into();
    memo.insert(t, out.clone());
    out
}

struct Walk<'w, 'a, 'm> {
    names: &'w mut Names<'a, 'm>,
    closures: &'w mut Vec<DefId>,
}

impl Visit for Walk<'_, '_, '_> {
    fn expr(&mut self, e: &Expr) {
        let n = &mut *self.names;
        n.ty(e.ty);
        match &e.kind {
            E::Global(d) => {
                n.found.insert(*d);
            }
            E::FnRef(d, ts) => {
                n.found.insert(*d);
                n.tys(ts);
            }
            E::Closure(d) => self.closures.push(*d),
            E::Call { callee, .. } => match callee {
                Callee::Def(d, ts) => {
                    n.found.insert(*d);
                    n.tys(ts);
                }
                Callee::ParamMethod { iface, .. } => {
                    n.found.insert(*iface);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn pat(&mut self, p: &Pat) {
        self.names.ty(p.ty);
    }

    fn local(&mut self, _l: LocalId) {}
}
