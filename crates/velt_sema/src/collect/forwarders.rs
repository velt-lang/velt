//! Synthesized class methods that keep dispatch simple for lowering:
//! - a **forwarder** `C.m` calling interface `I`'s default `m` with `Self = C`, created when a
//!   subclass of `C` overrides the default `m` that `C` gets from `I` — so every class vtable
//!   entry is a class method;
//! - a **virtual trampoline** `C.<m>` calling `this.m(..)` through `C`'s vtable, used as the
//!   `ImplDef` entry when `m` has a vtable slot — so a subclass instance used as an interface
//!   value still runs its override;
//! - an **inherited default** `B.m` of interface `B extends A`, calling `A`'s default `m` (see
//!   [`iface_extends`](super::iface_extends)) — so every interface's defaults take exactly its
//!   own generics plus `Self`;
//! - an **iterator adapter** `X.<dyn [Symbol.iterator]>` of an `extend X` block whose
//!   `*[Symbol.iterator](): Generator<T, E>` makes `X` iterable (see
//!   [`iterable`](super::iterable)): it returns the generator as an `Iterator<T, E>` value.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, Generics, ParamSig, ThisSig, ThrowSrc};
use crate::hir::{
    self, Callee, Def, DefId, ExprKind as H, LocalDef, LocalId, PassMode, TyId, TyKind, UseMode,
};

/// What a synthesized method calls.
pub(crate) enum Target {
    /// Interface default `def` with these type args (`iface args ++ [Self]`).
    Default(DefId, Vec<TyId>),
    /// Vtable slot of the receiver's class.
    Slot(u32),
    /// Vtable slot `slot` of the receiver's class, which holds `def` or an override of it, with
    /// the first `take` parameters only: an override that takes fewer parameters than the method
    /// it overrides (`super::short_overrides`).
    SlotFirst { slot: u32, def: DefId, take: usize },
    /// Method `def` with these type args and the first `take` parameters only: a method without
    /// a vtable slot that implements an interface method taking more
    /// (`super::short_overrides`).
    First {
        def: DefId,
        targs: Vec<TyId>,
        take: usize,
    },
    /// Generator method `def` with these type args, whose generator (of type `gen`) becomes
    /// the result interface value through `Program::impls[impl_index]`.
    Generator {
        def: DefId,
        targs: Vec<TyId>,
        gen: TyId,
        impl_index: u32,
    },
    /// The function value in field `index` of the receiver (of function type `fn_ty`), called
    /// with the parameters: an object literal implementing an interface
    /// (`body/expr/iface_object.rs`). With `this = Some((ty, impl_index))` (a method using
    /// `this`, `body/expr/literal_this.rs`), the receiver goes first, as interface value `ty`
    /// through `Program::impls[impl_index]`.
    Field {
        index: u32,
        fn_ty: TyId,
        this: Option<(TyId, u32)>,
    },
    /// The generic function value in field `index` of the receiver (of generic function type
    /// `fn_ty`, `crate::generic_fns`), called with the parameters at the method's own type
    /// parameters `margs`: an object literal implementing a generic interface method
    /// (`body/expr/iface_object.rs`).
    GenericField {
        index: u32,
        fn_ty: TyId,
        margs: Vec<TyId>,
    },
    /// The function value (of type `fn_ty`, which throws nothing) getter `def` with these type
    /// args returns for the receiver, called with the parameters: a field holding a function
    /// that fills a method's slot (`synth_ifaces/upcasts.rs`).
    Getter {
        def: DefId,
        targs: Vec<TyId>,
        fn_ty: TyId,
    },
}

/// The type a synthesized method belongs to.
#[derive(Clone)]
pub(crate) struct Host {
    /// The class / struct / interface (`None`: an `extend` block's target).
    pub d: Option<DefId>,
    pub generics: Generics,
    pub span: Span,
    pub module: usize,
}

impl Host {
    /// Class / struct `d`, with its own generics.
    pub fn adt(cx: &Ctx, d: DefId) -> Host {
        let a = cx.adt(d).expect("ICE: adt");
        Host {
            d: Some(d),
            generics: a.generics.clone(),
            span: a.span,
            module: a.module,
        }
    }
}

/// A method of `host` (self type `self_ty`) with the given signature that calls `target`.
#[allow(clippy::too_many_arguments)] // the signature parts of the synthesized method
pub(crate) fn synth_method(
    cx: &mut Ctx,
    host: &Host,
    self_ty: TyId,
    name: String,
    params: Vec<ParamSig>,
    ret: TyId,
    mut_this: bool,
    target: Target,
) -> DefId {
    let (d, generics, span, module) = (host.d, host.generics.clone(), host.span, host.module);
    let this_mode = if mut_this {
        PassMode::BorrowMut
    } else {
        PassMode::Borrow
    };
    let mut info = super::fn_placeholder(name.clone(), span, span, module, FnKind::Method, None);
    info.generics = generics.clone();
    info.this = Some(ThisSig {
        ty: self_ty,
        mode: this_mode,
    });
    info.params = params.clone();
    info.ret = ret;
    info.fixed_modes = true;
    info.state = BodyState::Done;
    info.owner = d;
    info.local_kinds = std::iter::once(crate::body::LocalKind::This)
        .chain(params.iter().map(|_| crate::body::LocalKind::Param))
        .collect();
    let def = cx.alloc_def(span, DefInfo::Fn(Box::new(info)));
    let mut wrap = None;
    let mut this_arg = None;
    let mut recv = None;
    let mut take = params.len();
    let callee = match target {
        Target::SlotFirst {
            slot,
            def: m,
            take: n,
        } => {
            cx.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Call(m, vec![], span)];
            take = n;
            Callee::Virtual { slot }
        }
        Target::First {
            def: m,
            targs,
            take: n,
        } => {
            cx.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Call(m, targs.clone(), span)];
            take = n;
            Callee::Def(m, targs)
        }
        Target::Default(dd, targs) => {
            cx.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Call(dd, targs.clone(), span)];
            Callee::Def(dd, targs)
        }
        Target::Slot(slot) => {
            // Vtable entries share one error type (a dispatch group), which has no type params.
            let entry = d
                .and_then(|d| cx.vtable_of(d))
                .and_then(|v| v.get(slot as usize).copied());
            if let Some(m) = entry {
                cx.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Call(m, vec![], span)];
            }
            Callee::Virtual { slot }
        }
        // Creating a generator throws nothing (its errors come out of `next()`).
        Target::Generator {
            def: g,
            targs,
            gen,
            impl_index,
        } => {
            wrap = Some((gen, impl_index));
            Callee::Def(g, targs)
        }
        Target::Field { index, fn_ty, this } => {
            this_arg = this;
            if let TyKind::FnPtr { throws, .. } = cx.ty.kind(fn_ty) {
                if *throws != cx.ty.never {
                    cx.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Direct(*throws, span)];
                }
            }
            let this = hir::Expr {
                kind: H::Local(LocalId(0), UseMode::Borrow),
                ty: self_ty,
                span,
            };
            Callee::Indirect(Box::new(hir::Expr {
                kind: H::Field {
                    base: Box::new(this),
                    index,
                    mode: UseMode::Borrow,
                },
                ty: fn_ty,
                span,
            }))
        }
        Target::GenericField {
            index,
            fn_ty,
            margs,
        } => {
            let this = hir::Expr {
                kind: H::Local(LocalId(0), UseMode::Borrow),
                ty: self_ty,
                span,
            };
            if let TyKind::Dyn(iface, gargs) = cx.ty.kind(fn_ty).clone() {
                let mut args = gargs;
                args.push(fn_ty);
                args.extend(margs.iter().copied());
                cx.fn_info_mut(def).throw_srcs = vec![ThrowSrc::Slot {
                    iface,
                    slot: 0,
                    args,
                    span,
                }];
                let call = (iface, crate::generic_fns::CALL.to_string());
                cx.generic_called.on.insert(call);
            }
            recv = Some(hir::Expr {
                kind: H::Field {
                    base: Box::new(this),
                    index,
                    mode: UseMode::Borrow,
                },
                ty: fn_ty,
                span,
            });
            Callee::Dyn {
                slot: 0,
                method_type_args: margs,
            }
        }
        Target::Getter {
            def: g,
            targs,
            fn_ty,
        } => {
            let this = hir::Expr {
                kind: H::Local(LocalId(0), UseMode::Borrow),
                ty: self_ty,
                span,
            };
            Callee::Indirect(Box::new(hir::Expr {
                kind: H::Call {
                    callee: Callee::Def(g, targs),
                    args: vec![this],
                },
                ty: fn_ty,
                span,
            }))
        }
    };
    let call = (callee, wrap, this_arg, recv);
    let body = forward_body(cx, self_ty, this_mode, (&params, take), ret, call, span);
    let fndef = hir::FnDef {
        name,
        generics: generics.len() as u32,
        params: std::iter::once(hir::Param {
            local: LocalId(0),
            ty: self_ty,
            mode: this_mode,
        })
        .chain(params.iter().enumerate().map(|(i, p)| hir::Param {
            local: LocalId(i as u32 + 1),
            ty: p.ty,
            mode: p.mode,
        }))
        .collect(),
        ret,
        is_async: false,
        is_generator: false,
        self_ty: Some(self_ty),
        captures: vec![],
        shares_captures: false,
        calls_share: false,
        let_go: vec![],
        body,
        throws: None,
        span,
    };
    cx.defs[def.0 as usize] = Some(Def::Fn(fndef));
    def
}

/// Give synthesized method `def` the result type `ret`: it was made before the result of the
/// method it forwards to was inferred (`RetWant::Given`).
pub(crate) fn set_result(cx: &mut Ctx, def: DefId, ret: TyId) {
    let unit = cx.ty.unit;
    cx.fn_info_mut(def).ret = ret;
    let Some(Def::Fn(f)) = &mut cx.defs[def.0 as usize] else {
        return;
    };
    f.ret = ret;
    for s in &mut f.body.block.stmts {
        let kind = std::mem::replace(&mut s.kind, hir::StmtKind::Return(None));
        s.kind = match kind {
            hir::StmtKind::Return(Some(mut call)) | hir::StmtKind::Expr(mut call) => {
                call.ty = ret;
                match ret == unit {
                    true => hir::StmtKind::Expr(call),
                    false => hir::StmtKind::Return(Some(call)),
                }
            }
            other => other,
        };
    }
}

/// A type and an implementation index (`Program::impls`): the interface value a call result
/// becomes, or the receiver passed as one.
type AsDyn = Option<(TyId, u32)>;

/// `return callee(this, p1, .., pn);` with the first `take` of `params` (with
/// `wrap = Some((ty, impl))`, the call has type `ty`
/// and its result becomes an interface value through `impl`). An indirect call passes no
/// receiver, unless `this_arg` says how to pass it (`Target::Field`); `recv` is the receiver
/// of a call through a field (`Target::GenericField`).
fn forward_body(
    cx: &mut Ctx,
    self_ty: TyId,
    this_mode: PassMode,
    (params, take): (&[ParamSig], usize),
    ret: TyId,
    (callee, wrap, this_arg, recv): (Callee, AsDyn, AsDyn, Option<hir::Expr>),
    span: Span,
) -> hir::Body {
    let local = |name: &str, ty| LocalDef {
        name: name.to_string(),
        ty,
        mutable: false,
        boxed: false,
        weak: false,
        cursor: false,
        span,
    };
    let mut locals = vec![local("this", self_ty)];
    let this_use = if this_mode == PassMode::BorrowMut {
        UseMode::BorrowMut
    } else {
        UseMode::Borrow
    };
    let mut args = vec![];
    let this = hir::Expr {
        kind: H::Local(LocalId(0), this_use),
        ty: self_ty,
        span,
    };
    match (&callee, this_arg) {
        // The receiver of a call through a field (`Target::GenericField`).
        _ if recv.is_some() => args.extend(recv),
        (Callee::Indirect(_), None) => {}
        (Callee::Indirect(_), Some((ty, impl_index))) => args.push(hir::Expr {
            kind: H::ToDyn {
                expr: Box::new(this),
                impl_index,
            },
            ty,
            span,
        }),
        _ => args.push(this),
    }
    for (i, p) in params.iter().enumerate() {
        locals.push(local(&p.name, p.ty));
        if i >= take {
            continue;
        }
        let mode = if cx.is_copy(p.ty) {
            UseMode::Copy
        } else {
            UseMode::Borrow
        };
        args.push(crate::body::never_params::forwarded(
            cx,
            hir::Expr {
                kind: H::Local(LocalId(i as u32 + 1), mode),
                ty: p.ty,
                span,
            },
        ));
    }
    let mut call = hir::Expr {
        kind: H::Call { callee, args },
        ty: wrap.map_or(ret, |(t, _)| t),
        span,
    };
    if let Some((_, impl_index)) = wrap {
        call = hir::Expr {
            kind: H::ToDyn {
                expr: Box::new(call),
                impl_index,
            },
            ty: ret,
            span,
        };
    }
    let kind = if ret == cx.ty.unit {
        hir::StmtKind::Expr(call)
    } else {
        hir::StmtKind::Return(Some(call))
    };
    hir::Body {
        locals,
        block: hir::Block {
            stmts: vec![hir::Stmt { kind, span }],
            value: None,
            span,
        },
    }
}

/// Synthesized method `def` returning `ret`, a promise rejecting with `err` (`never`: it does
/// not reject), what the function value it calls returns: made an async method returning what it awaits, so its promise rejects
/// with what its dispatch group's members throw, as an async method's does (throws/groups.rs
/// `Group::promise`), which may be more than `err`.
pub(crate) fn await_forwarded(cx: &mut Ctx, def: DefId, ret: TyId, err: TyId, span: Span) {
    let Some(v) = cx.ty.promise_payload(ret) else {
        return;
    };
    let never = cx.ty.never;
    let mut params = cx.fn_info(def).params.clone();
    super::sigs::owned_async_params(cx, &mut params);
    let info = cx.fn_info_mut(def);
    info.is_async = true;
    if let Some(this) = &mut info.this {
        this.mode = PassMode::Owned;
    }
    info.params.clone_from(&params);
    info.throw_srcs = match err == never {
        true => vec![],
        false => vec![ThrowSrc::Direct(err, span)],
    };
    let Some(Def::Fn(f)) = &mut cx.defs[def.0 as usize] else {
        return;
    };
    f.is_async = true;
    f.ret = v;
    for (p, sig) in f
        .params
        .iter_mut()
        .zip(std::iter::once(None).chain(params.iter().map(Some)))
    {
        p.mode = sig.map_or(PassMode::Owned, |s| s.mode);
    }
    await_returned(&mut f.body.block.stmts, v, Some(ret));
}

/// The returns among `stmts` give what the promise they returned gives, a `v`: the promise is a
/// `ret`, or of its call's own type (a base class's method called first,
/// `method_fields::base_call`).
fn await_returned(stmts: &mut [hir::Stmt], v: TyId, ret: Option<TyId>) {
    for s in stmts {
        match &mut s.kind {
            hir::StmtKind::Return(Some(e)) => {
                let span = e.span;
                let null = hir::Expr {
                    kind: H::Lit(hir::Lit::Null),
                    ty: v,
                    span,
                };
                let call = std::mem::replace(e, null);
                let ty = ret.unwrap_or(call.ty);
                *e = hir::Expr {
                    kind: H::Await(Box::new(hir::Expr { ty, ..call })),
                    ty: v,
                    span,
                };
            }
            hir::StmtKind::Expr(hir::Expr {
                kind: H::If { then, .. },
                ..
            }) => {
                if let H::Block(b) = &mut then.kind {
                    await_returned(&mut b.stmts, v, None);
                }
            }
            _ => {}
        }
    }
}

/// Is `def` a synthesized method that returns the promise a method gives, called by another
/// entry only (`short_overrides::forwarding`)? What it throws rejects that promise.
pub(crate) fn forwards_promise(cx: &Ctx, def: DefId) -> bool {
    let Some(f) = cx.try_fn(def) else {
        return false;
    };
    let entry = !f.is_async && !f.source.is_some() && f.this.is_some();
    entry
        && matches!(f.throw_srcs[..], [ThrowSrc::Call(..)])
        && cx.ty.promise_payload(f.ret).is_some()
        && forwarded(cx, def).is_some_and(|e| matches!(e.kind, H::Call { .. }))
}

/// What synthesized method `def` returns the result of: its call, also where it was converted
/// before.
fn forwarded<'c>(cx: &'c Ctx, def: DefId) -> Option<&'c hir::Expr> {
    let Some(Def::Fn(f)) = &cx.defs[def.0 as usize] else {
        return None;
    };
    let hir::StmtKind::Return(Some(e)) = &f.body.block.stmts.last()?.kind else {
        return None;
    };
    match &e.kind {
        H::Call {
            callee: Callee::Intrinsic(hir::Intrinsic::PromiseWiden),
            args,
        } => args.first(),
        _ => Some(e),
    }
}

/// Synthesized method `def`, in a dispatch group whose promises reject with `group`: what it calls
/// is in a group of its own (the overrides of a class's method, where `def` is the class's entry
/// for an interface), whose promises may reject with less. `def` returns the promise as one of its
/// own group's (`Intrinsic::PromiseWiden`), the type its callers read (throws/groups.rs
/// `Group::promise`).
pub(crate) fn widen_forwarded(cx: &mut Ctx, def: DefId, group: Option<TyId>) {
    let info = cx.fn_info(def);
    let (ret, target) = match info.throw_srcs[..] {
        [ThrowSrc::Call(m, ..)] if !info.source.is_some() => (info.ret, m),
        _ => return,
    };
    let Some(v) = cx.ty.promise_payload(ret) else {
        return;
    };
    // The value of the promise called for may be narrower (`covariant::Conv::Promise`).
    let called = forwarded(cx, def).and_then(|e| cx.ty.promise_payload(e.ty));
    // A synchronous method's promise also rejects with what its own result type holds. The
    // entry's holds that of the method it stands for.
    let never = cx.ty.never;
    let given = cx.fn_info(target).ret;
    let e = cx.ty.promise_error(given);
    let given = match e.is_some_and(|e| !cx.mentions_params(e)) {
        true => given,
        false => ret,
    };
    let written = cx.ty.promise_error(given).filter(|e| *e != never);
    let own = cx.fn_throws(target);
    let own = cx.join_errors(own, written);
    let mut promise = |v: TyId, e: Option<TyId>| {
        let e = cx.canon_error(e.filter(|e| *e != never));
        cx.ty.promise_rejecting(v, e.unwrap_or(never))
    };
    let (from, to) = (promise(called.unwrap_or(v), own), promise(v, group));
    if from == to {
        return;
    }
    let Some(Def::Fn(f)) = &mut cx.defs[def.0 as usize] else {
        return;
    };
    for s in &mut f.body.block.stmts {
        let hir::StmtKind::Return(Some(e)) = &mut s.kind else {
            continue;
        };
        // Finished before, with the errors known then (`units::raised`).
        let call = match std::mem::replace(&mut e.kind, H::Lit(hir::Lit::Null)) {
            H::Call {
                callee: Callee::Intrinsic(hir::Intrinsic::PromiseWiden),
                mut args,
            } => args.remove(0).kind,
            kind => kind,
        };
        let call = hir::Expr {
            kind: call,
            ty: from,
            span: e.span,
        };
        e.kind = H::Call {
            callee: Callee::Intrinsic(hir::Intrinsic::PromiseWiden),
            args: vec![call],
        };
        e.ty = to;
        f.ret = to;
    }
}
