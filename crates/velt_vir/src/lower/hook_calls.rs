//! Typed calls of std's lowered hooks (velt_common `std_hooks.rs`), one builder per lowered
//! function hook, generated from the table's signatures ([`velt_common::std_hook_table!`]): the
//! signature is written once, there, and `velt_sema`'s test checks it against std.
//!
//! A builder takes each argument wrapped in a marker of the hook's parameter type ([`ty`]'s
//! markers, which the call site names: `ty::Str::arg(buf)`). What the Rust compiler checks, so
//! that a call site that gets one of them wrong does not build:
//! - the arity;
//! - the order and kind of the markers (`ty::I64` where the table has `i64`, `ty::Array<ty::Gen>`
//!   where it has `[A]`);
//! - [`Arg`] for a `Copy` or borrowed parameter and [`Own`] for an owned one;
//! - the number of type arguments (`[TyId; N]`);
//! - the result's marker (the `R` of [`Call<R>`] and [`Val<R>`]).
//!
//! What it does not check: that the operand inside a marker has that type. `ty::Str::arg(v)` is
//! the call site's assertion that `v` is a string's address, so `ty::I64::arg(s),
//! ty::Str::arg(n)` with the operands swapped compiles. A debug build of the compiler (the one
//! the golden tests run) checks it instead: [`Call::with`] asserts that each operand's VIR type
//! is the parameter's (`Ptr` for an aggregate, which is passed by its address).
//!
//! A builder finds the definition, applies the passing modes (an owned parameter is given a
//! moved value or a share of a borrowed one: [`Own`]) and returns a [`Call`], which emits the call
//! the way the site needs it ([`Call::emit`], [`Call::emit_to`], [`Call::emit_std`],
//! [`Call::emit_fault`]). A hook lowering cannot do without is an ICE when std lacks it; a
//! `fallback` hook's builder returns `None` when the program doesn't load its module or sema left
//! it unchecked (its module loaded without it is an ICE: std_defs.rs), and the caller writes the
//! value another way (another hook, or lowering's own glue). The builder of a hook whose entry lists
//! `constructs(…)` takes the [`Construct`] the call site lowers, and asserts (in release compilers too: one bit test) that
//! sema demanded the hook (`hir::Program::hooks_demanded`, velt_common `hook_demand.rs`): a
//! construct missing from the table is an ICE naming it. A `prebuilt` hook whose module the
//! program doesn't load is a call of the function sema declared for it in the module's object
//! (`velt_hook_<name>`, `velt_sema` `lazy_std/hook_stubs.rs` `declared_lowered`), as an extern
//! ([`Call::declared`]). Builders are `#[inline]` and allocate only the call's argument list.
//!
//! `velt_vir::hook_args`'s doctest shows that a call with the wrong markers does not compile.

use std::marker::PhantomData;

pub(super) use velt_common::std_hooks::Construct;
use velt_common::std_hooks::Mode;
use velt_sema::hir::{self, DefId, PassMode, TyId};

use super::{ice, unit, Cx, FnLower};
use crate::lower::record::Overview;
use crate::vir::{Callee, Const, ExternId, FuncId, Operand, Place, Proj, StaticId, Ty};

/// The marker types of the hooks' type language (velt_common `hook_sig.rs`): what a builder's
/// argument or result is. A std class is the marker of its name; type arguments are given to the
/// builder as `targs`, so `ArrayView<A>` is [`ty::ArrayView`] and `A` is [`ty::Gen`].
#[allow(dead_code)] // Type-level only: a marker is never a value.
pub mod ty {
    use std::marker::PhantomData;

    macro_rules! markers {
        ($($m:ident),* $(,)?) => { $(pub struct $m;)* };
    }
    markers!(I8, I16, I32, I64, ISize, U8, U16, U32, U64, USize, F32, F64, Bool, Str, Void, Never);
    markers!(Symbol, Any, Unknown, Gen, Tuple, Union, Object, Func);
    // The std classes in lowered hooks' signatures.
    markers!(
        ArrayView,
        RecordViewSource,
        ExtraKeys,
        BufferView,
        CString,
        ClassMarker,
        Date,
        Error,
        HostRef,
        HostSettled,
        IteratorHelper,
        Map,
        Ptr,
        Record,
        Set,
        TupleView
    );
    pub struct Array<E>(PhantomData<E>);
    pub struct OrNull<E>(PhantomData<E>);
    pub struct OrUndefined<E>(PhantomData<E>);
    pub struct Promise<V>(PhantomData<V>);
}

/// The marker type of a type of the language.
macro_rules! rty {
    (i8) => { ty::I8 };
    (i16) => { ty::I16 };
    (i32) => { ty::I32 };
    (i64) => { ty::I64 };
    (isize) => { ty::ISize };
    (u8) => { ty::U8 };
    (u16) => { ty::U16 };
    (u32) => { ty::U32 };
    (u64) => { ty::U64 };
    (usize) => { ty::USize };
    (f32) => { ty::F32 };
    (f64) => { ty::F64 };
    (bool) => { ty::Bool };
    (string) => { ty::Str };
    (void) => { ty::Void };
    (never) => { ty::Never };
    (symbol) => { ty::Symbol };
    (any) => { ty::Any };
    (unknown) => { ty::Unknown };
    (A) => { ty::Gen };
    (B) => { ty::Gen };
    (C) => { ty::Gen };
    (D) => { ty::Gen };
    ([ $($e:tt)+ ]) => { ty::Array<rty!($($e)+)> };
    (or_null ( $($x:tt)+ )) => { ty::OrNull<rty!($($x)+)> };
    (or_undefined ( $($x:tt)+ )) => { ty::OrUndefined<rty!($($x)+)> };
    (Promise ( $t:tt $(($($ta:tt)*))?, $($e:tt)* )) => { ty::Promise<rty!($t $(($($ta)*))?)> };
    (tuple $x:tt) => { ty::Tuple };
    (union $x:tt) => { ty::Union };
    (object $x:tt) => { ty::Object };
    (Fn $x:tt) => { ty::Func };
    (FnRest $x:tt) => { ty::Func };
    ($n:ident $(($($a:tt)*))?) => { ty::$n };
}

/// Names a call site uses for what it passes: `ty::Str::arg(buf)`, `ty::Any::shared(place)`.
pub trait HookTy: Sized {
    /// The argument as the call passes it: a scalar or a pointer by value, an aggregate (a
    /// string, an `any`) by its address.
    #[inline]
    fn arg(op: Operand) -> Arg<Self> {
        Arg(op, PhantomData)
    }
    /// For an owned parameter: a value the caller gives up, as [`Self::arg`] passes it.
    #[inline]
    fn moved(op: Operand) -> Own<Self> {
        Own(How::As(op), PhantomData)
    }
    /// For an owned parameter: a new reference to the value at `place`, which the caller keeps.
    #[inline]
    fn shared(place: Place) -> Own<Self> {
        Own(How::Share(place), PhantomData)
    }
}

impl<T> HookTy for T {}

/// An argument of type `T` for a `Copy` or borrowed parameter.
pub struct Arg<T>(Operand, PhantomData<fn() -> T>);

/// An argument of type `T` for an owned (`move`) parameter.
pub struct Own<T>(How, PhantomData<fn() -> T>);

pub(super) enum How {
    As(Operand),
    Share(Place),
}

/// One argument, with the mode the table gives its parameter.
pub(super) struct Passed(How, Mode);

impl Cx<'_> {
    /// Did sema demand every hook formatting glue may call? Only then can a class's table hold
    /// that glue: lowering builds it once some function reads the slot, before it knows whether the
    /// program runs that function (`glue/slot_uses.rs`). A program where this is false formats no object: live code that does
    /// has `Construct::Format`.
    pub(super) fn format_demanded(&self) -> bool {
        use velt_common::std_hooks::hook_index::{int_push, uint_push};
        // The hooks that list `Format` (velt_common `the_integer_hooks_are_demanded_by_their_constructs`).
        let demanded = &self.hir.hooks_demanded();
        demanded.contains(int_push) && demanded.contains(uint_push)
    }
}

impl<T> Arg<T> {
    #[inline]
    fn pass(self, mode: Mode) -> Passed {
        Passed(How::As(self.0), mode)
    }
}

impl<T> Own<T> {
    #[inline]
    fn pass(self, _: Mode) -> Passed {
        Passed(self.0, Mode::Owned)
    }
}

/// A hook call with its arguments ready, of result type `R`.
#[must_use = "a hook call does nothing until it is emitted"]
pub(super) struct Call<R> {
    def: DefId,
    targs: Vec<TyId>,
    argv: Vec<Operand>,
    _r: PhantomData<fn() -> R>,
}

/// Whether `op` has the VIR type a parameter of HIR type `param` (under `targs`) is passed as:
/// its own, `Ptr` for an aggregate (passed by address). An operand whose type the projections
/// do not determine passes.
fn operand_fits(lw: &mut FnLower<'_, '_>, op: &Operand, param: TyId, targs: &[TyId]) -> bool {
    let t = lw.cx.subst(param, targs);
    let want = match lw.cx.ty(t) {
        Ty::Agg(_) => Ty::Ptr,
        vt => vt,
    };
    let got = match op {
        Operand::Const(_, t) => *t,
        Operand::Copy(pl) => {
            let mut t = lw.locals[pl.local.0 as usize].ty;
            for pr in &pl.proj {
                t = match (pr, t) {
                    (Proj::Field(n), Ty::Agg(a)) => {
                        match lw
                            .cx
                            .aggs
                            .get(a.0 as usize)
                            .and_then(|l| l.fields.get(*n as usize))
                        {
                            Some(f) => f.0,
                            None => return true,
                        }
                    }
                    (Proj::Deref(to), _) => *to,
                    (Proj::Cast(a), _) => Ty::Agg(*a),
                    _ => return true,
                };
            }
            t
        }
    };
    got == want
}

/// A hook call's result, of type `R`.
pub(super) struct Val<R>(Operand, PhantomData<fn() -> R>);

impl<R> Val<R> {
    #[inline]
    pub(super) fn op(self) -> Operand {
        self.0
    }

    /// The temporary holding the result.
    pub(super) fn place(self) -> Place {
        match self.0 {
            Operand::Copy(p) => p,
            _ => ice("a hook's result is a temporary"),
        }
    }
}

/// The prebuilt hook whose qualified name is `name` (`std/lang/hooks/module_blocks::moduleState`):
/// one map of the table's prebuilt hooks, built on the first call, not a scan of the table at
/// every string copy and drop.
fn prebuilt_named(name: &str) -> Option<&'static velt_common::std_hooks::Hook> {
    type Named = rustc_hash::FxHashMap<String, &'static velt_common::std_hooks::Hook>;
    static NAMED: std::sync::OnceLock<Named> = std::sync::OnceLock::new();
    let named = NAMED.get_or_init(|| {
        let mut named = Named::default();
        for h in velt_common::std_hooks::HOOKS.iter().filter(|h| h.prebuilt) {
            named
                .entry(format!("{}::{}", h.module(), h.item))
                .or_insert(h);
        }
        named
    });
    named.get(name).copied()
}

impl Cx<'_> {
    /// The function sema declared for prebuilt hook `hook` in place of loading its module
    /// (`velt_sema` `lazy_std/hook_stubs.rs` `declared_lowered`), if it did.
    pub(super) fn hook_declared(&self, hook: &velt_common::std_hooks::Hook) -> Option<DefId> {
        crate::lower::record::answer("hook", hook.name, |o| self.find_hook_declared(hook, o))
    }

    fn find_hook_declared(
        &self,
        hook: &velt_common::std_hooks::Hook,
        o: Overview<'_>,
    ) -> Option<DefId> {
        let hir = self.hir;
        let externs = self.hook_externs.get_or_init(|| {
            let mut externs = rustc_hash::FxHashMap::default();
            for (i, d) in hir.all_defs(o).iter().enumerate() {
                if let hir::Def::ExternFn(x) = d {
                    externs.entry(x.symbol.as_str()).or_insert(DefId(i as u32));
                    externs.entry(x.name.as_str()).or_insert(DefId(i as u32));
                }
            }
            externs
        });
        externs
            .get(velt_common::std_hooks::prebuilt::symbol(hook).as_str())
            .copied()
    }

    /// Can lowering call hook `name` (`std_hook!`): sema checked its function, or declared it as
    /// its prebuilt object's entry point ([`Cx::hook_declared`]: the executor on WebAssembly,
    /// whose modules are then not loaded)? A choice between a hook and the runtime's own entry
    /// asks this, never only whether the function was checked: a program linking the object would
    /// call the runtime's.
    pub(super) fn std_hook_callable(&self, name: &str) -> bool {
        self.std_hook_live(name).is_some()
            || prebuilt_named(name).is_some_and(|h| self.hook_declared(h).is_some())
    }
}

/// The function a hook call goes to: one instance per shape with its dictionary when the hook is
/// shared in this pass (shape/), else the instance of these type arguments. [`Call::emit_std`]
/// and [`Call::emit_fault`] always call the latter, so a hook they emit stays per type.
/// A prebuilt hook's declared function (`Call::declared`) is called as an extern.
enum Target {
    Func(FuncId, Option<StaticId>),
    Extern(ExternId),
}

impl Target {
    #[inline]
    fn of(lw: &mut FnLower<'_, '_>, def: DefId, targs: Vec<TyId>) -> Self {
        if let hir::Def::ExternFn(x) = lw.cx.hir.def(def) {
            let (symbol, ret) = (x.symbol.clone(), x.ret);
            // An aggregate (a `&string` of a prebuilt hook) by address, as `extern_call` passes it.
            let mut params: Vec<Ty> = (x.params.clone().into_iter())
                .map(|p| match lw.cx.ty(p) {
                    Ty::Agg(_) => Ty::Ptr,
                    t => t,
                })
                .collect();
            // A `string` result through the trailing out-pointer the call passes (`emit`,
            // `emit_to`): the extern's signature is scalar-only.
            let ret = match lw.cx.ty(ret) {
                Ty::Agg(_) => {
                    params.push(Ty::Ptr);
                    Ty::Unit
                }
                t => t,
            };
            return Target::Extern(lw.cx.extern_sym(&symbol, params, ret, false));
        }
        match lw.cx.shared_call(def, &targs, lw.mode) {
            Some((f, dict)) => Target::Func(f, Some(dict)),
            None => Target::Func(lw.cx.func_for_direct(def, targs, lw.mode), None),
        }
    }

    /// The call, with every argument in `argv` (an out-pointer too).
    #[inline]
    fn call(self, lw: &mut FnLower<'_, '_>, mut argv: Vec<Operand>, dest: Option<Place>) {
        match self {
            Target::Func(f, dict) => {
                if let Some(d) = dict {
                    let d = Operand::Const(Const::Static(d), Ty::Ptr);
                    lw.cx.with_dict(f, &mut argv, d);
                }
                lw.call(Callee::Func(f), argv, dest, false);
            }
            Target::Extern(e) => lw.call(Callee::Extern(e), argv, dest, false),
        }
    }
}

impl<R> Call<R> {
    /// The call of hook `name` (a fallback hook): `None` when the program doesn't load its module
    /// or sema left it unchecked; its module loaded without it is an ICE (std_defs.rs). A
    /// prebuilt hook whose module the program doesn't load is the function sema declared for it,
    /// when it did.
    #[inline]
    fn find<const N: usize>(
        lw: &mut FnLower<'_, '_>,
        name: &str,
        targs: Vec<TyId>,
        args: [Passed; N],
    ) -> Option<Self> {
        let Some(def) = lw.cx.std_hook_live(name) else {
            if lw.cx.std_hook_if_loaded(name).is_some() {
                return None;
            }
            let hook = prebuilt_named(name)?;
            lw.cx.hook_declared(hook)?;
            return Some(Self::declared(lw, hook, args));
        };
        Some(Self::with(lw, def, targs, args))
    }

    /// The call of hook `name`, which std must define.
    #[inline]
    fn must<const N: usize>(
        lw: &mut FnLower<'_, '_>,
        name: &str,
        targs: Vec<TyId>,
        args: [Passed; N],
    ) -> Self {
        let task = super::module_state::executor_task_hook(name);
        // A task or timer hook, called from its module or from the executor's object alike.
        if task.is_some() {
            lw.cx.sched_does(super::sched::USED);
        }
        let Some(def) = lw.cx.std_hook_if_loaded(name) else {
            // A prebuilt hook whose module the program doesn't load: sema declared it.
            if let Some(hook) = prebuilt_named(name) {
                return Self::declared(lw, hook, args);
            }
            match task {
                Some(item) => ice(format_args!(
                    "lowering calls the executor's `{item}` in a program sema found running \
                     nothing on it (no live async code or executor extern, velt_sema `lazy_std` \
                     `sched_hooks`)"
                )),
                None => ice(format_args!("std hook `{name}` missing")),
            }
        };
        Self::with(lw, def, targs, args)
    }

    /// The call of hook `name` (entry `index` of the table) for construct `c`: the entry must
    /// list `c` and sema must have demanded it, which a release compiler checks too (a construct
    /// missing from the table).
    #[inline]
    fn demanded<const N: usize>(
        lw: &mut FnLower<'_, '_>,
        index: usize,
        c: Construct,
        name: &str,
        targs: Vec<TyId>,
        args: [Passed; N],
    ) -> Self {
        let hook = &velt_common::std_hooks::HOOKS[index];
        assert!(
            hook.constructs.contains(&c),
            "ICE: hook {} called for a construct its table entry doesn't list (construct {})",
            hook.name,
            c.name()
        );
        assert!(
            lw.cx.hir.hooks_demanded().contains(index),
            "ICE: hook {} reached by lowering but not demanded by sema (construct {})",
            hook.name,
            c.name()
        );
        if hook.prebuilt && lw.cx.std_hook_if_loaded(name).is_none() {
            return Self::declared(lw, hook, args);
        }
        Self::must(lw, name, targs, args)
    }

    /// The call of prebuilt hook `hook` in its module's object: the function sema declared for
    /// it in place of loading its module (`velt_sema` `lazy_std/hook_stubs.rs`
    /// `declared_lowered`), which takes numbers and `bool`s by value and a `&string` as the address
    /// of the caller's value (velt_common `prebuilt.rs`), and returns numbers and `bool`s.
    fn declared<const N: usize>(
        lw: &mut FnLower<'_, '_>,
        hook: &velt_common::std_hooks::Hook,
        args: [Passed; N],
    ) -> Self {
        let Some(def) = lw.cx.hook_declared(hook) else {
            ice(format_args!(
                "the hook `{}` is neither loaded nor declared (`{}`)",
                hook.name,
                velt_common::std_hooks::prebuilt::symbol(hook)
            ))
        };
        let argv = (args.into_iter())
            .map(|Passed(how, mode)| match (how, mode) {
                (How::As(op), Mode::Value | Mode::Borrow | Mode::BorrowMut) => op,
                _ => ice("a prebuilt hook's argument neither a number nor a borrowed string"),
            })
            .collect();
        Call {
            def,
            targs: vec![],
            argv,
            _r: PhantomData,
        }
    }

    fn with<const N: usize>(
        lw: &mut FnLower<'_, '_>,
        def: DefId,
        targs: Vec<TyId>,
        args: [Passed; N],
    ) -> Self {
        let params = &lw.cx.fn_def(def).params;
        // The table and std are checked against each other by velt_sema's `std_hooks` test;
        // these checks keep a drift from building a wrong call in a release compiler too.
        assert_eq!(
            params.len(),
            N,
            "ICE: hook arity differs from its table entry"
        );
        let mut argv = Vec::with_capacity(N + 1);
        for (Passed(how, mode), p) in args.into_iter().zip(params) {
            assert!(
                matches!(
                    (mode, p.mode),
                    (Mode::Value, PassMode::Copy)
                        | (Mode::Borrow, PassMode::Borrow)
                        | (Mode::BorrowMut, PassMode::BorrowMut)
                        | (Mode::Owned, PassMode::Owned)
                ),
                "ICE: a hook's passing mode differs from its table entry (`{}`: {mode:?}, std \
                 infers {:?})",
                lw.cx.fn_def(def).name,
                p.mode
            );
            argv.push(match how {
                How::As(op) => {
                    // At a dead position (after an argument that never returns) an operand is
                    // `expr`'s placeholder and the call emits nothing (#4476).
                    debug_assert!(
                        lw.dead() || operand_fits(lw, &op, p.ty, &targs),
                        "ICE: an argument of `{}` is not of its parameter's type (the marker \
                         and the operand of a hook call disagree)",
                        lw.cx.fn_def(def).name
                    );
                    op
                }
                How::Share(place) => {
                    let t = lw.cx.subst(p.ty, &targs);
                    let v = lw.share_value(Operand::Copy(place), t);
                    match lw.cx.ty(t) {
                        vt @ Ty::Agg(_) => {
                            let tmp = lw.copy_to_temp(v, vt);
                            lw.addr(Place::local(tmp))
                        }
                        _ => v,
                    }
                }
            });
        }
        Call {
            def,
            targs,
            argv,
            _r: PhantomData,
        }
    }

    /// A prebuilt hook's declared function returns numbers alone: [`Call::emit`] and
    /// [`Call::emit_to`] call it, never the forms that take an owned result.
    fn not_declared(&self, lw: &FnLower<'_, '_>) {
        if matches!(lw.cx.hir.def(self.def), hir::Def::ExternFn(_)) {
            ice("a prebuilt hook's call emitted for an owned result");
        }
    }

    /// May the hook throw where every function's type says so (one error type for all): what its
    /// exact type said it never throws has nowhere to go here, and is uncaught.
    fn ends_by_throwing(&self, lw: &mut FnLower<'_, '_>) -> bool {
        lw.cx.hir.types().one_error.is_some()
            && matches!(lw.cx.hir.def(self.def), hir::Def::Fn(_))
            && lw.cx.call_sig(self.def, &self.targs).1.is_some()
    }

    /// The result type and its VIR form, for a call that cannot throw.
    fn ret(&self, lw: &mut FnLower<'_, '_>) -> (TyId, Ty) {
        if let hir::Def::ExternFn(x) = lw.cx.hir.def(self.def) {
            let ret = x.ret;
            return (ret, lw.cx.ty(ret));
        }
        let (ret, throws) = lw.cx.call_sig(self.def, &self.targs);
        if throws.is_some() {
            ice("a throwing hook emitted without its errors (`Call::emit_std`)");
        }
        let vt = lw.cx.ty(ret);
        (ret, vt)
    }

    /// The call, its result (if any) in a fresh temporary: an aggregate through the trailing
    /// out-pointer.
    #[inline]
    pub(super) fn emit(self, lw: &mut FnLower<'_, '_>) -> Val<R> {
        if self.ends_by_throwing(lw) {
            let ret = lw.cx.call_sig(self.def, &self.targs).0;
            let vt = lw.cx.ty(ret);
            let v = self.emit_std(lw);
            return match vt {
                Ty::Unit => Val(unit(), PhantomData),
                _ => Val(
                    Operand::Copy(Place::local(lw.copy_to_temp(v, vt))),
                    PhantomData,
                ),
            };
        }
        let (_, vt) = self.ret(lw);
        let f = Target::of(lw, self.def, self.targs);
        let mut argv = self.argv;
        let res = match vt {
            Ty::Unit => {
                f.call(lw, argv, None);
                return Val(unit(), PhantomData);
            }
            Ty::Agg(_) => {
                let out = lw.temp(vt);
                let a = lw.addr(Place::local(out));
                argv.push(a);
                f.call(lw, argv, None);
                out
            }
            _ => {
                let out = lw.temp(vt);
                f.call(lw, argv, Some(Place::local(out)));
                out
            }
        };
        Val(Operand::Copy(Place::local(res)), PhantomData)
    }

    /// The address of the hook's function, a `Ptr` (a function pointer the runtime calls); the
    /// call's arguments are left out. Not for a generic hook's shared instance, which takes a
    /// dictionary.
    pub(super) fn address(self, lw: &mut FnLower<'_, '_>) -> Operand {
        match Target::of(lw, self.def, self.targs) {
            Target::Func(f, None) => Operand::Const(Const::Func(f), Ty::Ptr),
            Target::Func(_, Some(_)) => ice("the address of a hook's shared generic instance"),
            Target::Extern(e) => Operand::Const(Const::Extern(e), Ty::Ptr),
        }
    }

    /// The call, its result written to `dest` (an aggregate through the out-pointer).
    #[inline]
    pub(super) fn emit_to(self, lw: &mut FnLower<'_, '_>, dest: Place) {
        if self.ends_by_throwing(lw) {
            let v = self.emit_std(lw);
            return lw.assign(dest, crate::vir::Rvalue::Use(v));
        }
        let (_, vt) = self.ret(lw);
        let f = Target::of(lw, self.def, self.targs);
        let mut argv = self.argv;
        match vt {
            Ty::Unit => ice("a hook without a result written to a place"),
            Ty::Agg(_) => {
                let a = lw.addr(dest);
                argv.push(a);
                f.call(lw, argv, None);
            }
            _ => f.call(lw, argv, Some(dest)),
        }
    }

    /// [`Call::emit_to`] of a hook that may run the program's own code (a proxy's trap, a getter):
    /// an error it throws is uncaught ([`Call::emit_std`]).
    pub(super) fn emit_end_to(self, lw: &mut FnLower<'_, '_>, dest: Place) {
        let throws = match lw.cx.hir.def(self.def) {
            hir::Def::Fn(_) => lw.cx.call_sig(self.def, &self.targs).1.is_some(),
            _ => false,
        };
        if !throws {
            return self.emit_to(lw, dest);
        }
        let v = self.emit_std(lw);
        lw.assign(dest, crate::vir::Rvalue::Use(v));
    }

    /// [`Call::emit_to`] for an aggregate result whose destination's address the caller has
    /// already (a builder's, which its pushes take too): no second address of it.
    #[inline]
    pub(super) fn emit_at(self, lw: &mut FnLower<'_, '_>, dest: Operand) {
        debug_assert!(
            matches!(self.ret(lw).1, Ty::Agg(_)),
            "ICE: `emit_at` of a hook whose result is no aggregate"
        );
        let f = Target::of(lw, self.def, self.targs);
        let mut argv = self.argv;
        argv.push(dest);
        f.call(lw, argv, None);
    }

    /// The call as glue calls std (`call_std_hook`): its owned result, which the caller moves
    /// on; an error it throws is uncaught.
    #[inline]
    pub(super) fn emit_std(self, lw: &mut FnLower<'_, '_>) -> Operand {
        self.not_declared(lw);
        lw.call_std_hook(self.def, self.targs, self.argv)
    }

    /// The call of a hook that throws, its error going where one of a user call goes: to this
    /// function's `catch`, or on to its caller.
    pub(super) fn emit_thrown(self, lw: &mut FnLower<'_, '_>) -> Operand {
        self.not_declared(lw);
        let (ret, throws) = lw.cx.call_sig(self.def, &self.targs);
        let f = lw.cx.func_for(self.def, self.targs);
        lw.finish_call(Callee::Func(f), self.argv, ret, throws)
    }

    /// The call of a hook that throws `ToString`'s `TypeError` (velt_common
    /// `std_hooks::text_faults`), as a user call: its owned result; the error goes where
    /// `frozen_fault` sends it.
    pub(super) fn emit_fault(self, lw: &mut FnLower<'_, '_>) -> Operand {
        lw.frozen_fault(|lw| self.emit_thrown(lw))
    }
}

/// The builders, from the table's entries (`std_hook_table!`): one per lowered function hook.
macro_rules! builders {
    // Each entry: which flags it has (lowered, fallback, constructs), then the builder if it is
    // lowered and a function.
    (@flags $name:ident $s:tt [$l:ident $f:ident $c:ident] []) => {
        builders!(@emit $l $f $c $name $s);
    };
    (@flags $name:ident $s:tt [$l:ident $f:ident $c:ident] [lowered $($r:ident)*]) => {
        builders!(@flags $name $s [yes $f $c] [$($r)*]);
    };
    (@flags $name:ident $s:tt [$l:ident $f:ident $c:ident] [fallback $($r:ident)*]) => {
        builders!(@flags $name $s [$l yes $c] [$($r)*]);
    };
    (@flags $name:ident $s:tt [$l:ident $f:ident $c:ident] [constructs $($r:ident)*]) => {
        builders!(@flags $name $s [$l $f yes] [$($r)*]);
    };
    (@flags $name:ident $s:tt [$l:ident $f:ident $c:ident] [$skip:ident $($r:ident)*]) => {
        builders!(@flags $name $s [$l $f $c] [$($r)*]);
    };
    (@emit no $f:ident $c:ident $name:ident $s:tt) => {};
    (@emit yes $f:ident $c:ident $name:ident [class]) => {};
    (@emit yes $f:ident $c:ident $name:ident [decorator]) => {};
    (@emit yes $f:ident $c:ident $name:ident [process_static]) => {};
    (@emit yes $f:ident $c:ident $name:ident [type_kind]) => {};
    // An async hook's call is built as any other's: its result is what the promise resolves to.
    (@emit yes $f:ident $c:ident $name:ident [sig(async $($sig:tt)*)]) => {
        builders!(@emit yes $f $c $name [sig($($sig)*)]);
    };
    (@emit yes $f:ident $c:ident $name:ident [sig(<$g0:ident> $($sig:tt)*)]) => {
        builders!(@sig [$f $c] $name [targs: [TyId; 1],] [targs.to_vec()] $($sig)*);
    };
    (@emit yes $f:ident $c:ident $name:ident [sig(<$g0:ident, $g1:ident> $($sig:tt)*)]) => {
        builders!(@sig [$f $c] $name [targs: [TyId; 2],] [targs.to_vec()] $($sig)*);
    };
    (@emit yes $f:ident $c:ident $name:ident [sig($($sig:tt)*)]) => {
        builders!(@sig [$f $c] $name [] [Vec::new()] $($sig)*);
    };
    (@sig $f:tt $name:ident $decl:tt $targs:tt ( $($p:tt)* ) -> $r:tt
        $(($($ra:tt)*))? $(throws $($e:tt)*)?) => {
        builders!(@params $f $name [$r $(($($ra)*))?] $targs $decl [] []
            [a0 a1 a2 a3 a4 a5 a6 a7 a8] $($p)*);
    };
    // The parameters, each named from the list and typed by its mode.
    (@params $f:tt $name:ident $ret:tt $targs:tt [$($decl:tt)*] [$($pass:tt)*] [$($tys:ty,)*]
        [$($names:ident)*]) => {
        builders!(@fn $f $name $ret $targs [$($decl)*] [$($pass)*]);
        #[doc = concat!("The arguments of [`", stringify!($name), "`](super::", stringify!($name),
            ") after its type arguments.")]
        pub mod $name {
            #[allow(unused_imports)] // What the hook's parameters need.
            use super::super::{ty, Arg, Own};
            pub type Args = ($($tys,)*);
        }
    };
    (@params $f:tt $name:ident $ret:tt $targs:tt [$($decl:tt)*] [$($pass:tt)*] [$($tys:tt)*]
        [$n:ident $($names:ident)*] & mut $t:tt $(($($a:tt)*))? $(, $($rest:tt)*)?) => {
        builders!(@params $f $name $ret $targs [$($decl)* $n: Arg<rty!($t $(($($a)*))?)>,]
            [$($pass)* $n.pass(Mode::BorrowMut),] [$($tys)* Arg<rty!($t $(($($a)*))?)>,]
            [$($names)*] $($($rest)*)?);
    };
    (@params $f:tt $name:ident $ret:tt $targs:tt [$($decl:tt)*] [$($pass:tt)*] [$($tys:tt)*]
        [$n:ident $($names:ident)*] & $t:tt $(($($a:tt)*))? $(, $($rest:tt)*)?) => {
        builders!(@params $f $name $ret $targs [$($decl)* $n: Arg<rty!($t $(($($a)*))?)>,]
            [$($pass)* $n.pass(Mode::Borrow),] [$($tys)* Arg<rty!($t $(($($a)*))?)>,]
            [$($names)*] $($($rest)*)?);
    };
    (@params $f:tt $name:ident $ret:tt $targs:tt [$($decl:tt)*] [$($pass:tt)*] [$($tys:tt)*]
        [$n:ident $($names:ident)*] move $t:tt $(($($a:tt)*))? $(, $($rest:tt)*)?) => {
        builders!(@params $f $name $ret $targs [$($decl)* $n: Own<rty!($t $(($($a)*))?)>,]
            [$($pass)* $n.pass(Mode::Owned),] [$($tys)* Own<rty!($t $(($($a)*))?)>,]
            [$($names)*] $($($rest)*)?);
    };
    (@params $f:tt $name:ident $ret:tt $targs:tt [$($decl:tt)*] [$($pass:tt)*] [$($tys:tt)*]
        [$n:ident $($names:ident)*] $t:tt $(($($a:tt)*))? $(, $($rest:tt)*)?) => {
        builders!(@params $f $name $ret $targs [$($decl)* $n: Arg<rty!($t $(($($a)*))?)>,]
            [$($pass)* $n.pass(Mode::Value),] [$($tys)* Arg<rty!($t $(($($a)*))?)>,]
            [$($names)*] $($($rest)*)?);
    };
    (@fn [yes no] $name:ident [$($ret:tt)*] [$targs:expr] [$($decl:tt)*] [$($pass:tt)*]) => {
        #[doc = concat!("A call of the fallback hook `", stringify!($name), "`, if std has it checked.")]
        #[inline]
        pub(in crate::lower) fn $name(lw: &mut FnLower<'_, '_>, $($decl)*)
            -> Option<Call<rty!($($ret)*)>> {
            Call::find(lw, velt_common::std_hook!($name), $targs, [$($pass)*])
        }
    };
    (@fn [yes yes] $name:ident [$($ret:tt)*] [$targs:expr] [$($decl:tt)*] [$($pass:tt)*]) => {
        #[doc = concat!("A call of the fallback hook `", stringify!($name), "`, if sema demanded \
            it (velt_common `hook_demand.rs`) and so std has it checked.")]
        #[inline]
        pub(in crate::lower) fn $name(lw: &mut FnLower<'_, '_>, $($decl)*)
            -> Option<Call<rty!($($ret)*)>> {
            Call::find(lw, velt_common::std_hook!($name), $targs, [$($pass)*])
        }
    };
    (@fn [no no] $name:ident [$($ret:tt)*] [$targs:expr] [$($decl:tt)*] [$($pass:tt)*]) => {
        #[doc = concat!("A call of the hook `", stringify!($name), "`.")]
        #[inline]
        pub(in crate::lower) fn $name(lw: &mut FnLower<'_, '_>, $($decl)*) -> Call<rty!($($ret)*)> {
            Call::must(lw, velt_common::std_hook!($name), $targs, [$($pass)*])
        }
    };
    (@fn [no yes] $name:ident [$($ret:tt)*] [$targs:expr] [$($decl:tt)*] [$($pass:tt)*]) => {
        #[doc = concat!("A call of the hook `", stringify!($name), "` for construct `c`, which \
            sema must have demanded (velt_common `hook_demand.rs`).")]
        #[inline]
        pub(in crate::lower) fn $name(lw: &mut FnLower<'_, '_>, c: Construct, $($decl)*)
            -> Call<rty!($($ret)*)> {
            Call::demanded(lw, velt_common::std_hooks::hook_index::$name, c,
                velt_common::std_hook!($name), $targs, [$($pass)*])
        }
    };
    ($($name:ident => $item:literal, $kind:ident $(($($sig:tt)*))? [$($flag:ident)*];)*) => {
        $(builders!(@flags $name [$kind $(($($sig)*))?] [no no no] [$($flag)*]);)*
    };
}

// Builders lowering does not call yet (hooks it reaches by name: track_caller.rs, numrep) are
// generated too, so each lowered hook has one. Next to each builder, a module of its name holds
// its argument types (`args::int_push::Args`), public for the doctest of `velt_vir::hook_args`.
#[allow(dead_code, non_snake_case, clippy::too_many_arguments)]
pub mod args {
    use super::{ty, Arg, Call, Construct, FnLower, Mode, Own, TyId};
    velt_common::std_hook_table!(builders);
}

pub(super) use args::*;
