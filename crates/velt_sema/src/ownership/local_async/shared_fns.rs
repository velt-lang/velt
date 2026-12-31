//! Which closures a program may have in `shared(...)`, for [`super::record`]: only what those change
//! of what they captured is asked, and a program can share one function of a type of its own among
//! thousands of closures (#7066).
//!
//! They are found by type alone, from the types of what the program gives `shared(...)`: a closure
//! literal whose type may be a function type held there, then what that closure captured, and so on.
//! Where a type doesn't say what is in its values (an interface, `any`, a type parameter, most of
//! std's classes, an object that may be another's view), every closure may be there.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::visit_ref::{self, Visit};

use super::types;

/// The closures that may be in `shared(...)`.
pub(super) enum InShared {
    /// No function is.
    NoFn,
    /// Of the closures that captured something, these.
    Only(FxHashSet<DefId>),
    Any,
}

impl InShared {
    /// Is no closure that captured something?
    pub(super) fn is_empty(&self) -> bool {
        match self {
            InShared::NoFn => true,
            InShared::Only(cs) => cs.is_empty(),
            InShared::Any => false,
        }
    }

    pub(super) fn has(&self, c: DefId) -> bool {
        match self {
            InShared::NoFn => false,
            InShared::Only(cs) => cs.contains(&c),
            InShared::Any => true,
        }
    }
}

/// What the program's code gives `shared(...)`, and the types its closure literals are written as.
#[derive(Default)]
struct Code {
    shared: Vec<TyId>,
    closures: FxHashMap<DefId, Vec<TyId>>,
}

impl Visit for Code {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::SharedNew),
                args,
            } => self.shared.extend(args.iter().map(|a| a.ty)),
            E::Closure(c) => self.closures.entry(*c).or_default().push(e.ty),
            _ => {}
        }
    }
}

/// Reads the bodies, and the initializers outside of them.
fn code(cx: &Ctx) -> Code {
    let mut out = Code::default();
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        velt_common::give_up::point();
        match &cx.defs[i] {
            Some(Def::Fn(f)) => visit_ref::block(&f.body.block, &mut out),
            Some(Def::Global(g)) => visit_ref::expr(&g.init, &mut out),
            _ => {}
        }
        for init in crate::inst_sites::inits_of(&cx.info[i]) {
            visit_ref::expr(init, &mut out);
        }
    }
    out
}

/// The closures that may be in a `shared(...)` of the program, outside a lock (module docs).
pub(super) fn closures(cx: &mut Ctx) -> InShared {
    let code = code(cx);
    let mut seen = FxHashSet::default();
    let shared: Vec<TyId> = (code.shared.iter().copied())
        .filter(|t| super::record::may_hold_fn(cx, *t, &mut seen))
        .collect();
    if shared.is_empty() {
        return InShared::NoFn;
    }
    let with_captures: Vec<DefId> = (0..cx.defs.len() as u32)
        .map(DefId)
        .filter(|d| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if !f.captures.is_empty()))
        .collect();
    let views = cx.sees_through_objects();
    let below = types::subclass_map(cx);
    let mut found = FxHashSet::default();
    let mut seen = FxHashSet::default();
    let mut work: Vec<(TyId, String)> = shared
        .into_iter()
        .map(|t| (t, format!("shared:{}", cx.display(t))))
        .collect();
    let mut whys = std::collections::BTreeMap::<String, usize>::new();
    while let Some((t, from)) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        let parts = match cx.ty.kind(t).clone() {
            TyKind::Param(_) | TyKind::Dyn(..) => {
                *whys
                    .entry(format!("{} <- {}", cx.display(t), from))
                    .or_default() += 1;
                continue;
            }
            TyKind::Shared(_) => continue,
            TyKind::FnPtr { .. } | TyKind::Closure(_) => {
                for &c in &with_captures {
                    // One whose literal isn't found may be of any type.
                    let may = |lits: &Vec<TyId>| lits.iter().any(|l| types::may_be(cx, *l, t));
                    if code.closures.get(&c).is_none_or(may) && found.insert(c) {
                        {
                            let n = format!("{} [{}]", cx.fn_info(c).name, cx.display(t));
                            work.extend(captured(cx, c).into_iter().map(|k| (k, n.clone())));
                        }
                    }
                }
                continue;
            }
            TyKind::Adt(d, _) if Some(d) == cx.mutex_ty() || Some(d) == cx.rwlock_ty() => continue,
            TyKind::Adt(d, _) if crate::names_cause::holds_no_cause(cx, d) => continue,
            TyKind::Adt(d, args) => {
                if !says_all(cx, d, views) {
                    *whys
                        .entry(format!("class {} <- {}", cx.display(t), from))
                        .or_default() += 1;
                    continue;
                }
                let subs = below.get(&d).map(Vec::as_slice).unwrap_or(&[]);
                match is_std(cx, d) {
                    // What a class that extends it adds isn't followed.
                    true if !subs.is_empty() => {
                        *whys
                            .entry(format!("sub {} <- {}", cx.display(t), from))
                            .or_default() += 1;
                        continue;
                    }
                    true => args,
                    false => types::adt_parts_below(cx, d, &args, subs),
                }
            }
            k => cx.parts_of(k),
        };
        work.extend(parts.into_iter().map(|p| (p, from.clone())));
    }
    eprintln!(
        "WHY views {views} sees {} closures {} found {}",
        cx.sees_through_objects(),
        with_captures.len(),
        found.len()
    );
    for (w, _) in &whys {
        eprintln!("WHY {w}");
    }
    InShared::Only(found)
}

fn is_std(cx: &Ctx, d: DefId) -> bool {
    matches!(&cx.info[d.0 as usize], DefInfo::Adt(a) if cx.scopes[a.module].is_std)
}

/// Do the fields and type arguments of `d` say what its values hold? Not of most of std's classes,
/// which may keep values in memory of their own, nor of an object that may be a view of another
/// (`views`), but of a union.
fn says_all(cx: &Ctx, d: DefId, views: bool) -> bool {
    match &cx.info[d.0 as usize] {
        DefInfo::Adt(_) if is_std(cx, d) => {
            ["Map", "Set"].iter().any(|n| cx.prelude_adt(n) == Some(d))
        }
        DefInfo::Adt(_) => !views,
        _ => true,
    }
}

/// The types of what closure `c` captured.
fn captured(cx: &Ctx, c: DefId) -> Vec<TyId> {
    match &cx.defs[c.0 as usize] {
        Some(Def::Fn(f)) => (f.captures.iter())
            .map(|k| f.body.locals[k.inner.0 as usize].ty)
            .collect(),
        _ => vec![],
    }
}
