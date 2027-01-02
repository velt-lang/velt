//! `hookCall` of a hook whose module isn't loaded (#2882). A std module that calls a hook by role
//! (`hookCall("sched_blocking_run", …)`, velt_common `std_hooks.rs`) shouldn't load the hook's
//! module because a body that calls it was checked: a body is checked when a checked call asks
//! for its result, or when its module is checked whole, live or not. So the call is checked
//! against a *stub*, a function typed from the table's signature ([`stub`]), and the live walk
//! binds it ([`bind`]): a live definition calling the stub loads the hook's module, and its calls
//! (and what they throw) name the hook's own definition from then on, before the walk records
//! what it reaches. Code that isn't live keeps the stub; lowering never builds it.
//!
//! Binding checks the hook's definition against the stub (its type parameters, parameter types,
//! result and whether it is async) and reports an ICE where they differ, so a table that drifted
//! from std can't type a call wrongly. `velt_sema`'s test `std_hooks.rs` checks the table
//! against std as a whole (`throws` and passing modes included).
//!
//! The module is demanded when the call is checked, as with laziness off, for the program's own
//! code (checked whole, and nearly all live), for a signature the stub can't express (a union, an
//! object-literal type, or a named type no loaded std module, or more than one, knows by that
//! name), when no loader serves std modules on demand, and for a hook that a round before
//! reached only after the passes that follow the check (`Assumed::hooks`): too late to load a
//! module then, so the check runs again with it.
//!
//! The editor's analysis (`ide`) checks every body, live or not, and never lowers, so it takes
//! the stub too: with a loader, the live walk binds it as `velt check`'s does, for one demand set
//! (a prelude method nothing calls demands nothing); without one (`velt ts-compat` analysing what
//! its check loaded), a stub no live code needed stays unbound, where demanding its module would
//! report it as not loaded.
//!
//! A prebuilt hook (velt_common `std_hooks/prebuilt.rs`) whose module's object the build links
//! is neither: its calls name a `declare function` typed the same way ([`declared`]), which
//! never binds, and its module is never loaded. That function is a plain extern to the rest of
//! the check and to lowering, which calls the object's entry point as it called the runtime's.
//! A lowered prebuilt hook its constructs demand is declared the same way ([`declared_lowered`]),
//! and lowering's builder calls the declared function (`velt_vir` `hook_calls.rs`). A program
//! that loads any of the module's private modules (`prebuilt::private`, the module itself
//! among them) calls none: the object keeps their state, which would then be in two copies. One
//! object may serve several modules (`prebuilt::object_of`: the executor's, whose private modules
//! other std modules import); a program that loads one of its private modules
//! after its hooks were declared (one that calls C with a callback, then reads a file on the
//! blocking pool) is checked again with none of that object's ([`late_conflicts`]).

use rustc_hash::FxHashMap;
use velt_common::hook_sig::{FnSig, Mode, Sig, T};
use velt_common::std_hooks::{prebuilt, HOOKS};
use velt_common::Span;

use crate::ctx::{Ctx, Item};
use crate::defs::{BodyState, DeclaredThrows, DefInfo, FnInfo, FnKind, ParamSig, ThrowSrc};
use crate::hir::{Callee, DefId, ExprKind as E, FloatTy, IntTy, Nothing, PassMode, TyId, TyKind};

/// The stubs of one check.
#[derive(Clone, Default)]
pub(crate) struct Stubs {
    /// Per hook (its index in `HOOKS`): its stub.
    by_hook: FxHashMap<usize, DefId>,
    /// Per stub: its hook's index, and the hook's definition once bound.
    hooks: FxHashMap<DefId, (usize, Option<DefId>)>,
    /// Per stub: the first call checked against it, where an ICE of its binding points.
    first_call: FxHashMap<DefId, Span>,
    /// Hooks a round before reached only after the passes: no stub for them, their modules are
    /// demanded when the call is checked (`Assumed::hooks`).
    at_check: Vec<usize>,
    /// Per prebuilt hook asked about ([`declared`]): its declared function, `None` where the
    /// build has no object of its module.
    declared: FxHashMap<usize, Option<DefId>>,
    /// Per definition: the hooks (`HOOKS` indexes) its `hookCall`s name whose modules were not
    /// loaded when it was checked without being live (the editor's analysis, or a check without
    /// a load callback): demanded once it is live ([`demand_hook_calls`]).
    pub(super) hook_calls: FxHashMap<DefId, Vec<usize>>,
    /// Lowered prebuilt hooks declared for their constructs ([`declared_lowered`]) whose module
    /// was not loaded then: checked once it is ([`check_loaded_declared`]).
    lowered_declared: Vec<usize>,
    /// Objects a round before declared hooks of though the program loaded one of their private
    /// modules later (`Assumed::own`): none of theirs is declared.
    pub(super) not_linked: Vec<String>,
    /// The program has the executor ([`executor_there`]).
    executor_there: bool,
    /// Its object may be linked ([`entries_linked`]).
    entries_linked: bool,
    /// How many modules and declared hooks there were when it was last looked for.
    executor_looked: (usize, usize),
}

impl Stubs {
    /// Demand the modules of `hooks` when a call of one is checked: a round before reached it
    /// only after the passes.
    pub(super) fn demand_at_check(&mut self, hooks: &[usize]) {
        self.at_check = hooks.to_vec();
    }

    /// Did a round before reach hook `index` only after the passes (`Assumed::hooks`)?
    pub(super) fn assumed(&self, index: usize) -> bool {
        self.at_check.contains(&index)
    }

    /// The hook (its index in `HOOKS`) whose stub is `d`.
    pub(super) fn hook_of(&self, d: DefId) -> Option<usize> {
        self.hooks.get(&d).map(|&(index, _)| index)
    }

    /// Has the check made any stub?
    pub(super) fn any(&self) -> bool {
        !self.hooks.is_empty()
    }

    /// In live code of `caller`: a call `e` of a stub names the hook's definition when it is
    /// bound, and is noted in `unbound` otherwise.
    pub(super) fn note(
        &self,
        caller: DefId,
        e: &mut crate::hir::Expr,
        unbound: &mut Vec<(DefId, DefId)>,
    ) {
        if let E::Call {
            callee: Callee::Def(d, _),
            ..
        } = &mut e.kind
        {
            match self.hooks.get(d) {
                Some((_, Some(real))) => *d = *real,
                Some((_, None)) => unbound.push((caller, *d)),
                None => {}
            }
        }
    }

    /// `caller`'s throw sources name the hooks' definitions where they named a bound stub.
    pub(super) fn rebind_throws(&self, srcs: &mut [ThrowSrc]) {
        for s in srcs {
            if let ThrowSrc::Call(d, ..) | ThrowSrc::Defaults(d, ..) = s {
                if let Some((_, Some(real))) = self.hooks.get(d) {
                    *d = *real;
                }
            }
        }
    }
}

/// Demand the modules of the hooks live definition `d` calls by role ([`Stubs::hook_calls`]), and
/// make the hooks live.
pub(super) fn demand_hook_calls(cx: &mut Ctx, d: DefId) {
    let Some(hooks) = cx.lazy.stubs.hook_calls.remove(&d) else {
        return;
    };
    for h in hooks.into_iter().map(|i| &HOOKS[i]) {
        cx.demand_std(h.module());
        if let Some(Item::Def(f)) = cx.std_def(h.qualified()) {
            super::live::mark(cx, f);
        }
    }
}

/// The definition a `hookCall` of `HOOKS[index]` in `module` calls when the hook's module isn't
/// loaded: its stub, made the first time. `None` where the module is to be demanded now: laziness
/// is off or checks everything, the passes after the check have run, no loader serves modules on
/// demand, or the stub can't express the signature; the editor's analysis, which never lowers,
/// takes a stub with laziness on or without a loader. `span` is the call's.
pub(crate) fn stub(cx: &mut Ctx, index: usize, module: usize, span: Span) -> Option<DefId> {
    let lazy = !cx.lazy.modules.is_empty();
    let editor = cx.ide.is_some() && (lazy || cx.loads.is_none());
    let check = lazy && !cx.lazy.check_all && cx.loads.is_some();
    if !(editor || check) || cx.lazy.finishing() {
        return None;
    }
    // The program's own code is checked whole and nearly all live: no stub for it.
    let program = !cx.modules[module].is_std || module == cx.root;
    if program || cx.lazy.stubs.at_check.contains(&index) {
        return None;
    }
    if let Some(&d) = cx.lazy.stubs.by_hook.get(&index) {
        return Some(d);
    }
    let Sig::Fn(sig) = &HOOKS[index].sig else {
        return None;
    };
    let info = stub_info(cx, index, sig, module)?;
    let d = cx.alloc_def(Span::DUMMY, DefInfo::Fn(Box::new(info)));
    cx.lazy.stubs.by_hook.insert(index, d);
    cx.lazy.stubs.hooks.insert(d, (index, None));
    cx.lazy.stubs.first_call.insert(d, span);
    Some(d)
}

/// The function a `hookCall` of `HOOKS[index]` in `module` calls when the hook is prebuilt
/// (velt_common `std_hooks/prebuilt.rs`) and the build links its module's object (the driver's
/// [`crate::Loads::prebuilt`]): a `declare function` named by `prebuilt::symbol`, typed from the
/// table, as any extern is. The hook's module is not loaded for
/// it. Made once per check; `None` otherwise, and the call goes on as for any hook.
pub(crate) fn declared(cx: &mut Ctx, index: usize, module: usize) -> Option<DefId> {
    if !HOOKS[index].prebuilt {
        return None;
    }
    if let Some(&d) = cx.lazy.stubs.declared.get(&index) {
        return d;
    }
    let object = prebuilt::object_of(HOOKS[index].module_entry, cx.wasm32);
    // A library compiles the executor in, with its own turns and end (`prebuilt::LIBRARY`).
    let compiled_in = cx.library && object == prebuilt::EXECUTOR;
    let linked = !compiled_in
        && !cx.lazy.stubs.not_linked.iter().any(|o| o == object)
        && !own_loaded(cx, object)
        && (cx.loads.and_then(|l| l.prebuilt)).is_some_and(|linked| linked(index))
        && called_objects_linked(cx, object);
    let d = match (linked, &HOOKS[index].sig) {
        (true, Sig::Fn(sig)) => stub_info(cx, index, sig, module).map(|mut f| {
            f.name = prebuilt::symbol(&HOOKS[index]);
            f.kind = FnKind::Extern;
            cx.alloc_def(Span::DUMMY, DefInfo::Fn(Box::new(f)))
        }),
        _ => None,
    };
    cx.lazy.stubs.declared.insert(index, d);
    // A native program that calls C reaches the executor by one hook (`hookCall`), without async
    // code: lowering may call others, as where the hook's module is loaded with the rest.
    if d.is_some() && object == prebuilt::EXECUTOR && !cx.wasm32 {
        for (_, h) in prebuilt::of_object(object, false, false).filter(|(_, h)| h.lowered) {
            declared_lowered(cx, h);
        }
    }
    d
}

/// Does the build link the objects that object `object` calls (`prebuilt::calls_objects`), with
/// none of their private modules loaded by the program?
fn called_objects_linked(cx: &Ctx, object: &str) -> bool {
    let linked = cx.loads.and_then(|l| l.prebuilt);
    (prebuilt::calls_objects(object, cx.wasm32).iter()).all(|other| {
        !own_loaded(cx, other)
            && (prebuilt::of_module(other).next())
                .is_some_and(|(i, _)| linked.is_some_and(|linked| linked(i)))
    })
}

/// Has the program loaded a private module of object `object` (`prebuilt::private`)?
/// Not the executor's native object: its words of state are the program's (`prebuilt.rs`
/// "Entries"), so a program may hold some of its modules' functions beside it.
fn own_loaded(cx: &Ctx, object: &str) -> bool {
    if object == prebuilt::EXECUTOR && !cx.wasm32 {
        return false;
    }
    private_loaded(cx, object)
}

/// Has the program loaded a private module of object `object`, or of one that it calls, which the
/// link would add with it? Or is it a test of std that makes the executor pause at chosen points
/// (`prebuilt::TESTS_ONLY`), which the object's code doesn't?
fn conflicts(cx: &Ctx, object: &str) -> bool {
    let called = prebuilt::calls_objects(object, cx.wasm32);
    own_loaded(cx, object)
        || called.iter().any(|other| own_loaded(cx, other))
        || object == prebuilt::EXECUTOR
            && (prebuilt::TESTS_ONLY.iter()).any(|&f| cx.lazy.live.std_noted.contains(f))
}

/// Is a private module of object `object` loaded?
fn private_loaded(cx: &Ctx, object: &str) -> bool {
    (prebuilt::private(object).iter()).any(|m| crate::collect::exports::std_module(cx, m).is_some())
}

/// The objects whose hooks this check declared ([`declared`]) though the program has loaded one
/// of their private modules since: their state would be in two copies. The modules that import
/// the executor's internals (abort signals, the sockets) load before any hook is declared; one
/// loaded for a hook live code calls may load after (`too_late` starts another round).
pub(super) fn late_conflicts(cx: &Ctx) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = vec![];
    for (&index, d) in &cx.lazy.stubs.declared {
        let object = prebuilt::object_of(HOOKS[index].module_entry, cx.wasm32);
        if d.is_some() && !out.contains(&object) && conflicts(cx, object) {
            out.push(object);
        }
    }
    // Called by its entries alone ([`entries_linked`]).
    let executor = prebuilt::EXECUTOR;
    if !cx.entries.is_empty() && !out.contains(&executor) && conflicts(cx, executor) {
        out.push(executor);
    }
    out.sort_unstable();
    out
}

/// May the program, which has the executor ([`executor_there`]), call the entries of its object
/// (`crate::entries`)? As its hooks ([`declared`]): not where it holds state of an object the
/// executor's calls (std's writer's: the tests of stdout's buffer load it), which would come with
/// it.
pub(crate) fn entries_linked(cx: &mut Ctx) -> bool {
    executor_there(cx) && cx.lazy.stubs.entries_linked
}

/// Has the program the executor: a module of it loaded, or a hook of its object declared?
fn executor_there(cx: &mut Ctx) -> bool {
    // Asked for each function of std: looked for again only once a module or a hook was added.
    let now = (cx.modules.len(), cx.lazy.stubs.declared.len());
    if cx.lazy.stubs.executor_looked == now {
        return cx.lazy.stubs.executor_there;
    }
    cx.lazy.stubs.executor_looked = now;
    let object = prebuilt::EXECUTOR;
    if !cx.lazy.stubs.executor_there {
        let declared = (cx.lazy.stubs.declared.iter()).any(|(&i, d)| {
            d.is_some() && prebuilt::object_of(HOOKS[i].module_entry, cx.wasm32) == object
        });
        cx.lazy.stubs.executor_there = declared || private_loaded(cx, object);
    }
    // Not asked without the executor: what a build asks for, it has found and links.
    cx.lazy.stubs.entries_linked = cx.lazy.stubs.executor_there
        && !cx.lazy.stubs.not_linked.iter().any(|o| o == object)
        && called_objects_linked(cx, object);
    cx.lazy.stubs.executor_there
}

/// For lowered hook `h` its constructs demand: whether it is a prebuilt hook whose module is not
/// loaded and whose object the build links, now declared ([`declared`]), so that its module is
/// not loaded either. Lowering finds the declared function by its symbol.
pub(super) fn declared_lowered(cx: &mut Ctx, h: &velt_common::std_hooks::Hook) -> bool {
    if !h.prebuilt || crate::collect::exports::std_module(cx, h.module()).is_some() {
        return false;
    }
    let Some(index) = HOOKS.iter().position(|x| x.name == h.name) else {
        return false;
    };
    // Its module, would it be loaded: the prelude's, whose names its signature's types are.
    let declared = declared(cx, index, 0).is_some();
    if declared && !cx.lazy.stubs.lowered_declared.contains(&index) {
        cx.lazy.stubs.lowered_declared.push(index);
    }
    declared
}

/// Where the build links the executor's prebuilt object (velt_common `std_hooks/prebuilt.rs`
/// `EXECUTOR`; natively a debug build): every hook lowering may call of it declared as its entry
/// point ([`declared_lowered`]), and no executor module loaded; else false.
pub(super) fn executor_declared(cx: &mut Ctx) -> bool {
    use velt_common::std_hooks::prebuilt::{of_object, EXECUTOR, HOST_MODULES};
    let hooks: Vec<_> = (of_object(EXECUTOR, cx.wasm32, true).map(|(_, h)| h))
        .filter(|h| h.lowered)
        .collect();
    // A JS host's turns (`HOST_MODULES`): declared where the build links them, needed nowhere
    // else (lowering calls them only for a JS host).
    let mut all = true;
    for h in hooks {
        all &= declared_lowered(cx, h) || HOST_MODULES.contains(&h.module_entry);
    }
    all
}

/// The lowered prebuilt hooks declared for their constructs ([`declared_lowered`]) whose module
/// live code loaded since (async code loads std/lang/string/positions, `charCodeAt`'s): lowering
/// calls a loaded hook's own function (`velt_vir` `hook_calls.rs`), so each is marked live and
/// checked, as it would have been had its module been loaded first (#4215). Whether any was.
/// One live only once the passes have run is a late definition, as any (`check_found`).
pub(super) fn check_loaded_declared(cx: &mut Ctx) -> bool {
    let mut marked = false;
    let mut still = vec![];
    for index in std::mem::take(&mut cx.lazy.stubs.lowered_declared) {
        match cx.std_def(HOOKS[index].qualified()) {
            Some(Item::Def(d)) => marked |= super::live::mark(cx, d),
            _ => still.push(index),
        }
    }
    cx.lazy.stubs.lowered_declared = still;
    marked
}

/// The stub's signature: the table's, with its passing modes fixed.
fn stub_info<'m>(cx: &mut Ctx<'m>, index: usize, sig: &FnSig, module: usize) -> Option<FnInfo<'m>> {
    let mut params = Vec::with_capacity(sig.params.len());
    for (k, p) in sig.params.iter().enumerate() {
        params.push(ParamSig {
            name: format!("p{k}"),
            span: Span::DUMMY,
            ty: ty_of(cx, &p.ty)?,
            mode: match p.mode {
                Mode::Value => PassMode::Copy,
                Mode::Borrow => PassMode::Borrow,
                Mode::BorrowMut => PassMode::BorrowMut,
                Mode::Owned => PassMode::Owned,
            },
            default: None,
        });
    }
    let mut ret = ty_of(cx, &sig.ret)?;
    let mut throws = match &sig.throws {
        Some(t) => Some(ty_of(cx, t)?),
        None => None,
    };
    if sig.is_async {
        // Declared as written, `Promise<R, E>`: what it throws rejects the promise.
        let e = throws.take().unwrap_or(cx.ty.never);
        ret = cx.ty.promise_rejecting(ret, e);
    }
    let name = format!("hookCall:{}", HOOKS[index].name);
    let mut f =
        crate::collect::fn_placeholder(name, Span::DUMMY, Span::DUMMY, module, FnKind::Free, None);
    for g in 0..sig.generics {
        f.generics.push(&T::Param(g).to_string());
    }
    f.params = params;
    f.ret = ret;
    f.fixed_modes = true;
    f.state = BodyState::Done;
    f.is_async = sig.is_async;
    f.declared_throws = throws.map(|t| DeclaredThrows {
        ty: Some(t),
        span: Span::DUMMY,
        from_body: false,
        written: None,
        by_c: false,
    });
    f.throws = throws;
    Some(f)
}

/// The type `t` of the table's type language, where the stub can express it.
fn ty_of(cx: &mut Ctx, t: &T) -> Option<TyId> {
    let ty = &mut cx.ty;
    let int = |ty: &mut crate::types::Types, i| ty.intern(TyKind::Int(i));
    Some(match t {
        T::I8 => int(ty, IntTy::I8),
        T::I16 => int(ty, IntTy::I16),
        T::I32 => int(ty, IntTy::I32),
        T::I64 => int(ty, IntTy::I64),
        T::ISize => int(ty, IntTy::ISize),
        T::U8 => int(ty, IntTy::U8),
        T::U16 => int(ty, IntTy::U16),
        T::U32 => int(ty, IntTy::U32),
        T::U64 => int(ty, IntTy::U64),
        T::USize => int(ty, IntTy::USize),
        T::F32 => ty.intern(TyKind::Float(FloatTy::F32)),
        T::F64 => ty.intern(TyKind::Float(FloatTy::F64)),
        T::Bool => ty.intern(TyKind::Bool),
        T::Str => ty.intern(TyKind::Str),
        T::Void => ty.unit,
        T::Never => ty.never,
        T::Symbol => ty.intern(TyKind::Symbol),
        T::Param(n) => ty.param(*n),
        T::Array(e) => {
            let e = ty_of(cx, e)?;
            cx.ty.array(e)
        }
        T::Tuple(ts) => {
            let ts = ts
                .iter()
                .map(|t| ty_of(cx, t))
                .collect::<Option<Vec<_>>>()?;
            cx.ty.intern(TyKind::Tuple(ts))
        }
        T::OrNull(t) => {
            let t = ty_of(cx, t)?;
            cx.ty.option_of(t, Nothing::Null)
        }
        T::OrUndefined(t) => {
            let t = ty_of(cx, t)?;
            cx.ty.option_of(t, Nothing::Undefined)
        }
        T::Promise(v, e) => {
            let (v, e) = (ty_of(cx, v)?, ty_of(cx, e)?);
            cx.ty.promise_rejecting(v, e)
        }
        T::Fn {
            params,
            ret,
            throws,
            rest,
        } => {
            let params = params
                .iter()
                .map(|t| ty_of(cx, t))
                .collect::<Option<Vec<_>>>()?;
            let ret = ty_of(cx, ret)?;
            let throws = match throws {
                Some(t) => ty_of(cx, t)?,
                None => cx.ty.never,
            };
            cx.ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws,
                rest: *rest,
            })
        }
        T::Named(n, args) if !n.starts_with('{') => {
            let args = args
                .iter()
                .map(|t| ty_of(cx, t))
                .collect::<Option<Vec<_>>>()?;
            let d = named(cx, n)?;
            match (cx.adt(d).is_some(), cx.iface(d).is_some()) {
                (true, _) => cx.ty.intern(TyKind::Adt(d, args)),
                (_, true) => cx.ty.intern(TyKind::Dyn(d, args)),
                _ => return None,
            }
        }
        T::Union(_) | T::Named(..) => return None,
    })
}

/// The std class, struct or interface named `name` (the table's last name segment): the one
/// definition the loaded std modules know by that name, own or imported. `None` when none does
/// (its module isn't loaded) or several do.
fn named(cx: &Ctx, name: &str) -> Option<DefId> {
    let mut found = None;
    for m in 0..cx.scopes.len() {
        if !cx.modules.get(m).is_some_and(|sm| sm.is_std) || !super::module_exists(cx, m) {
            continue;
        }
        if let Some(Item::Def(d)) = cx.scopes[m].items.get(name) {
            match found {
                None => found = Some(*d),
                Some(f) if f == *d => {}
                Some(_) => return None,
            }
        }
    }
    found
}

/// Binds the stubs that live code calls (`(caller, stub)`): loads each hook's module, checks its
/// definition against the stub, and makes the callers' calls and throw sources name it. Gives
/// what each bound stub now is.
pub(super) fn bind(cx: &mut Ctx, calls: &[(DefId, DefId)]) -> FxHashMap<DefId, DefId> {
    let mut bound = FxHashMap::default();
    for &(_, s) in calls {
        if bound.contains_key(&s) {
            continue;
        }
        let Some(&(index, done)) = cx.lazy.stubs.hooks.get(&s) else {
            continue;
        };
        let real = match done {
            Some(real) => real,
            None => match bind_one(cx, index, s) {
                Some(real) => real,
                None => continue,
            },
        };
        bound.insert(s, real);
    }
    let mut callers: Vec<DefId> = calls.iter().map(|&(c, _)| c).collect();
    callers.sort_unstable();
    callers.dedup();
    for c in callers {
        rebind(cx, c);
    }
    bound
}

/// Loads hook `index`'s module and finds its definition, checked against stub `s`.
fn bind_one(cx: &mut Ctx, index: usize, s: DefId) -> Option<DefId> {
    let h = &HOOKS[index];
    let at = cx
        .lazy
        .stubs
        .first_call
        .get(&s)
        .copied()
        .unwrap_or(Span::DUMMY);
    if cx.lazy.finishing() {
        // Reached by what the passes after the check made: the next round demands its module
        // when the call is checked.
        cx.lazy.live.late.hooks.push(index);
        return None;
    }
    cx.demand_std(h.module());
    let real = match cx.std_def(h.qualified()) {
        Some(Item::Def(d)) if matches!(cx.info[d.0 as usize], DefInfo::Fn(_)) => d,
        _ => {
            let msg = format!(
                "ICE: `hookCall`'s hook `{}` ({}) is not loaded",
                h.name,
                h.qualified()
            );
            cx.err(msg, at);
            return None;
        }
    };
    if let Some(why) = differs(cx, s, real) {
        let msg = format!(
            "ICE: the hook `{}` ({}) differs from its signature in velt_common's `std_hooks.rs`: {why}",
            h.name,
            h.qualified()
        );
        cx.err(msg, at);
        return None;
    }
    if let Some(e) = cx.lazy.stubs.hooks.get_mut(&s) {
        e.1 = Some(real);
    }
    Some(real)
}

/// How hook definition `real` differs from stub `s` (`None`: it doesn't).
fn differs(cx: &Ctx, s: DefId, real: DefId) -> Option<String> {
    let (s, r) = (cx.fn_info(s), cx.fn_info(real));
    if s.generics.len() != r.generics.len() {
        return Some(format!("{} type parameters", r.generics.len()));
    }
    if s.params.len() != r.params.len() {
        return Some(format!("{} parameters", r.params.len()));
    }
    if let Some(k) = (s.params.iter().zip(&r.params)).position(|(a, b)| a.ty != b.ty) {
        return Some(format!("parameter {} has another type", k + 1));
    }
    if s.ret != r.ret {
        return Some("the result has another type".to_string());
    }
    if s.is_async != r.is_async {
        return Some(format!("async: {}", r.is_async));
    }
    None
}

/// The calls and throw sources of `caller`'s checked code name the hooks' definitions where they
/// named a bound stub.
fn rebind(cx: &mut Ctx, caller: DefId) {
    let i = caller.0 as usize;
    let stubs = &cx.lazy.stubs;
    let mut unbound = vec![];
    if let Some(crate::hir::Def::Fn(f)) = &mut cx.defs[i] {
        crate::visit::exprs_mut(&mut f.body.block, &mut |e| {
            stubs.note(caller, e, &mut unbound)
        });
    }
    match &mut cx.info[i] {
        DefInfo::Fn(f) => {
            stubs.rebind_throws(&mut f.throw_srcs);
            for e in f.params.iter_mut().filter_map(|p| p.default.as_mut()) {
                crate::visit::exprs_in(e, &mut |e| stubs.note(caller, e, &mut unbound));
            }
        }
        // A module constant's or slot's initializer.
        DefInfo::Global(g) => {
            if let Some(e) = &mut g.init {
                crate::visit::exprs_in(e, &mut |e| stubs.note(caller, e, &mut unbound));
            }
        }
        _ => {}
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Stubs {
        by_hook, hooks, first_call, at_check, declared, hook_calls, lowered_declared,
        not_linked, executor_there, entries_linked, executor_looked,
    }
}
