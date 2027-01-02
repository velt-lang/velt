//! The methods of an interface adapter (`iface_adapt`): one per slot of the interface, each
//! calling the same slot of the wrapped value with its arguments and result converted, and the
//! setter slots added once a field of the interface is written through (`iface_writes`).

use velt_common::Span;
use velt_syntax::ast;

use super::callback::synth;
use super::iface_adapt::{container, is_dynamic_arg, value_ok, Container, Mode, SlotSig};
use crate::body::{FnCx, Frame, LocalKind, Want};
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, Generics, ParamSig, ThisSig, ThrowSrc};
use crate::hir::{self, Callee, Def, DefId, ExprKind as H, PassMode, TyId, TyKind, UseMode};
use crate::resolve::TyEnv;

/// What an adapter's methods are made from.
#[derive(Clone, Debug)]
pub(crate) struct AdapterParts {
    pub def: DefId,
    pub self_ty: TyId,
    pub inner: TyId,
    pub iface: DefId,
    pub iname: String,
    pub from: Vec<TyId>,
    pub to: Vec<TyId>,
    /// The adapter's type parameters (`T0..`), which `from` is over (`iface_adapt_dynamic`).
    pub generics: u32,
    pub module: usize,
    pub span: Span,
}

impl AdapterParts {
    /// The names of the adapter's type parameters.
    fn param_names(&self) -> Vec<String> {
        (0..self.generics).map(|i| format!("T{i}")).collect()
    }
}

/// The entry of a generic method's slot `s` (with `own` type parameters of its own) in an
/// adapter whose parameters or result don't convert there ([`forwards`]): a method generic over
/// the adapter's and its own type parameters, which stops the program if ever reached. A program
/// that calls such a method is refused (`generic_override_sites::check_adapters`).
pub(super) fn adapter_stub(cx: &mut Ctx, p: &AdapterParts, s: &SlotSig, own: u32) -> DefId {
    let span = p.span;
    let name = format!("{} adapter.{}", p.iname, s.name);
    let mut info =
        crate::collect::fn_placeholder(name.clone(), span, span, p.module, FnKind::Method, None);
    let mut generics = Generics::default();
    for n in p.param_names() {
        generics.push(&n);
    }
    for k in 0..own {
        generics.push(&format!("M{k}"));
    }
    let n = generics.len() as u32;
    info.generics = generics;
    info.this = Some(ThisSig {
        ty: p.self_ty,
        mode: PassMode::Borrow,
    });
    let unit = cx.ty.unit;
    info.ret = unit;
    info.fixed_modes = true;
    info.state = BodyState::Done;
    info.owner = Some(p.def);
    info.local_kinds = vec![crate::body::LocalKind::This];
    let def = cx.alloc_def(span, DefInfo::Fn(Box::new(info)));
    let never = cx.ty.never;
    let msg = hir::Expr {
        kind: H::Lit(hir::Lit::Str(format!(
            "internal: the generic method `{}` called through an interface adapter",
            s.name
        ))),
        ty: cx.ty.str_,
        span,
    };
    let stop = hir::Expr {
        kind: H::Call {
            callee: Callee::Intrinsic(hir::Intrinsic::Panic),
            args: vec![msg],
        },
        ty: never,
        span,
    };
    cx.defs[def.0 as usize] = Some(hir::Def::Fn(hir::FnDef {
        name,
        generics: n,
        params: vec![hir::Param {
            local: hir::LocalId(0),
            ty: p.self_ty,
            mode: PassMode::Borrow,
        }],
        ret: unit,
        is_async: false,
        is_generator: false,
        self_ty: Some(p.self_ty),
        captures: vec![],
        shares_captures: false,
        let_go: vec![],
        body: hir::Body {
            locals: vec![hir::LocalDef {
                name: "this".into(),
                ty: p.self_ty,
                mutable: false,
                boxed: false,
                weak: false,
                cursor: false,
                span,
            }],
            block: hir::Block {
                stmts: vec![hir::Stmt {
                    kind: hir::StmtKind::Expr(stop),
                    span,
                }],
                value: None,
                span,
            },
        },
        throws: None,
        span,
    }));
    def
}

/// The type arguments a slot's signature is read at, of the value the adapter wraps and of the
/// adapter: the interface's, the implementor and the method's own type parameters, which follow
/// the adapter's own (hir_encodings.md "Generic methods").
fn slot_args(cx: &mut Ctx, p: &AdapterParts, own: u32) -> (Vec<TyId>, Vec<TyId>, Vec<TyId>) {
    let mine: Vec<TyId> = (0..own).map(|k| cx.ty.param(p.generics + k)).collect();
    let (mut from, mut to) = (p.from.clone(), p.to.clone());
    from.push(p.inner);
    to.push(p.self_ty);
    from.extend(&mine);
    to.extend(&mine);
    (from, to, mine)
}

/// Can the adapter `p` pass a call of the generic method's slot `s` on, with the call's type
/// arguments: do its parameters and result convert at any of them?
pub(super) fn forwards(cx: &mut Ctx, p: &AdapterParts, s: &SlotSig) -> bool {
    let (from, to, _) = slot_args(cx, p, s.own);
    let mut m = Mode {
        generic: p.generics > 0,
        own_params: true,
        ..Mode::default()
    };
    let (rf, rt) = (cx.subst(s.ret, &from), cx.subst(s.ret, &to));
    value_ok(cx, rf, rt, false, &mut m)
        && s.params.iter().all(|q| {
            let (pf, pt) = (cx.subst(q.ty, &from), cx.subst(q.ty, &to));
            value_ok(cx, pt, pf, true, &mut m)
        })
}

/// The method of the adapter for slot `slot` (signature `s`): calls the slot on the wrapped
/// value, converting the arguments and the result. A `setter` slot takes `this` mutably and its
/// value by move, as the setters of `iface_writes` do. A generic method's ([`forwards`]) takes
/// the call's type arguments and passes them on.
pub(super) fn adapter_method(
    cx: &mut Ctx,
    p: &AdapterParts,
    slot: u32,
    s: &SlotSig,
    setter: bool,
) -> DefId {
    let span = p.span;
    let (this_mode, this_use) = match setter {
        true => (PassMode::BorrowMut, UseMode::BorrowMut),
        false => (PassMode::Borrow, UseMode::Borrow),
    };
    let (fargs, targs, method_type_args) = slot_args(cx, p, s.own);
    let params: Vec<(ParamSig, TyId)> = s
        .params
        .iter()
        .map(|q| {
            let ty = cx.subst(q.ty, &targs);
            let mode = match (cx.is_copy(ty), setter) {
                (true, _) => PassMode::Copy,
                (false, true) => PassMode::Owned,
                (false, false) => PassMode::Borrow,
            };
            let from = cx.subst(q.ty, &fargs);
            (
                ParamSig {
                    ty,
                    mode,
                    ..q.clone()
                },
                from,
            )
        })
        .collect();
    let ret = cx.subst(s.ret, &targs);
    let ret_from = cx.subst(s.ret, &fargs);
    // The adapter can be the only caller of the wrapped method at these arguments.
    // For `number | U` at `U = string`, lowering would then use the template's number
    // tag first, unless some other module happened to spell the concrete union. Give
    // it that union in the checker's order. The two kinds cannot overlap.
    if s.own > 0 && ret != ret_from {
        if let Some([a, b]) = cx.union_members(ret_from).as_deref() {
            if *a == cx.ty.f64 && method_type_args.contains(b) {
                cx.union_of(&[cx.ty.f64, cx.ty.str_], false, Span::DUMMY);
            }
        }
    }
    // A field getter or method giving an array of interface values as a new array
    // (`adapt_array`).
    let array = cx.ty.opt_payload(ret).unwrap_or(ret);
    let copied = match *cx.ty.kind(array) {
        TyKind::Array(e) => matches!(cx.ty.kind(e), TyKind::Dyn(..)) && !is_dynamic_arg(cx, e),
        _ => false,
    };
    if !setter && ret != ret_from && copied {
        cx.note_adapted_array(p.iface, slot, span);
    }
    let name = format!("{} adapter.{}", p.iname, s.name);
    let mut info =
        crate::collect::fn_placeholder(name.clone(), span, span, p.module, FnKind::Method, None);
    let mut names = p.param_names();
    names.extend((0..s.own).map(|k| format!("M{k}")));
    let mut generics = Generics::default();
    for n in &names {
        generics.push(n);
    }
    info.generics = generics;
    info.this = Some(ThisSig {
        ty: p.self_ty,
        mode: this_mode,
    });
    info.params = params.iter().map(|(q, _)| q.clone()).collect();
    info.ret = ret;
    info.fixed_modes = true;
    info.state = BodyState::Done;
    info.owner = Some(p.def);
    let def = cx.alloc_def(span, DefInfo::Fn(Box::new(info)));
    let env = TyEnv::new(p.module, &names);
    let mut g = FnCx::new(cx, p.module, env, Frame::new(FnKind::Method, Some(ret)));
    g.adapting = true;
    g.fn_name = name.clone();
    g.owner = Some(p.def);
    g.body_def = Some(def);
    g.cx.checking.push(def);
    let this = g.new_local("this", p.self_ty, false, span, LocalKind::This);
    let mut args = vec![hir::Expr {
        kind: H::Field {
            base: Box::new(g.mk(H::Local(this, this_use), p.self_ty, span)),
            index: 0,
            mode: this_use,
        },
        ty: p.inner,
        span,
    }];
    let mut hir_params = vec![hir::Param {
        local: this,
        ty: p.self_ty,
        mode: this_mode,
    }];
    // A container argument is passed as a copy holding its elements boxed, and the copy is
    // written back when the call returns (`Container`).
    let mut stmts = vec![];
    let mut write_back = vec![];
    for (k, ((q, from), orig)) in params.iter().zip(&s.params).enumerate() {
        let l = g.new_local(&q.name, q.ty, false, span, LocalKind::Param);
        hir_params.push(hir::Param {
            local: l,
            ty: q.ty,
            mode: q.mode,
        });
        let boxed = match container(g.cx, *from) {
            Some(c) if !setter && g.cx.dynamic(q.ty).is_some() => Some(c),
            _ => None,
        };
        if let Some(c) = boxed {
            let (copy_in, copy_out) = c.helpers();
            let (pname, cname) = (format!("#param{k}"), format!("#copy{k}"));
            if let Some(scope) = g.f.scopes.last_mut() {
                scope.names.insert(pname.clone(), l);
            }
            let ident = |n: &str| {
                synth(
                    ast::ExprKind::Ident(ast::Ident {
                        name: n.to_string(),
                        span,
                    }),
                    span,
                )
            };
            let call_of = |f: &str, args: Vec<ast::Expr>| {
                synth(
                    ast::ExprKind::Call {
                        callee: Box::new(ident(f)),
                        type_args: vec![],
                        args,
                        optional: false,
                    },
                    span,
                )
            };
            // The helpers for `Set` are in its own module (std/collections/set.velt), which
            // the module converting the value need not import: their calls are checked as
            // if written there.
            let helpers_module = match g.cx.ty.kind(*from) {
                TyKind::Adt(d, _) if c == Container::Set => {
                    g.cx.adt(*d).map_or(g.module, |a| a.module)
                }
                _ => g.module,
            };
            let own_module = std::mem::replace(&mut g.module, helpers_module);
            let init = g.expr(
                &call_of(copy_in, vec![ident(&pname)]),
                Some(*from),
                Want::Move,
            );
            g.module = own_module;
            let ci = ast::Ident {
                name: cname.clone(),
                span,
            };
            let copy = g.declare_local(&ci, *from, LocalKind::Const);
            stmts.push(hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: copy,
                    init: Some(init),
                },
                span,
            });
            let read = g.mk(H::Local(copy, UseMode::Borrow), *from, span);
            args.push(if orig.mode == PassMode::Borrow {
                read
            } else {
                g.intrinsic(hir::Intrinsic::Share, vec![read], *from, span)
            });
            write_back.push((
                helpers_module,
                call_of(copy_out, vec![ident(&pname), ident(&cname)]),
            ));
            // The helpers read and write through `any` (`Program::dyn_members`).
            g.cx.note_dyn_members(g.body_def);
            continue;
        }
        let mode = g.use_mode(q.ty, if setter { Want::Move } else { Want::Borrow });
        let read = g.mk(H::Local(l, mode), q.ty, span);
        args.push(g.adapt_value(read, *from));
    }
    let src = ThrowSrc::Slot {
        iface: p.iface,
        slot,
        args: fargs,
        span,
    };
    // A promise slot's result converted to a promise of another type (`adapt_promise`): the
    // call's promise rejects with what the slot's implementations reject with, as a call
    // through the interface is typed (`slot_result`), and so does the converted one. The
    // conversion is a `then`, whose own promise is laid out by that error type; typed as the
    // signature writes it (`Promise<T>`), it would be made for a promise that never rejects.
    let (mut call_ty, mut want) = (ret_from, ret);
    if !promise_slot(g.cx, p.iface, slot) {
        g.throw_src(src);
    } else if ret != ret_from {
        call_ty = g.slot_result(p.iface, slot, src, ret_from, span);
        let e = g.cx.ty.promise_error(call_ty);
        if let (Some(e), Some(b)) = (e, g.cx.ty.promise_payload(ret)) {
            want = g.cx.ty.promise_rejecting(b, e);
        }
    }
    let call = g.mk(
        H::Call {
            callee: Callee::Dyn {
                slot,
                method_type_args: method_type_args.into(),
            },
            args,
        },
        call_ty,
        span,
    );
    let mut value = g.adapt_value(call, want);
    // The slot's own result type: its error type is the dispatch group's, not the type's. A call that
    // gives a `never` stays one: it is made as what it calls is, and gives nothing (#8668).
    if value.ty != g.cx.ty.never {
        value.ty = ret;
    }
    let unit = g.cx.ty.unit;
    let stmt = |kind| hir::Stmt { kind, span };
    let result = if ret == unit {
        stmts.push(stmt(hir::StmtKind::Expr(value)));
        None
    } else if write_back.is_empty() {
        Some(value)
    } else {
        // The result is kept while the copies are written back.
        let r = g.new_local("#result", ret, false, span, LocalKind::Temp);
        stmts.push(stmt(hir::StmtKind::Let {
            local: r,
            init: Some(value),
        }));
        let mode = g.use_mode(ret, Want::Move);
        Some(g.mk(H::Local(r, mode), ret, span))
    };
    for (module, w) in &write_back {
        let own_module = std::mem::replace(&mut g.module, *module);
        let h = g.expr(w, Some(unit), Want::Move);
        g.module = own_module;
        stmts.push(stmt(hir::StmtKind::Expr(h)));
    }
    if let Some(v) = result {
        stmts.push(stmt(hir::StmtKind::Return(Some(v))));
    }
    g.cx.checking.pop();
    let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Method, None));
    drop(g);
    let fndef = hir::FnDef {
        name,
        generics: p.generics + s.own,
        params: hir_params,
        ret,
        is_async: false,
        is_generator: false,
        self_ty: Some(p.self_ty),
        captures: vec![],
        shares_captures: false,
        let_go: vec![],
        body: hir::Body {
            locals: frame.locals,
            block: hir::Block {
                stmts,
                value: None,
                span,
            },
        },
        throws: None,
        span,
    };
    cx.defs[def.0 as usize] = Some(Def::Fn(fndef));
    let info = cx.fn_info_mut(def);
    info.local_kinds = frame.kinds;
    info.throw_srcs = frame.uncaught;
    def
}

/// Is slot `slot` of `iface` one whose implementations reject a promise instead of throwing
/// (`throws/groups.rs`)?
fn promise_slot(cx: &mut Ctx, iface: DefId, slot: u32) -> bool {
    let groups = cx.throw_groups();
    groups
        .slot_group(iface, slot)
        .is_some_and(|g| groups.list[g].promise)
}

/// The setter slot of method `j` written as a property (`crate::iface_method_writes`) of an
/// adapter: it writes the wrapped value's, the function converted as an argument would be.
/// `None` when the function can't convert.
pub(crate) fn adapter_method_setter(cx: &mut Ctx, p: &AdapterParts, j: usize) -> Option<DefId> {
    let m = cx.iface(p.iface)?.methods.get(j)?.clone();
    let slot = cx.method_setter_slot(p.iface, j)?;
    let throws = m.throws.and_then(|t| t.ty).unwrap_or(cx.ty.never);
    let params: Vec<TyId> = m.params.iter().map(|q| q.ty).collect();
    let fty = cx.ty.intern(TyKind::FnPtr {
        params,
        ret: m.ret,
        throws,
        rest: false,
    });
    let mut targs = p.to.clone();
    targs.push(p.self_ty);
    let mut fargs = p.from.clone();
    fargs.push(p.inner);
    let (to, from) = (cx.subst(fty, &targs), cx.subst(fty, &fargs));
    let mut mode = Mode {
        generic: p.generics > 0,
        ..Mode::default()
    };
    if !cx.ty.has_error(to) && !value_ok(cx, to, from, false, &mut mode) {
        return None;
    }
    let sig = SlotSig {
        name: format!("<set {}()>", m.name),
        params: vec![ParamSig {
            name: "v".into(),
            span: p.span,
            ty: fty,
            mode: PassMode::Owned,
            default: None,
        }],
        ret: cx.ty.unit,
        throws: None,
        own: 0,
    };
    Some(adapter_method(cx, p, slot, &sig, true))
}

/// The setter slot of field `field` for the adapter `p` (`iface_writes`, a field written through
/// the interface): writes the value, converted to the wrapped value's own field type, through
/// the wrapped value's setter. `None` when the value does not convert back (a field of an
/// interface type at `unknown`, #924).
pub(crate) fn adapter_setter(cx: &mut Ctx, p: &AdapterParts, field: usize) -> Option<DefId> {
    let info = cx.iface(p.iface)?;
    let f = info.fields.get(field)?.clone();
    let slot = cx.setter_slot(p.iface, field)?;
    let mut targs = p.to.clone();
    targs.push(p.self_ty);
    let mut fargs = p.from.clone();
    fargs.push(p.inner);
    let (to, from) = (cx.subst(f.ty, &targs), cx.subst(f.ty, &fargs));
    let mut m = Mode {
        generic: p.generics > 0,
        ..Mode::default()
    };
    if !cx.ty.has_error(to) && !value_ok(cx, to, from, false, &mut m) {
        return None;
    }
    let sig = SlotSig {
        name: format!("<set {}>", f.name),
        params: vec![ParamSig {
            name: "v".into(),
            span: p.span,
            ty: f.ty,
            mode: PassMode::Owned,
            default: None,
        }],
        ret: cx.ty.unit,
        throws: None,
        own: 0,
    };
    Some(adapter_method(cx, p, slot, &sig, true))
}

/// Are `from` and `to` object types with the same fields in order, each of the same type or
/// converting inside an adapter ([`value_ok`])?
pub(super) fn fields_ok(cx: &mut Ctx, from: TyId, to: TyId, m: &mut Mode) -> bool {
    if !(cx.is_object_type(from) && cx.is_object_type(to)) {
        return false;
    }
    let (fa, fb) = (cx.public_fields(from), cx.public_fields(to));
    fa.len() == fb.len()
        && fa.iter().zip(&fb).all(|(a, b)| {
            a.name == b.name
                && a.optional == b.optional
                && (a.ty == b.ty || value_ok(cx, a.ty, b.ty, false, m))
        })
}

/// Is slot `s` one whose type could not be resolved, in the interface (a generic function type)
/// or at these type arguments (`keyof any` in a mapped type)? Its error was reported where the
/// type is written: refusing the conversion too would add an error at every conversion site
/// for the same cause. A slot mentioning the implementor's own type parameter (`own`) is
/// decided as usual.
pub(super) fn unresolved_slot(
    cx: &mut Ctx,
    s: &SlotSig,
    own: u32,
    fa: &[TyId],
    ta: &[TyId],
) -> bool {
    let tys: Vec<TyId> = s
        .params
        .iter()
        .map(|p| p.ty)
        .chain(std::iter::once(s.ret))
        .collect();
    let mut mentions_own = false;
    for &t in &tys {
        cx.ty.visit(t, &mut |k| {
            mentions_own |= matches!(k, TyKind::Param(p) if *p == own)
        });
    }
    if mentions_own {
        return false;
    }
    tys.iter().any(|&t| {
        let (f, g) = (cx.subst(t, fa), cx.subst(t, ta));
        cx.ty.has_error(f) || cx.ty.has_error(g)
    })
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    AdapterParts {
        def, self_ty, inner, iface, iname, from, to, generics, module, span,
    }
}
