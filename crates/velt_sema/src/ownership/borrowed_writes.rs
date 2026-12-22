//! What the program's functions write through a param or capture they only borrow, for lowering
//! (#5375). Lowering marks a borrowed param `readonly frozen` and a release build then reads its
//! fields once around a loop, which is wrong when a call in the loop writes the object: through
//! that param (a closure's params stay `Borrow`, and so does one written through an upcast or a
//! function value), or through another param that is the same object. No mode says either.
//!
//! So a function that may call such a writer, or a function not known where it is called, marks no
//! param of a type such a writer may write (velt_vir `param_attrs.rs`). One rule by type and call
//! graph, whatever way the object takes. It runs after every check: no program is refused for it.

use rustc_hash::{FxHashMap, FxHashSet};

use super::infer::with_body;
use super::patch::{call_target, Target};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, PassMode, TyId, TyKind, UseMode,
};
use crate::visit;

/// `hir::Program::runs_writers`, `written_types` and `writes_values`.
#[derive(Default)]
pub(crate) struct BorrowedWrites {
    pub runs: FxHashSet<DefId>,
    pub types: FxHashSet<DefId>,
    pub values: bool,
}

pub(crate) fn borrowed_writes(cx: &mut Ctx) -> BorrowedWrites {
    // The changes of what a param holds are evidence in every program here.
    let frozen_reads = std::mem::replace(&mut cx.frozen_reads, true);
    let mut slots: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for group in super::mutation::vtable_groups(cx) {
        for &m in &group {
            slots.entry(m).or_default().extend(group.iter().copied());
        }
    }
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let mut runs: FxHashSet<DefId> = FxHashSet::default();
    let mut written: Vec<TyId> = vec![];
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        if !matches!(cx.defs[i], Some(Def::Fn(_))) {
            continue;
        }
        with_body(cx, d, |cx, f| {
            let types = written_params(cx, d, f);
            let (callees, unknown) = callees(cx, f, &slots);
            if unknown || !types.is_empty() {
                runs.insert(d);
            }
            bounds(cx, d, &types, &mut written);
            written.extend(types);
            for c in callees {
                callers.entry(c).or_default().push(d);
            }
            false
        });
    }
    cx.frozen_reads = frozen_reads;
    let mut work: Vec<DefId> = runs.iter().copied().collect();
    while let Some(d) = work.pop() {
        for u in callers.get(&d).into_iter().flatten() {
            if runs.insert(*u) {
                work.push(*u);
            }
        }
    }
    let (types, values) = reached(cx, written);
    BorrowedWrites {
        runs,
        types,
        values,
    }
}

/// The types of the params and captures `f` changes while it only borrows them.
fn written_params(cx: &mut Ctx, d: DefId, f: &mut FnDef) -> Vec<TyId> {
    if !(f.params.iter()).any(|p| p.mode == PassMode::Borrow && !cx.is_copy(p.ty)) {
        return vec![];
    }
    let ev = super::evidence::collect_in(cx, d, f);
    let mut written: FxHashSet<LocalId> = ev.mutated;
    written.extend(ev.weak);
    written.extend(ev.modified);
    visit::exprs_mut(&mut f.body.block, &mut |e: &mut Expr| {
        let place = match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => &**place,
            E::Field {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::Index {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::UnwrapSome(_, UseMode::BorrowMut) => e,
            _ => return,
        };
        // A local assigned as a whole is bound anew: the caller's value stays.
        if !matches!(place.kind, E::Local(..)) {
            written.extend(super::derived::roots(cx, place).locals);
        }
    });
    let edges = super::derived::edges(cx, f);
    // Bounded: each round adds a local.
    loop {
        let before = written.len();
        for e in &edges {
            if written.contains(&e.bound) {
                written.extend(e.src);
            }
        }
        if written.len() == before {
            break;
        }
    }
    let locals = &f.body.locals;
    (f.params.iter())
        .filter(|p| p.mode == PassMode::Borrow)
        .filter(|p| written.contains(&p.local) || locals[p.local.0 as usize].mutable)
        .map(|p| p.ty)
        .collect()
}

/// The functions `f` may run, and whether it may run one not known here.
fn callees(cx: &Ctx, f: &mut FnDef, slots: &FxHashMap<DefId, Vec<DefId>>) -> (Vec<DefId>, bool) {
    let (mut out, mut unknown) = (vec![], false);
    visit::exprs_mut(&mut f.body.block, &mut |e: &mut Expr| match &e.kind {
        E::Await(_) => unknown = true,
        // A closure or function made a value here may be called by what it is given to.
        E::Closure(d) | E::FnRef(d, _) => out.push(*d),
        E::New { def, .. } => out.extend(cx.adt(*def).and_then(|a| a.ctor)),
        E::Call {
            callee: Callee::Intrinsic(_),
            ..
        } => {}
        E::Call {
            callee: Callee::Indirect(c),
            ..
        } => match &c.kind {
            E::Closure(_) | E::FnRef(..) => {}
            E::Global(g) => match super::evidence::global_closure(cx, *g) {
                Some(d) => out.push(d),
                None => unknown = true,
            },
            _ => unknown = true,
        },
        E::Call { callee, args } => match call_target(cx, callee, args) {
            Some(Target::Fn(d)) => {
                out.push(d);
                if matches!(callee, Callee::Virtual { .. }) {
                    out.extend(slots.get(&d).into_iter().flatten());
                }
            }
            _ => unknown = true,
        },
        _ => {}
    });
    (out, unknown)
}

/// The bounds of the type parameters the `written` types of function `d` mention: any type given
/// for one is one of its bound's.
fn bounds(cx: &Ctx, d: DefId, written: &[TyId], out: &mut Vec<TyId>) {
    let mut params = vec![];
    for &t in written {
        crate::types::collect_params(&cx.ty, t, &mut params);
    }
    let DefInfo::Fn(info) = &cx.info[d.0 as usize] else {
        return;
    };
    for p in params {
        let g = &info.generics;
        out.extend(g.constraints.get(p as usize).copied().flatten());
        for b in g.bounds.get(p as usize).into_iter().flatten() {
            out.extend(b.args.iter().copied());
            out.extend(implementors(cx, b.iface));
        }
    }
}

fn implementors(cx: &Ctx, iface: DefId) -> Vec<TyId> {
    let of = cx.impls.iter().filter(|i| i.iface == iface);
    of.map(|i| i.ty).collect()
}

/// The classes, structs and enums below `work` (through fields, elements, payloads, type
/// arguments, the types implementing an interface and class hierarchies), and whether an array
/// or tuple is.
fn reached(cx: &Ctx, mut work: Vec<TyId>) -> (FxHashSet<DefId>, bool) {
    let (mut out, mut values) = (FxHashSet::default(), false);
    if work.is_empty() {
        return (out, values);
    }
    let mut below: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let mut instances: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        if let Some((b, _)) = (cx.adt(d).and_then(|a| a.base)).and_then(|b| cx.class_of(b)) {
            below.entry(b).or_default().push(d);
        }
    }
    for t in (0..cx.ty.table.len() as u32).map(TyId) {
        if let TyKind::Adt(d, _) = cx.ty.kind(t) {
            instances.entry(*d).or_default().push(t);
        }
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    while let Some(t) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t) {
            TyKind::Adt(d, args) => {
                work.extend(args.iter().copied());
                out.insert(*d);
                if let Some(e) = cx.enum_info(*d) {
                    work.extend(e.variants.iter().flat_map(|v| v.payload.iter()).copied());
                } else if let Some(a) = cx.adt(*d) {
                    work.extend(a.fields.iter().map(|f| f.ty).chain(a.base));
                }
                // A subclass stands for each of its instances in the program.
                for s in below.get(d).into_iter().flatten() {
                    out.insert(*s);
                    work.extend(instances.get(s).into_iter().flatten().copied());
                }
            }
            TyKind::Array(e) => {
                values = true;
                work.push(*e);
            }
            TyKind::Tuple(ts) => {
                values = true;
                work.extend(ts.iter().copied());
            }
            TyKind::Option(e, _) | TyKind::Shared(e) => work.push(*e),
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                work.extend([*a, *b]);
            }
            TyKind::Dyn(iface, args) => {
                work.extend(args.iter().copied());
                work.extend(implementors(cx, *iface));
            }
            // Not reduced here: any type.
            TyKind::Op(..) => {
                values = true;
                let every = (0..cx.defs.len() as u32).map(DefId);
                out.extend(every.filter(|d| matches!(cx.defs[d.0 as usize], Some(Def::Adt(_)))));
            }
            _ => {}
        }
    }
    (out, values)
}
