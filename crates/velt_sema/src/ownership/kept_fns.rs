//! Function values kept by functions with fixed parameter modes (closures, overridden and
//! interface methods): `onCleanup((fn) => cleanupFn = fn)`, `subscribe(handler) {
//! subscribers.push(handler); }`. Their function-typed parameters are borrowed, and a closure
//! literal passed directly to a borrowed parameter may capture by reference and live in its
//! caller's frame (https://veltlang.com/docs/reference/functions/ "Captures"), so keeping a copy of one is an
//! error (`super::fn_values`) unless every value that can reach the parameter is a closure
//! with an environment of its own.
//!
//! When a program keeps such a parameter (or a captured function variable that reaches one),
//! [`KeptFns::on`] is set and ownership inference runs again under two extra rules:
//! - every closure literal passed to a callee with fixed modes escapes, including one that
//!   forwards a borrowed function (`super::patch`), so it captures by value and owns a heap
//!   environment;
//! - a borrowed function variable that a body keeps, or passes to a callee with fixed modes, is
//!   traced through the captures to the variable it comes from ([`root`]); when that is a
//!   borrowed parameter of a function whose modes are inferred, the parameter becomes owned
//!   ([`KeptFns::forced`]), and its callers hand over (or share) an escaping closure. A method
//!   with fixed modes reached directly (an override through its base class) counts as such a
//!   callee too.
//!
//! A type parameter may stand for a function type: a closure literal passed to a parameter of
//! a generic type always escapes (`super::patch`), a function variable passed to one counts as
//! passed to a callee that may keep it, and a function with fixed modes keeping a borrowed
//! variable of a generic type (`put(t: T) { this.items.push(t); }`) turns the rules on. So a
//! generic variable never holds a closure living in a frame.
//!
//! An escaping closure passed as a borrowed argument may still get a frame environment when it
//! owns nothing; one holding shared cells (a captured variable assigned later) gets a heap
//! environment (velt_vir closure.rs), since sharing an env with a drop entry retains it.
//!
//! The only closure values that live in a frame and capture by reference are then literals
//! passed to borrowed parameters of functions with inferred modes, held in parameters that are
//! never kept and never passed to a callee with fixed modes (and `const` closures that are only
//! called, `super::local_closures`, which are never passed on at all). So a parameter with
//! fixed modes only ever holds a closure with an environment of its own (or a copy of a frame
//! environment of value captures, which its clone function copies to the heap), and keeping
//! it is a share (`super::validate`). A captured variable is kept the same way when it comes
//! from a local of the creating function: a local owns its closure.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::body::LocalKind;
use crate::ctx::{Ctx, Item};
use crate::defs::BodyState;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, UseMode,
};
use crate::visit;

/// Program-wide state of the rules above.
#[derive(Clone, Default)]
pub(crate) struct KeptFns {
    /// Some function with fixed modes keeps a borrowed function value.
    pub on: bool,
    /// Borrowed parameters of functions with inferred modes that must own their closure.
    pub forced: FxHashSet<(DefId, LocalId)>,
    /// The function creating each closure.
    pub parents: FxHashMap<DefId, DefId>,
    /// The functions of `fns` whose bodies create no closure: no local of theirs holds one
    /// (`evidence::closure_locals`). Neither the inference nor a pass after it adds a closure to a
    /// body, so those that look for one pass these bodies over ([`creates_no_closure`]).
    pub closure_free: FxHashSet<DefId>,
    /// The function whose body is visited.
    pub visited: Option<DefId>,
    /// The functions whose modes a caller was told as if nobody had checked them (`super::patch::told_modes`).
    pub unsaid: FxHashSet<DefId>,
}

/// Does the body of function `d` create no closure? Known from the mode inference on
/// ([`KeptFns::closure_free`]); false where it isn't.
pub(crate) fn creates_no_closure(cx: &Ctx, d: DefId) -> bool {
    cx.kept_fns.closure_free.contains(&d)
}

/// Record the function creating each closure of `fns`, and those creating none.
pub(super) fn find_parents(cx: &mut Ctx, fns: &[DefId]) {
    // A unit made over std's finished one has std's too, whose bodies this pass has not.
    if !cx.makes_unit() {
        cx.kept_fns.parents = FxHashMap::default();
        cx.kept_fns.closure_free = FxHashSet::default();
    }
    note_parents(cx, fns);
}

/// The same of `fns` alone, bodies checked again.
pub(super) fn note_parents(cx: &mut Ctx, fns: &[DefId]) {
    let mut parents = std::mem::take(&mut cx.kept_fns.parents);
    let mut closure_free = std::mem::take(&mut cx.kept_fns.closure_free);
    for &d in fns {
        let Some(Def::Fn(f)) = &mut cx.defs[d.0 as usize] else {
            continue;
        };
        let mut creates = false;
        visit::exprs_mut(&mut f.body.block, &mut |e: &mut Expr| {
            if let E::Closure(c) = e.kind {
                parents.insert(c, d);
                creates = true;
            }
        });
        match creates {
            true => closure_free.remove(&d),
            false => closure_free.insert(d),
        };
    }
    cx.kept_fns.parents = parents;
    cx.kept_fns.closure_free = closure_free;
}

/// Where a variable of `f` (body of `d`) comes from: `Some((def, param))` for a parameter
/// (through any captures), `None` for a local variable of the function that created it.
pub(super) fn root(cx: &Ctx, d: DefId, f: &FnDef, l: LocalId) -> Option<(DefId, LocalId)> {
    let (mut d, mut l) = (d, l);
    let mut caps = f.captures.clone();
    for _ in 0..64 {
        match cx.fn_info(d).local_kinds.get(l.0 as usize) {
            Some(LocalKind::Param) => return Some((d, l)),
            Some(LocalKind::Capture) => {
                let outer = caps.iter().find(|c| c.inner == l)?.outer;
                d = *cx.kept_fns.parents.get(&d)?;
                l = outer;
                caps = match &cx.defs[d.0 as usize] {
                    Some(Def::Fn(p)) => p.captures.clone(),
                    // The creating function is being visited: it has no captures to follow
                    // that its own body's check would not see.
                    _ => vec![],
                };
            }
            Some(LocalKind::Let | LocalKind::Const | LocalKind::Using | LocalKind::Temp) => {
                return None
            }
            // `this`, a pattern or `for...of` binding: treated as a parameter of its own
            // (never safe to keep through, see `sharable`).
            _ => return Some((d, l)),
        }
    }
    Some((d, l))
}

/// May `f` (body of `d`) keep a share of its borrowed function variable `l`? Yes when `l`
/// comes from a local of the function that created it, or (with [`KeptFns::on`]) from a
/// parameter with fixed modes or an owned parameter.
pub(super) fn sharable(cx: &Ctx, d: DefId, f: &FnDef, l: LocalId) -> bool {
    let Some((rd, rl)) = root(cx, d, f, l) else {
        return true;
    };
    if !cx.kept_fns.on || cx.fn_info(rd).local_kinds.get(rl.0 as usize) != Some(&LocalKind::Param) {
        return false;
    }
    if cx.has_fixed_modes(rd) || cx.kept_fns.forced.contains(&(rd, rl)) {
        return true;
    }
    // (`f` itself is out of the table while its body is read, `DefTable::lend`.)
    let params = match rd == d {
        true => &f.params,
        false => match &cx.defs[rd.0 as usize] {
            Some(Def::Fn(p)) => &p.params,
            _ => return false,
        },
    };
    params
        .iter()
        .any(|p| p.local == rl && p.mode == PassMode::Owned)
}

/// The borrowed function variables of `f` (`borrowed`) that the body keeps (moves, copies or
/// captures by value in an escaping closure), and with `to_fixed` also those it passes to a
/// callee with fixed modes.
pub(super) fn exposed(
    cx: &Ctx,
    f: &FnDef,
    borrowed: &FxHashSet<LocalId>,
    to_fixed: bool,
) -> FxHashSet<LocalId> {
    let mut out = FxHashSet::default();
    visit::exprs(&f.body.block, &mut |e: &Expr| match &e.kind {
        E::Local(l, UseMode::Move) if borrowed.contains(l) => {
            out.insert(*l);
        }
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Clone | Intrinsic::Share),
            args,
        } => {
            if let [Expr {
                kind: E::Local(l, _),
                ..
            }] = args.as_slice()
            {
                if borrowed.contains(l) {
                    out.insert(*l);
                }
            }
        }
        E::Call { callee, args } if to_fixed => {
            // Passed to a callee that may keep it, or to a parameter of a generic type (which
            // may hand it to one).
            let all = may_keep_args(cx, callee, args);
            let generic = generic_param_args(cx, callee, args);
            let lent = lent_args(cx, callee);
            for (k, a) in args.iter().enumerate() {
                let kept = (all || generic.get(k).copied().unwrap_or(false))
                    && (k >= 64 || lent & (1 << k) == 0);
                if let Some(l) = local_of(a).filter(|l| kept && borrowed.contains(l)) {
                    out.insert(l);
                }
            }
        }
        E::Closure(c) if cx.fn_info(*c).escaping => {
            if let Some(Def::Fn(cf)) = &cx.defs[c.0 as usize] {
                for cap in cf.captures.iter().filter(|c| c.mode == PassMode::Owned) {
                    if borrowed.contains(&cap.outer) {
                        out.insert(cap.outer);
                    }
                }
            }
        }
        _ => {}
    });
    out
}

/// The variable an argument passes (through upcasts and `Some` wrapping).
pub(super) fn local_of(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, _) => Some(*l),
        E::Upcast(inner) | E::WrapSome(inner) => local_of(inner),
        _ => None,
    }
}

/// Does some function with fixed modes keep a borrowed function variable (the errors
/// `super::validate` would report otherwise)?
pub(super) fn any_kept(cx: &mut Ctx, fns: &[DefId]) -> bool {
    fns.iter().any(|&d| keeps(cx, d))
}

/// Does `d`, a function with fixed modes, keep one ([`any_kept`])?
pub(super) fn keeps(cx: &mut Ctx, d: DefId) -> bool {
    let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
        return false;
    };
    // A parameter of a function with inferred modes that the body keeps is owned (the HIR
    // params get their inferred modes only after inference).
    let fixed = cx.has_fixed_modes(d);
    let kinds = &cx.fn_info(d).local_kinds;
    // A variable of a generic type may hold a function too (`put(t: T) { this.items.push(t);
    // }` in a class implementing `Sink<T>`).
    let borrowed: FxHashSet<LocalId> = super::fn_values::borrowed_fn_locals(cx, d, &f)
        .into_iter()
        .chain(borrowed_generic_locals(cx, d, &f))
        .filter(|l| fixed || kinds.get(l.0 as usize) != Some(&LocalKind::Param))
        .collect();
    let kept = !borrowed.is_empty() && !exposed(cx, &f, &borrowed, false).is_empty();
    cx.defs[d.0 as usize] = Some(Def::Fn(f));
    kept
}

/// Do the functions that settle a promise, which keep the borrowed functions they are given, wait
/// until something reaches them (`body::literal_hosts`)? The rules are on in such a program, as when
/// they are checked: what it may do must not depend on whether it settles a promise.
pub(super) fn settlers_wait(cx: &Ctx) -> bool {
    let name = velt_common::std_item!(prelude_promise, "promiseWithResolvers");
    let Some(Item::Def(d)) = cx.std_def(name) else {
        return false;
    };
    cx.literal_hosts.waits(d) && (cx.try_fn(d)).is_some_and(|f| f.state == BodyState::Unchecked)
}

/// The functions of `fns` whose bodies the rules of [`KeptFns::on`] may visit differently:
/// those creating a closure (a closure literal argument may now escape, `super::patch`) and
/// those with a function-typed parameter or capture (which the body may keep or pass on,
/// [`force_roots`], and whose copies may now be shares, [`sharable`]). The others read nothing
/// the rules change: they are visited again only when what they read changes (a callee's
/// modes, a parameter forced to be owned), as the fixpoint's work list sees.
///
/// A closure that a body escapes in the first run is visited once there, before its creator
/// (callees first), and a run seeded with these functions does not visit it again unless it is
/// one of them or something it reads changes. That is sound: the escape changes what the
/// creator does with the closure, not anything the closure's own body reads, so visiting it
/// again would give the same answers.
pub(super) fn ruled(cx: &Ctx, fns: &[DefId]) -> FxHashSet<DefId> {
    (fns.iter().copied())
        .filter(|d| {
            if !cx.kept_fns.closure_free.contains(d) {
                return true;
            }
            let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
                return false;
            };
            let kinds = &cx.fn_info(*d).local_kinds;
            (f.body.locals.iter().enumerate()).any(|(i, l)| {
                matches!(kinds.get(i), Some(LocalKind::Param | LocalKind::Capture))
                    && super::fn_values::is_fn(cx, l.ty)
            })
        })
        .collect()
}

/// With [`KeptFns::on`]: the parameters of functions with inferred modes that `f` (body of
/// `d`) keeps or passes to a callee with fixed modes, newly forced to be owned.
pub(super) fn force_roots(cx: &mut Ctx, d: DefId, f: &mut FnDef) -> Vec<DefId> {
    if !cx.kept_fns.on {
        return vec![];
    }
    let borrowed = super::fn_values::borrowed_fn_locals(cx, d, f);
    if borrowed.is_empty() {
        return vec![];
    }
    let mut changed = vec![];
    for l in exposed(cx, f, &borrowed, true) {
        let Some((rd, rl)) = root(cx, d, f, l) else {
            continue;
        };
        let param = cx.fn_info(rd).local_kinds.get(rl.0 as usize) == Some(&LocalKind::Param);
        if param && !cx.has_fixed_modes(rd) && cx.kept_fns.forced.insert((rd, rl)) {
            changed.push(rd);
        }
    }
    changed
}

/// The borrowed parameters and captures of `f` (body of `d`) whose type mentions a type
/// parameter: instantiated with a function type, they may hold a closure in a caller's frame
/// (`forward<T>(reg: (t: T) => void, t: T) { reg(t); }`).
fn borrowed_generic_locals(cx: &Ctx, d: DefId, f: &FnDef) -> FxHashSet<LocalId> {
    borrowed_locals(cx, d, f, |ty| cx.has_type_params(ty))
}

/// The borrowed parameters and captures of `f` (body of `d`) whose type satisfies `is`.
pub(super) fn borrowed_locals(
    cx: &Ctx,
    d: DefId,
    f: &FnDef,
    is: impl Fn(crate::hir::TyId) -> bool,
) -> FxHashSet<LocalId> {
    let kinds = &cx.fn_info(d).local_kinds;
    let borrowed = |m: PassMode| matches!(m, PassMode::Borrow | PassMode::BorrowMut);
    let params = f
        .params
        .iter()
        .filter(|p| kinds.get(p.local.0 as usize) == Some(&LocalKind::Param) && borrowed(p.mode))
        .map(|p| p.local);
    let caps = f
        .captures
        .iter()
        .filter(|c| borrowed(c.mode))
        .map(|c| c.inner);
    params
        .chain(caps)
        .filter(|l| is(f.body.locals[l.0 as usize].ty))
        .collect()
}

/// May the callee of a call keep its arguments? A function value or interface method can
/// (`super::patch::fixed_callee`), and with [`KeptFns::on`] so can any method with fixed modes
/// (an override reached through `super` or a class type), and one a program may override.
pub(super) fn may_keep_args(cx: &Ctx, callee: &Callee, args: &[Expr]) -> bool {
    if super::patch::fixed_callee(cx, callee, args) {
        return true;
    }
    match super::patch::call_target(cx, callee, args) {
        Some(super::patch::Target::Fn(m)) => {
            cx.kept_fns.on && cx.has_fixed_modes(m) || super::by_program::may_override(cx, m)
        }
        _ => false,
    }
}

/// Bit `k`: argument `k` of a direct call is a function value lent to the callee
/// (`FnInfo::lent_fn_params`), which never keeps it, whatever its modes. A program's override may.
pub(super) fn lent_args(cx: &Ctx, callee: &Callee) -> u64 {
    match callee {
        Callee::Def(d, _) if !super::by_program::may_override(cx, *d) => {
            cx.fn_info(*d).lent_fn_params
        }
        _ => 0,
    }
}

/// Per argument of a direct call: is the parameter it is passed to declared with a type that
/// mentions a type parameter (other than a function type)? A value passed there may be kept
/// as that type, whatever the callee's inferred modes say about its own use.
pub(super) fn generic_param_args(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Vec<bool> {
    let Some(super::patch::Target::Fn(d)) = super::patch::call_target(cx, callee, args) else {
        return vec![];
    };
    let info = cx.fn_info(d);
    info.this
        .iter()
        .map(|_| false)
        .chain(
            info.params
                .iter()
                .map(|p| cx.has_type_params(p.ty) && !super::fn_values::is_fn(cx, p.ty)),
        )
        .collect()
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    KeptFns {
        on, forced, parents, closure_free, visited, unsaid,
    }
}
