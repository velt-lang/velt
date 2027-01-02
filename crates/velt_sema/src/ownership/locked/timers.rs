//! Functions kept in the locked value that start something which runs on and give nothing back
//! (`this.tick = () => { setTimeout(() => { job.n++; }, 0); }`). Called under the lock (`s.tick()`) such a one uses the
//! value after the lock is free. No type tells, and the program may well be right, so a call by the field it is kept in
//! is warned about; where it can't be told from a function of the callback's own it is refused (`super::kept`).

use rustc_hash::FxHashSet;

use super::facts::Facts;
use super::kept::{captured, holds_object};
use super::regions::{children, pat_locals};
use super::stores::{stored_closures, unshared};
use crate::ctx::Ctx;
use crate::defs::{BodyState, FnKind};
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::visit_ref::{self, Visit};

/// Is `f`, a function value that is called, a field that some closure is stored in which captured an object and may
/// leave something running?
pub(super) fn field_starts_timer(cx: &mut Ctx, f: &Expr) -> bool {
    let mut place = unshared(f);
    while let E::UnwrapSome(x, _) | E::Downcast(x) = &place.kind {
        place = unshared(x);
    }
    let E::Field { base, index, .. } = &place.kind else {
        return false;
    };
    let (Some(class), TyKind::FnPtr { params, ret, .. }) = (adt(cx, base.ty), cx.ty.kind(f.ty))
    else {
        return false;
    };
    let (params, ret, index) = (params.clone(), *ret, *index as usize);
    let fns = super::dispatch::program_fns(cx);
    let mut timers = FxHashSet::default();
    for &d in &fns {
        let info = cx.fn_info(d);
        let same = info.kind == FnKind::Closure
            && info.state == BodyState::Done
            && !info.is_async
            && info.ret == ret
            && info.params.len() == params.len()
            && info.params.iter().zip(&params).all(|(p, t)| p.ty == *t);
        let caps = match cx.defs.get(d.0 as usize) {
            Some(Some(Def::Fn(f))) if same => captured(f),
            _ => continue,
        };
        if holds_object(cx, caps) && hands_over(cx, d, None, &mut FxHashSet::default()) {
            timers.insert(d);
        }
    }
    !timers.is_empty()
        && fns
            .iter()
            .any(|&d| stores_one(cx, d, (class, index), &timers))
}

/// The class or object type of `ty`.
fn adt(cx: &Ctx, ty: TyId) -> Option<DefId> {
    match cx.ty.kind(ty) {
        TyKind::Adt(d, _) => Some(*d),
        _ => None,
    }
}

/// Does function `d` store one of `closures` in field `index` of an object of `class`, or of a class that is one?
fn stores_one(
    cx: &Ctx,
    d: DefId,
    (class, index): (DefId, usize),
    closures: &FxHashSet<DefId>,
) -> bool {
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return false;
    };
    let of = |c: DefId| c == class || cx.class_extends(c, class) || cx.class_extends(class, c);
    let mut found = false;
    visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
        let value = match &e.kind {
            E::Assign { place, value } => match &place.kind {
                E::Field { base, index: i, .. }
                    if *i as usize == index && adt(cx, base.ty).is_some_and(of) =>
                {
                    &**value
                }
                _ => return,
            },
            E::AdtLit { def, fields, .. } if of(*def) => match fields.get(index) {
                Some(x) => x,
                None => return,
            },
            _ => return,
        };
        let mut x = unshared(value);
        while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
            x = unshared(inner);
        }
        let mut stored = vec![];
        stored_closures(x, &mut stored);
        found |= stored.iter().any(|n| closures.contains(n));
    });
    found
}

/// Does function `d` give an object it captured, or one of its parameters `given` (a bit for each), to something that
/// it leaves running: a timer or a task whose closure captured the object, by itself or through functions of the
/// program called by name? Not what it makes, a plain value read before, or a value that threads share.
fn hands_over(
    cx: &mut Ctx,
    d: DefId,
    given: Option<u64>,
    seen: &mut FxHashSet<(DefId, u64)>,
) -> bool {
    if !seen.insert((d, given.unwrap_or(0))) || seen.len() > 100 {
        return false;
    }
    let Some(f) = cx.defs.lend(d) else {
        return false;
    };
    let n = f.captures.len();
    let mut of = FxHashSet::default();
    for (i, p) in f.params.iter().enumerate() {
        let taken = match given {
            None => i < n,
            Some(bits) => i < 64 && bits & (1 << i) != 0,
        };
        if taken && !shared(cx, p.ty) && holds_object(cx, vec![p.ty]) {
            of.insert(p.local);
        }
    }
    let mut body = Body::default();
    visit_ref::block(&f.body.block, &mut body);
    loop {
        let before = of.len();
        for (locals, from) in &body.bound {
            if carries(cx, &of, from) {
                for &l in locals {
                    let t = f.body.locals[l.0 as usize].ty;
                    if !cx.inert(t) && !shared(cx, t) {
                        of.insert(l);
                    }
                }
            }
        }
        if of.len() == before {
            break;
        }
    }
    let mut found = false;
    for (callee, args) in &body.calls {
        let mut bits = 0;
        for (i, a) in args.iter().enumerate().take(64) {
            if carries(cx, &of, a) {
                bits |= 1 << i;
            }
        }
        found |= bits != 0
            && match callee {
                None => true,
                Some(g) if cx.scopes[cx.fn_info(*g).module].is_std => {
                    leaves_running(cx, *g, false, &mut FxHashSet::default())
                }
                Some(g) => cx.fn_info(*g).is_async || hands_over(cx, *g, Some(bits), seen),
            };
        if found {
            break;
        }
    }
    cx.defs.give(d, f);
    found
}

/// Is a value of `t` one that threads share?
fn shared(cx: &mut Ctx, t: TyId) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    matches!(cx.ty.kind(t), TyKind::Shared(_))
        || cx.atomic_value(t).is_some()
        || cx.mutex_value(t).is_some()
}

/// May `e` be one of the objects of the variables `of`, or hold one?
fn carries(cx: &mut Ctx, of: &FxHashSet<LocalId>, e: &Expr) -> bool {
    if cx.inert(e.ty) || shared(cx, e.ty) {
        return false;
    }
    match &e.kind {
        E::Local(l, _) => of.contains(l),
        E::Closure(n) => match cx.defs.get(n.0 as usize) {
            Some(Some(Def::Fn(f))) => f.captures.iter().any(|c| of.contains(&c.outer)),
            _ => false,
        },
        E::Block(b) => match &b.value {
            Some(v) => carries(cx, of, v),
            None => false,
        },
        _ => {
            let mut parts = vec![];
            children(e, &mut parts);
            parts.into_iter().any(|x| carries(cx, of, x))
        }
    }
}

/// What a body gives its variables, and the calls it makes: of a function by name, or (`None`) a task it starts.
#[derive(Default)]
struct Body {
    bound: Vec<(Vec<LocalId>, Expr)>,
    calls: Vec<(Option<DefId>, Vec<Expr>)>,
}

impl Visit for Body {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(x),
            } => self.bound.push((vec![*local], x.clone())),
            S::LetPat { pat: p, init: x }
            | S::ForOf {
                binding: p,
                iter: x,
                ..
            } => {
                let mut ls = vec![];
                pat_locals(p, &mut ls);
                self.bound.push((ls, (**x).clone()));
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } => {
                if let E::Local(l, _) = place.kind {
                    self.bound.push((vec![l], (**value).clone()));
                }
            }
            E::Match { scrutinee, arms } => {
                let mut ls = vec![];
                arms.iter().for_each(|a| pat_locals(&a.pat, &mut ls));
                self.bound.push((ls, (**scrutinee).clone()));
            }
            E::Call { callee, args } => match callee {
                Callee::Def(g, _) => self.calls.push((Some(*g), args.clone())),
                // (What `spawn` is given is a call: its arguments.)
                Callee::Intrinsic(Intrinsic::Spawn) => self.calls.push((None, args.clone())),
                _ => {}
            },
            _ => {}
        }
    }
}

/// Does closure `d` call a function with an object, or a function, that may leave something running with it
/// (`setTimeout(() => { n.id++; }, 0)`, `later(n)`)? `worst`: so may a call whose body isn't known.
pub(super) fn starts_timer(cx: &mut Ctx, d: DefId, worst: bool) -> bool {
    let mut calls = vec![];
    if let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) {
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Call { callee, args } = &e.kind {
                let g = match callee {
                    Callee::Def(g, _) => Some(*g),
                    Callee::Intrinsic(_) => return,
                    _ => None,
                };
                calls.push((g, args.iter().map(|a| a.ty).collect::<Vec<TyId>>()));
            }
        });
    }
    let mut seen = FxHashSet::default();
    calls.into_iter().any(|(g, args)| {
        args.into_iter().any(|t| !cx.inert(t))
            && g.map_or(worst, |g| leaves_running(cx, g, worst, &mut seen))
    })
}

/// May a call of `g` leave a promise running, by what it and the functions it calls by name call? `worst`: one whose
/// body isn't known may.
fn leaves_running(cx: &mut Ctx, g: DefId, worst: bool, seen: &mut FxHashSet<DefId>) -> bool {
    let mut todo = vec![g];
    while let Some(g) = todo.pop() {
        if !seen.insert(g) {
            continue;
        }
        if cx.fn_info(g).is_async {
            return true;
        }
        if seen.len() > 200 {
            return worst;
        }
        let std = cx.scopes[cx.fn_info(g).module].is_std;
        let Some(Some(Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
            if worst {
                return true;
            }
            continue;
        };
        let (mut types, mut unknown) = (vec![], false);
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Call { callee, .. } = &e.kind {
                types.push(e.ty);
                match callee {
                    Callee::Def(g, _) => todo.push(*g),
                    Callee::Intrinsic(i) => unknown |= *i == Intrinsic::Spawn,
                    // (The library calls the functions it is given while it runs.)
                    _ => unknown |= worst && !std,
                }
            }
        });
        if unknown || types.into_iter().any(|t| cx.holds_promise(t)) {
            return true;
        }
    }
    false
}
