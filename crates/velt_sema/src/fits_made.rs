//! The arms of a type assertion on a union that take a value held by another member which fits
//! the asserted one (`(u as Wide)` of a `Pair | Wide`, body/expr/assertion_fits.rs), taken out
//! again in a program that never puts a value of that other member into a union. The arm makes
//! the asserted type one whose values may be views, which every read of that type then tests
//! for; without it the program's code is what it is without the assertion.
//!
//! A member is made by a union value written or converted from it ([`E::Variant`]), and by a
//! conversion to a type that holds a union with it: from an `any`, or between types of one
//! layout. An arm kept converts too, so those are followed until nothing is added. Every body is
//! read, std's and generated ones included, but only in a program with such an arm. A member
//! missed would stop the assertion with its `TypeError`, as before there were such arms.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{
    Arm, Body, Callee, Def, Expr, ExprKind as E, Intrinsic, Lit, LocalDef, PatKind as P, TyId,
    TyKind,
};
use crate::visit::{self, VisitMut};
use crate::visit_ref;

/// The name of the variable such an arm binds the member's value to.
pub(crate) const FITS: &str = "<fits>";

/// The type of the member the arm `a` takes, when it is one of these arms.
fn fitting(a: &Arm, locals: &[LocalDef]) -> Option<TyId> {
    let P::Variant { args, .. } = &a.pat.kind else {
        return None;
    };
    match args.as_slice() {
        [b] => match b.kind {
            P::Binding(l, _) if locals[l.0 as usize].name == FITS => Some(b.ty),
            _ => None,
        },
        _ => None,
    }
}

/// What some code makes: the members put into unions, and the types converted to.
#[derive(Default)]
struct Made {
    members: FxHashSet<TyId>,
    targets: FxHashSet<TyId>,
}

impl Made {
    fn note(&mut self, e: &Expr) {
        match &e.kind {
            E::Variant { args, .. } => self.members.extend(args.iter().map(|a| a.ty)),
            E::Upcast(_)
            | E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                ..
            } => {
                self.targets.insert(e.ty);
            }
            _ => {}
        }
    }
}

/// Takes out the arms whose member the program never makes (module docs).
pub(crate) fn strip_unmade(cx: &mut Ctx) {
    // What a program makes isn't known in a unit: a package's arms stay there.
    if cx.units_stage == crate::units::Stage::Std {
        return;
    }
    let own: Vec<usize> = (cx.unit_fns().into_iter())
        .filter(|&d| (cx.try_fn(d)).is_some_and(|f| !cx.scopes[f.module].is_std))
        .map(|d| d.0 as usize)
        .collect();
    let has_arm = |cx: &Ctx, i: usize| {
        matches!(cx.defs.get(i), Some(Some(Def::Fn(f)))
            if f.body.locals.iter().any(|l| l.name == FITS))
    };
    let with: FxHashSet<usize> = own.iter().copied().filter(|&i| has_arm(cx, i)).collect();
    if with.is_empty() {
        return;
    }
    let mut made = Made::default();
    let mut arms: Vec<(TyId, Made)> = vec![];
    let mut generic = false;
    let own: FxHashSet<usize> = own.into_iter().collect();
    for (i, d) in cx.defs.iter().enumerate() {
        let mut found = Made::default();
        match d {
            Some(Def::Fn(f)) if with.contains(&i) => scan_with_arms(&f.body, &mut found, &mut arms),
            Some(Def::Fn(f)) => visit_ref::exprs(&f.body.block, &mut |e| found.note(e)),
            Some(Def::Global(g)) => visit_ref::exprs_in(&g.init, &mut |e| found.note(e)),
            _ => continue,
        }
        // Generic code of the program's may make any member; std's holds only what it is given.
        generic |= own.contains(&i)
            && (found.members.iter().chain(&found.targets)).any(|&t| cx.has_type_params(t));
        made.members.extend(found.members);
        made.targets.extend(found.targets);
    }
    if generic {
        return;
    }
    let mut seen = FxHashSet::default();
    let mut members = FxHashSet::default();
    add(cx, made, &mut members, &mut seen);
    // An arm kept makes what it converts to.
    loop {
        let (kept, rest): (Vec<_>, Vec<_>) =
            (arms.into_iter()).partition(|(m, _)| members.contains(&cx.canon(*m)));
        arms = rest;
        if kept.is_empty() {
            break;
        }
        for (_, made) in kept {
            add(cx, made, &mut members, &mut seen);
        }
    }
    let unmade: FxHashSet<TyId> = arms.into_iter().map(|(m, _)| m).collect();
    if unmade.is_empty() {
        return;
    }
    let (never, string) = (cx.ty.never, cx.ty.str_);
    for i in with {
        if let Some(Some(Def::Fn(f))) = cx.defs.get_mut(i) {
            let Body { locals, block } = &mut f.body;
            let mut strip = Strip {
                locals,
                unmade: &unmade,
                never,
                string,
            };
            visit::block(block, &mut strip);
        }
    }
}

/// What `b` makes, and its arms with what each makes.
fn scan_with_arms(b: &Body, made: &mut Made, arms: &mut Vec<(TyId, Made)>) {
    let mut inside: FxHashSet<*const Expr> = FxHashSet::default();
    visit_ref::exprs(&b.block, &mut |e| {
        if inside.contains(&std::ptr::from_ref(e)) {
            return;
        }
        made.note(e);
        let E::Match { arms: all, .. } = &e.kind else {
            return;
        };
        for a in all {
            if let Some(m) = fitting(a, &b.locals) {
                let mut own = Made::default();
                visit_ref::exprs_in(&a.body, &mut |x| {
                    inside.insert(std::ptr::from_ref(x));
                    own.note(x);
                });
                arms.push((m, own));
            }
        }
    });
}

/// Adds to `members` what `made` puts into unions, and every member of the unions the types it
/// converts to hold.
fn add(cx: &mut Ctx, made: Made, members: &mut FxHashSet<TyId>, seen: &mut FxHashSet<TyId>) {
    for m in made.members {
        members.insert(cx.canon(m));
    }
    let mut work: Vec<TyId> = made.targets.into_iter().collect();
    while let Some(t) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        if let Some(ms) = cx.union_members(t) {
            for m in ms {
                members.insert(cx.canon(m));
                work.push(m);
            }
            continue;
        }
        if let TyKind::Adt(d, args) = cx.ty.kind(t).clone() {
            let fields: Vec<TyId> = (cx.adt(d).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| f.ty))
                .collect();
            for f in fields {
                work.push(cx.subst(f, &args));
            }
        }
        let mut inner = vec![];
        cx.ty.any_in(t, &mut |x, _| {
            inner.push(x);
            false
        });
        work.extend(inner);
    }
}

struct Strip<'a> {
    locals: &'a [LocalDef],
    unmade: &'a FxHashSet<TyId>,
    never: TyId,
    string: TyId,
}

impl VisitMut for Strip<'_> {
    fn expr(&mut self, e: &mut Expr) {
        let E::Match { arms, .. } = &mut e.kind else {
            return;
        };
        for a in arms {
            if fitting(a, self.locals).is_some_and(|m| self.unmade.contains(&m)) {
                let span = a.body.span;
                let text = "TypeError: type assertion failed".to_string();
                let msg = Expr {
                    kind: E::Lit(Lit::Str(text)),
                    ty: self.string,
                    span,
                };
                a.body = Expr {
                    kind: E::Call {
                        callee: Callee::Intrinsic(Intrinsic::Panic),
                        args: vec![msg],
                    },
                    ty: self.never,
                    span,
                };
            }
        }
    }
}
