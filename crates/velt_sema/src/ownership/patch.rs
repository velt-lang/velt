//! Call sites after each inference round: arguments follow the callee's current modes.
//!
//! - `Owned` param → the argument place is moved (or copied).
//! - `BorrowMut` param / receiver → the argument place is borrowed mutably (which makes its root
//!   modified in the caller: the next round propagates it). Module constants cannot be.
//! - Callbacks: a call that also passes a function value which may modify its arguments hands
//!   the callee a way to modify the other arguments. A closure literal or named function that
//!   modifies a non-Copy param makes every other argument borrowed mutably (one that takes only
//!   values no write changes, strings and numbers, modifies none); a function value
//!   of unknown origin (a variable, param or field) conservatively does the same for arguments
//!   in their root's own memory (`p`, `p.f` — not array elements, which the callee's own
//!   exclusivity checks cover at the call site that knows the closure).
//!
//! Callee modes: `Callee::Def` / `New` the function's, `Virtual` the vtable entry's (joined over
//! overrides), `Dyn` / `ParamMethod` the interface method's (joined over implementations).

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use super::infer::force_move;
use crate::body::places::{frozen_root, is_place, set_place_mode};
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, PassMode, TyId, TyKind,
    UseMode,
};
use crate::visit;

/// Patch every call in `b`. `borrowed`: the body's borrowed function-typed params and captures
/// (`fn_values::borrowed_fn_locals`). `awaits`: it is an `async` function's, so it may await a
/// call. Returns whether a use mode changed; errors are reported
/// once per span (`reported`).
pub(super) fn patch_calls(
    cx: &mut Ctx,
    (b, awaits): (&mut Block, bool),
    borrowed: &FxHashSet<LocalId>,
    reported: &mut FxHashSet<Span>,
) -> bool {
    let mut changed = false;
    let mut errors = vec![];
    let awaited = match awaits {
        true => awaited_calls(b),
        false => FxHashSet::default(),
    };
    // Only a program that reads a `shared` has values read out of one to check.
    let frozen = cx.frozen_reads;
    visit::exprs_mut(b, &mut |e: &mut Expr| {
        let returns_promise = matches!(cx.ty.kind(e.ty), TyKind::Promise(..));
        let span = e.span;
        let mut modified = 0u64;
        // What is called, and the index of its parameter the first argument fills.
        let shared_from;
        let mut by_program = false;
        let (modes, args, unknown) = match &mut e.kind {
            E::Call { callee, args } => {
                by_program = super::by_program::may_run_program(cx, callee);
                // A closure literal passed to a parameter of a generic type may be kept as a
                // `T` (`forward<T>(sink, t)` handing it to a method that stores it), so it
                // escapes (`super::kept_fns`).
                let generic = super::kept_fns::generic_param_args(cx, callee, args);
                for (a, g) in args.iter().zip(&generic) {
                    if *g {
                        for def in super::fn_values::made_of(a) {
                            changed |= super::fn_values::escape_closure(cx, def);
                        }
                    }
                }
                if super::kept_fns::may_keep_args(cx, callee, args) {
                    // A promise the call returns may run the callee after this frame is gone
                    // (unless it is awaited right here): it may keep every argument.
                    let keeps = match returns_promise && !awaited.contains(&span) {
                        true => vec![true; args.len()],
                        false => generic_params(cx, callee, args),
                    };
                    let lent = super::kept_fns::lent_args(cx, callee);
                    changed |= escape_literal_args(cx, args, &keeps, lent, borrowed);
                }
                let modes = call_modes(cx, callee, args);
                shared_from = call_target(cx, callee, args).map(|t| (t, 0));
                let unknown = modes.is_none() && !matches!(callee, Callee::Intrinsic(_));
                if let (true, Callee::Def(d, _)) = (frozen, &*callee) {
                    let info = cx.fn_info(*d);
                    modified = info.modified_params;
                }
                // Through a bound (a getter slot or a method): what any implementation changes.
                if let (true, Callee::ParamMethod { iface, slot, .. }) = (frozen, &*callee) {
                    let (iface, slot) = (*iface, *slot as usize);
                    modified = (cx.impls.iter())
                        .filter(|m| m.iface == iface && cx.has_impl(m))
                        .filter_map(|m| m.methods.get(slot))
                        .fold(0, |bits, &g| bits | cx.fn_info(g).modified_params);
                }
                (modes, args, unknown)
            }
            E::New { def, args, .. } => match cx.adt(*def).and_then(|a| a.ctor) {
                Some(c) => {
                    // What the constructor changes of its arguments (`this` is bit 0).
                    if frozen {
                        modified = cx.fn_info(c).modified_params >> 1;
                    }
                    shared_from = Some((Target::Fn(c), 1));
                    (Some(told_modes(cx, c)[1..].to_vec()), args, false)
                }
                None => return,
            },
            _ => return,
        };
        if unknown {
            table_args(cx, args, "a function value", &mut errors);
        } else if by_program && super::by_program::std_wrote(cx, span) {
            let to = "a method that a program may write (`crate::units`)";
            // The object whose method it is keeps its own rules (`super::exclusive`).
            table_args(cx, args.get(1..).unwrap_or_default(), to, &mut errors);
        }
        if let Some(values) = shaped_values(args) {
            for v in values {
                for def in super::fn_values::made_of(v) {
                    changed |= super::fn_values::escape_closure(cx, def);
                }
                changed |= force_move(cx, v, &mut errors);
            }
        }
        if let Some(modes) = &modes {
            for (i, (a, m)) in args.iter_mut().zip(modes).enumerate() {
                // An argument the callee changes though it doesn't take it `BorrowMut`: one it
                // takes owned (a receiver it returns, a parameter it keeps), or a borrowed value
                // whose map entries a loop changes. Not one read out of a `shared`: the callee
                // would change a copy, where JavaScript changes the shared value.
                if modified != 0
                    && i < 64
                    && modified & (1 << i) != 0
                    && matches!(m, PassMode::Borrow | PassMode::Owned)
                    && frozen_part(cx, a)
                {
                    modifies_frozen(cx, a, &mut errors);
                    continue;
                }
                match m {
                    PassMode::Owned => changed |= force_move(cx, a, &mut errors),
                    PassMode::BorrowMut => changed |= borrow_mut(cx, a, &mut errors),
                    // A borrowed parameter the callee shares into what it keeps (`fill`).
                    PassMode::Borrow => {
                        if let Some((t, at)) = &shared_from {
                            super::infer::kept_by_share(cx, t, at + i, a, &mut errors);
                        }
                    }
                    PassMode::Copy => {
                        if let Some(d) = (shared_from.as_ref())
                            .and_then(|(t, at)| super::infer::tuple_taken(cx, t, at + i, a))
                        {
                            // Under a lock's `with` say, no module state can be used: there it is
                            // made again at each use, as before.
                            crate::kept_consts::keep_for_fn(cx, d);
                        }
                    }
                }
            }
        }
        if matches!(
            &e.kind,
            E::Call {
                callee: Callee::Intrinsic(_),
                ..
            }
        ) {
            return;
        }
        let own = match &e.kind {
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } => cx.fn_info(*d).lent_fn_params,
            _ => 0,
        };
        let (E::Call { args, .. } | E::New { args, .. }) = &mut e.kind else {
            return;
        };
        changed |= callbacks(cx, args, own, &mut errors);
    });
    for d in errors {
        let at = d.labels.first().map(|l| l.span);
        if at.is_none_or(|s| reported.insert(s)) {
            cx.diags.push(d);
        }
    }
    changed
}

/// The values of a shaped record literal, `recordShapedNew(recordShapeOf(keys…), [values…])`, by
/// the arguments of its call (body/expr/record_shaped.rs). They were checked as arguments of
/// `[RECORD_SET]`, which takes them owned; the record keeps them all the same.
fn shaped_values(args: &mut [Expr]) -> Option<&mut Vec<Expr>> {
    let [Expr {
        kind:
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::RecordShapeOf),
                ..
            },
        ..
    }, Expr {
        kind: E::ArrayLit(values),
        ..
    }] = args
    else {
        return None;
    };
    Some(values)
}

/// Is the callee reached through a function value or a dynamically dispatched method? Its
/// parameter modes are fixed (borrowed), whatever it does with an argument: a generic `T` it
/// keeps may be instantiated with a function type.
pub(super) fn fixed_callee(cx: &Ctx, callee: &Callee, args: &[Expr]) -> bool {
    match callee {
        Callee::Indirect(_) => true,
        Callee::Intrinsic(_) => false,
        _ => matches!(call_target(cx, callee, args), Some(Target::Iface(..))),
    }
}

/// A closure literal passed directly to a callee with fixed modes captures by value and owns a
/// heap environment: the callee may keep it (https://veltlang.com/docs/reference/functions/
/// "Captures"). Not one that forwards a borrowed function (captures one of `borrowed`) to a
/// parameter of function type, which the callee cannot keep: it stays in the caller's frame, as
/// the callee's borrowed parameter. A
/// parameter declared with a generic type (`keep(x: T)`, `keeps[k]`) may be kept when `T` is a
/// function type, and so may a callee whose result is a promise that is not awaited at once (it
/// may call the closure after this frame is gone): a forwarding closure passed there escapes too.
/// It captures the forwarded function by value, which makes that parameter owned in turn. Not
/// one lent to the callee (bit `k` of `lent`, `FnInfo::lent_fn_params`), which never keeps it.
/// Returns whether a closure changed.
fn escape_literal_args(
    cx: &mut Ctx,
    args: &[Expr],
    keeps: &[bool],
    lent: u64,
    borrowed: &FxHashSet<LocalId>,
) -> bool {
    let mut changed = false;
    for (k, a) in args.iter().enumerate() {
        if k < 64 && lent & (1 << k) != 0 {
            continue;
        }
        for def in super::fn_values::made_of(a) {
            let forwards = match &cx.defs[def.0 as usize] {
                Some(Def::Fn(c)) => c.captures.iter().any(|cap| borrowed.contains(&cap.outer)),
                _ => false,
            };
            // A program that keeps borrowed function values lets no closure stay in a frame
            // where a callee with fixed modes may keep it (`super::kept_fns`).
            let kept = cx.kept_fns.on || keeps.get(k).copied().unwrap_or(false);
            if !forwards || kept {
                changed |= super::fn_values::escape_closure(cx, def);
            }
        }
    }
    changed
}

/// Spans of the calls in `b` that are awaited directly (`await f(...)`): their callee finishes
/// before the caller's frame does.
fn awaited_calls(b: &mut Block) -> FxHashSet<Span> {
    let mut out = FxHashSet::default();
    visit::exprs_mut(b, &mut |e: &mut Expr| {
        if let E::Await(inner) = &e.kind {
            if matches!(inner.kind, E::Call { .. }) {
                out.insert(inner.span);
            }
        }
    });
    out
}

/// Per argument of a call with fixed modes (`this` first): is the callee's parameter declared
/// with a type that is not a function type (a generic `T` instantiated with one), so that the
/// callee may keep a function passed there?
fn generic_params(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Vec<bool> {
    let Some(Target::Iface(iface, slot)) = call_target(cx, callee, args) else {
        return vec![];
    };
    let Some(m) = cx.iface(iface).and_then(|i| i.methods.get(slot as usize)) else {
        return vec![];
    };
    std::iter::once(false)
        .chain(m.params.iter().map(|p| !super::fn_values::is_fn(cx, p.ty)))
        .collect()
}

/// The one method of the program that a call `callee(args)` through an interface runs, where one
/// alone implements it.
pub(super) fn sole_method(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Option<DefId> {
    let Some(Target::Iface(iface, slot)) = call_target(cx, callee, args) else {
        return None;
    };
    let mut methods = (cx.impls.iter())
        .filter(|m| m.iface == iface)
        .filter_map(|m| m.methods.get(slot as usize).copied());
    let first = methods.next()?;
    methods.next().is_none().then_some(first)
}

/// Where a call's callee modes come from, when known statically.
pub(super) enum Target {
    Fn(DefId),
    Iface(DefId, u32),
}

pub(super) fn call_target(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Option<Target> {
    match callee {
        Callee::Def(d, _) => Some(Target::Fn(*d)),
        Callee::Virtual { slot } => {
            let (class, _) = cx.class_of(args.first()?.ty)?;
            let m = *cx.vtable_of(class)?.get(*slot as usize)?;
            Some(Target::Fn(m))
        }
        Callee::Dyn { slot, .. } => match cx.ty.kind(args.first()?.ty) {
            TyKind::Dyn(iface, _) => Some(Target::Iface(*iface, *slot)),
            _ => None,
        },
        Callee::ParamMethod { iface, slot, .. } => Some(Target::Iface(*iface, *slot)),
        _ => None,
    }
}

/// The modes of a call's callee (`this` first for methods), when known statically.
fn call_modes(cx: &mut Ctx, callee: &Callee, args: &[Expr]) -> Option<Vec<PassMode>> {
    match call_target(cx, callee, args)? {
        Target::Fn(d) => Some(told_modes(cx, d)),
        Target::Iface(iface, slot) => iface_modes(cx, iface, slot),
    }
}

/// The module constants evaluated at each use that the initializer `init` of another one gives to
/// a function that keeps or changes what it gets (`const api = new Api(config)`): `api` would hold
/// another object than `config` is. [`patch_calls`] sees to the calls in a function; an
/// initializer is no function's body.
pub(crate) fn kept_of_initializer(cx: &mut Ctx, init: &Expr) -> Vec<DefId> {
    let mut kept = vec![];
    crate::visit_ref::exprs_in(init, &mut |e: &Expr| {
        let (target, modes, args, at) = match &e.kind {
            E::Call { callee, args } if args.iter().any(roots_global) => {
                let (target, modes) = match callee {
                    Callee::Intrinsic(_) => return,
                    Callee::Indirect(f) => match &f.kind {
                        E::Global(g) => match super::evidence::global_closure(cx, *g) {
                            Some(c) => (Some(Target::Fn(c)), Some(modes_of(cx, c))),
                            None => (None, None),
                        },
                        _ => (None, None),
                    },
                    _ => (call_target(cx, callee, args), call_modes(cx, callee, args)),
                };
                (target, modes, args, 0)
            }
            E::New { def, args, .. } if args.iter().any(roots_global) => {
                let Some(c) = cx.adt(*def).and_then(|a| a.ctor) else {
                    return;
                };
                (Some(Target::Fn(c)), Some(told_modes(cx, c)), args, 1)
            }
            _ => return,
        };
        for (i, a) in args.iter().enumerate() {
            let takes = match modes.as_ref().map(|m| m.get(at + i)) {
                // A function value of which nothing is known may keep it.
                None => true,
                Some(Some(PassMode::Owned | PassMode::BorrowMut)) => true,
                Some(Some(PassMode::Borrow)) => {
                    (target.as_ref()).is_some_and(|t| super::infer::target_shares(cx, t, at + i))
                }
                _ => false,
            };
            if let (Some(t), Some(Some(PassMode::Copy))) =
                (&target, modes.as_ref().map(|m| m.get(at + i)))
            {
                kept.extend(super::infer::tuple_taken(cx, t, at + i, a));
            } else if takes && !crate::body::moved_const::copied_value(cx, a.ty) {
                kept.extend(crate::body::moved_const::hir_root(cx, a).map(|(d, _)| d));
            }
        }
    });
    kept
}

/// Is argument `a` a global or a part of one, by its outermost forms
/// (`crate::body::moved_const::hir_root` tells which)?
pub(crate) fn roots_global(a: &Expr) -> bool {
    match &a.kind {
        E::Global(_) => true,
        E::Field { base, .. }
        | E::Index { base, .. }
        | E::UnwrapSome(base, _)
        | E::UnwrapVariant { expr: base, .. }
        | E::Upcast(base)
        | E::Downcast(base)
        | E::WrapSome(base) => roots_global(base),
        E::If { then, els, .. } => roots_global(then) || roots_global(els),
        _ => false,
    }
}

/// The methods that implement slot `slot` of interface `iface`.
pub(super) fn implementing(cx: &Ctx, iface: DefId, slot: u32) -> Vec<DefId> {
    (cx.impls.iter())
        .filter(|m| m.iface == iface && cx.has_impl(m))
        .filter_map(|m| m.methods.get(slot as usize).copied())
        .collect()
}

/// The defs (functions, interfaces) whose modes patching call `e` reads (for
/// `super::worklist`).
pub(super) fn call_reads(cx: &Ctx, e: &Expr, out: &mut Vec<DefId>) {
    match &e.kind {
        E::Call { callee, args } => match call_target(cx, callee, args) {
            Some(Target::Iface(d, slot)) if is_getter(cx, d, slot) => {
                // A getter slot reads its implementations' modes (`iface_modes`).
                out.push(d);
                out.extend(
                    cx.impls
                        .iter()
                        .filter(|m| m.iface == d)
                        .filter_map(|m| m.methods.get(slot as usize).copied()),
                );
            }
            Some(Target::Iface(d, slot)) => {
                out.push(d);
                // Whether one that implements it keeps a constant (`super::infer::target_shares`).
                if args.iter().any(roots_global) {
                    out.extend(implementing(cx, d, slot));
                }
            }
            Some(Target::Fn(d)) => out.push(d),
            None => {}
        },
        E::New { def, .. } => out.extend(cx.adt(*def).and_then(|a| a.ctor)),
        _ => {}
    }
}

/// Is slot `slot` of interface `d` one that reads a field?
fn is_getter(cx: &Ctx, d: DefId, slot: u32) -> bool {
    (cx.iface(d)).is_some_and(|i| slot as usize >= i.methods.len())
}

/// The interface and slot of the field call `e` reads through one: [`call_reads`] gives the
/// implementations there are with it, to which a program may add.
pub(super) fn getter_read(cx: &Ctx, e: &Expr) -> Option<(DefId, u32)> {
    let E::Call { callee, args } = &e.kind else {
        return None;
    };
    match call_target(cx, callee, args) {
        Some(Target::Iface(d, slot)) if is_getter(cx, d, slot) => Some((d, slot)),
        _ => None,
    }
}

/// The modes of `method`, an implementation of an interface's method, as the slot counts them:
/// `this` first. A generic closure implementing a generic function type (`crate::generic_fns`)
/// has none: its environment stands for `this`.
pub(in crate::ownership) fn implementation_modes(cx: &Ctx, method: DefId) -> Vec<PassMode> {
    let mut modes = modes_of(cx, method);
    if cx.fn_info(method).kind == crate::defs::FnKind::Closure {
        modes.insert(0, PassMode::Borrow);
    }
    modes
}

/// [`modes_of`], as the body visited is told them: of a function it calls only in code nothing compiles, the same
/// whether that was checked or not. So another version, or a check that asked for less, has the same of the caller.
fn told_modes(cx: &mut Ctx, d: DefId) -> Vec<PassMode> {
    let mut modes = modes_of(cx, d);
    let by = cx.kept_fns.visited;
    let changes = |m: &PassMode| matches!(m, PassMode::Owned | PassMode::BorrowMut);
    if !modes.iter().any(changes) || cx.fn_info(d).fixed_modes {
        return modes;
    }
    if by.is_some_and(|f| crate::body::lazy_std::never_runs_in(cx, f, d)) {
        cx.kept_fns.unsaid.insert(d);
        modes
            .iter_mut()
            .filter(|m| changes(m))
            .for_each(|m| *m = PassMode::Borrow);
    }
    modes
}

/// A function's modes, `this` first.
pub(in crate::ownership) fn modes_of(cx: &Ctx, d: DefId) -> Vec<PassMode> {
    // A finished unit's function as the app's passes raised it (`units::raised`).
    if let Some(m) = cx.raised_modes_of(d) {
        return m.clone();
    }
    let f = cx.fn_info(d);
    let mut modes: Vec<PassMode> = f
        .this
        .iter()
        .map(|t| t.mode)
        .chain(f.params.iter().map(|p| p.mode))
        .collect();
    if f.kind == crate::defs::FnKind::Extern {
        if let Some(m) = extern_written_param(&f.name).and_then(|i| modes.get_mut(i)) {
            *m = PassMode::BorrowMut;
        }
        // A C or host function writes every buffer not written `readonly` (and a C function its
        // out-parameters): the caller's value changes.
        if let Some(readonly) = f.buffer_params() {
            for (m, ro) in modes.iter_mut().zip(readonly) {
                if *m == PassMode::Borrow && !ro {
                    *m = PassMode::BorrowMut;
                }
            }
        }
    }
    modes
}

/// The parameter a SIMD `store` writes through. An extern's signature says nothing about it (its
/// parameters are borrows), so without this the std method that calls it would look like a
/// reader: `v.store(K)` on a module constant would be accepted, and a table is read-only data.
fn extern_written_param(symbol: &str) -> Option<usize> {
    // `velt_simd_<type>_store(v, to, at)` and `_store_partial(v, to, at, count)` (rt_abi.md
    // "SIMD"): `v.store(K)` modifies `K`.
    let store = symbol.ends_with("_store") || symbol.ends_with("_store_partial");
    (symbol.starts_with("velt_simd_") && store).then_some(1)
}

fn iface_modes(cx: &mut Ctx, iface: DefId, slot: u32) -> Option<Vec<PassMode>> {
    let i = cx.iface(iface)?;
    if let Some(k) = (slot as usize).checked_sub(i.methods.len() + i.fields.len()) {
        // A field setter (`crate::iface_writes`), or its placeholder while only methods are
        // written: it modifies the receiver and owns the value (copies it for Copy types), as
        // `collect::getters::field_setter` declares it. After them, a method's setter
        // (`crate::iface_method_writes`, `<set m()>`): the same, its value a function.
        let (field, n) = (
            i.fields.get(k).map(|f| f.ty),
            i.fields.len() + i.methods.len(),
        );
        let v = match field {
            Some(ty) if cx.is_copy(ty) => PassMode::Copy,
            Some(_) => PassMode::Owned,
            None if k < n => PassMode::Owned,
            None => return None,
        };
        return Some(vec![PassMode::BorrowMut, v]);
    }
    if slot as usize >= i.methods.len() {
        // A field's getter slot: the receiver borrowed, or borrowed mutably if a getter that
        // implements it changes `this` (a plain field's reads it).
        let getters: Vec<DefId> = cx
            .impls
            .iter()
            .filter(|m| m.iface == iface && cx.has_impl(m))
            .filter_map(|m| m.methods.get(slot as usize).copied())
            .collect();
        let mutates = getters
            .into_iter()
            .any(|g| modes_of(cx, g).first() == Some(&PassMode::BorrowMut));
        return Some(vec![if mutates {
            PassMode::BorrowMut
        } else {
            PassMode::Borrow
        }]);
    }
    // A finished unit's slot as the app's passes raised it (`units::raised`).
    let (mut_this, params) = cx.slot_modes(iface, slot as usize)?;
    let this = match mut_this {
        true => PassMode::BorrowMut,
        false => PassMode::Borrow,
    };
    Some(std::iter::once(this).chain(params).collect())
}

/// Tables passed to a callee whose parameter modes are not known (a function value): it may
/// modify them, and they are read-only data.
/// A module constant passed to such a callee, which may modify it, is the one object the module
/// state keeps (`crate::kept_consts::keep`); a table that can't be kept is an error.
fn table_args(cx: &mut Ctx, args: &[Expr], to: &str, errors: &mut Vec<Diagnostic>) {
    for a in args {
        let table = table_arg(cx, a);
        if !table && !object_global_arg(cx, a) {
            continue;
        }
        if keep_root(cx, a) || !table {
            continue;
        }
        let name = global_root(cx, a).unwrap_or_default();
        let msg = format!("cannot pass module constant `{name}` to {to}");
        errors.push(crate::body::pure_init::table_escapes(&name, msg, a.span));
    }
    // The same for a value read out of a `shared<T>`, which other tasks read at the same time.
    for a in args.iter().filter(|a| cx.frozen_reads && frozen_root(a)) {
        let tn = cx.display(a.ty);
        errors.push(
            Diagnostic::error(
                format!("cannot pass a `{tn}` read out of a `shared` value to {to}"),
                a.span,
            )
            .with_note("the function may modify it, and a shared value is read-only: pass a copy, or call a named function"),
        );
    }
}

/// Is argument `a` (through upcasts) a module constant, or a part of one, that a change could be
/// seen through (`crate::body::pure_init::mutable_identity`)?
fn object_global_arg(cx: &Ctx, a: &Expr) -> bool {
    let mut x = a;
    while let E::Upcast(inner) | E::Downcast(inner) = &x.kind {
        x = inner;
    }
    global_root(cx, x).is_some() && crate::body::pure_init::mutable_identity(cx, x.ty)
}

/// Is argument `a` a table (through upcasts)?
fn table_arg(cx: &Ctx, a: &Expr) -> bool {
    let mut x = a;
    while let E::Upcast(inner) | E::Downcast(inner) = &x.kind {
        x = inner;
    }
    matches!(x.kind, E::Global(d) if crate::body::pure_init::is_table(cx, d))
}

/// Borrow argument place `e` mutably (through an upcast); returns whether a mode changed.
fn borrow_mut(cx: &mut Ctx, e: &mut Expr, errors: &mut Vec<Diagnostic>) -> bool {
    let target = match &mut e.kind {
        E::Upcast(inner) | E::Downcast(inner) => &mut **inner,
        _ => e,
    };
    if cx.frozen_reads && frozen_part(cx, target) {
        modifies_frozen(cx, target, errors);
        return false;
    }
    if !is_place(target) || outer_mode(target) != Some(UseMode::Borrow) {
        return false;
    }
    // Module state may be modified in place: a module-level `let`, or a module constant the call
    // may modify, which is then the one object the module state keeps, as in Node.
    if keep_root(cx, target) {
        // The slot is the place itself.
        if matches!(target.kind, E::Global(_)) {
            return false;
        }
        set_place_mode(target, UseMode::BorrowMut);
        return true;
    }
    if let Some(name) = global_root(cx, target) {
        errors.push(
            Diagnostic::error(
                format!("cannot modify module-level constant `{name}`"),
                target.span,
            )
            .with_note(match table_arg(cx, target) {
                true => format!("this call may modify it, and a table is read-only data: use a copy, `{name}.slice()`"),
                false => "this call may modify it; call it on a local copy instead".to_string(),
            }),
        );
        return false;
    }
    set_place_mode(target, UseMode::BorrowMut);
    true
}

/// A call may modify `target`, a value read out of a `shared`: an error.
fn modifies_frozen(cx: &Ctx, target: &Expr, errors: &mut Vec<Diagnostic>) {
    let tn = cx.display(target.ty);
    errors.push(Diagnostic::error(
        format!("this call may modify its argument, a `{tn}` read out of a `shared` value"),
        target.span,
    ).with_note("a shared value is read-only, since other tasks read it at the same time: pass a copy, or share a `Mutex`"));
}

fn outer_mode(e: &Expr) -> Option<UseMode> {
    match e.kind {
        E::Local(_, m)
        | E::Field { mode: m, .. }
        | E::Index { mode: m, .. }
        | E::UnwrapSome(_, m)
        | E::UnwrapVariant { mode: m, .. } => Some(m),
        E::Downcast(ref x) => outer_mode(x),
        E::Global(_) => Some(UseMode::Borrow),
        _ => None,
    }
}

/// Is place `e` rooted at module state: a module-level `let`, or a module constant kept there
/// from now on (`crate::kept_consts::keep`)?
fn keep_root(cx: &mut Ctx, e: &Expr) -> bool {
    match &e.kind {
        E::Global(d) => crate::kept_consts::keep(cx, *d),
        E::Field { base, .. }
        | E::Index { base, .. }
        | E::UnwrapSome(base, _)
        | E::UnwrapVariant { expr: base, .. }
        | E::Upcast(base)
        | E::Downcast(base) => keep_root(cx, base),
        _ => false,
    }
}

/// The module constant place `e` is rooted at, if any.
fn global_root(cx: &Ctx, e: &Expr) -> Option<String> {
    match &e.kind {
        E::Global(d) => Some(cx.global(*d).map(|g| g.name.clone()).unwrap_or_default()),
        E::Field { base, .. }
        | E::Index { base, .. }
        | E::UnwrapSome(base, _)
        | E::UnwrapVariant { expr: base, .. }
        | E::Downcast(base) => global_root(cx, base),
        _ => None,
    }
}

/// How a function-valued argument may modify its own arguments.
#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Callback {
    None,
    Unknown,
    Modifies,
}

fn callback(cx: &mut Ctx, a: &Expr) -> Callback {
    let TyKind::FnPtr { params, .. } = cx.ty.kind(a.ty).clone() else {
        return Callback::None;
    };
    if params.iter().all(|t| cx.is_copy(*t) || unchanging(cx, *t)) {
        return Callback::None;
    }
    let modifies = match &a.kind {
        E::Closure(def) => match &cx.defs[def.0 as usize] {
            Some(Def::Fn(c)) => c.params[c.captures.len()..]
                .iter()
                .any(|p| c.body.locals[p.local.0 as usize].mutable && p.mode != PassMode::Copy),
            _ => false,
        },
        // A finished unit's function as the app's passes raised it (`units::raised`).
        E::FnRef(def, _) => cx.own_param_modes(*def).contains(&PassMode::BorrowMut),
        _ => return Callback::Unknown,
    };
    match modifies {
        true => Callback::Modifies,
        false => Callback::None,
    }
}

/// Is a value of type `t` one that no write changes, though it isn't copied: a string, a union or an
/// option of those and of numbers? A function given one can at most assign its own parameter.
fn unchanging(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Option(t, _) => unchanging(cx, *t),
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Literal(_)
        | TyKind::Symbol => true,
        _ => (cx.union_def(t))
            .and_then(|(d, _)| cx.enum_info(d))
            .is_some_and(|e| e.variants.iter().all(|v| unchanging(cx, v.payload[0]))),
    }
}

/// The callback rule (module docs). `own`: bit `i`, the callee calls argument `i` only with
/// values it makes (`FnInfo::lent_fn_params`), so it is no way to change the others.
fn callbacks(cx: &mut Ctx, args: &mut [Expr], own: u64, errors: &mut Vec<Diagnostic>) -> bool {
    let kinds: Vec<Callback> = (args.iter().enumerate())
        .map(|(i, a)| match i < 64 && own & (1 << i) != 0 {
            true => Callback::None,
            false => callback(cx, a),
        })
        .collect();
    let mut changed = false;
    for (i, arg) in args.iter_mut().enumerate() {
        let others = kinds
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, k)| *k)
            .max()
            .unwrap_or(Callback::None);
        let hit = match others {
            Callback::Modifies => true,
            // A table can't be told apart from a copy here either: the function value may be
            // the one that modifies it.
            Callback::Unknown => {
                super::evidence::in_root_memory(arg)
                    || table_arg(cx, arg)
                    || object_global_arg(cx, arg)
                    || cx.frozen_reads && frozen_root(arg)
            }
            Callback::None => false,
        };
        // Only `Borrow` places change: Copy arguments are copied, receivers of any type
        // borrowed.
        if hit {
            changed |= borrow_mut(cx, arg, errors);
        }
    }
    changed
}

/// Is `e` read out of a `shared`, or derived from such a read (`derived`)?
fn frozen_part(cx: &Ctx, e: &Expr) -> bool {
    super::derived::roots(cx, e).frozen
}
