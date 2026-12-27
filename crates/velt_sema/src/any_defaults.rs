//! The defaults of a method called through `any` (#4069). A default that needs nothing from the
//! call (`toString(r: number = 10)`) is filled in by each typed call that leaves its argument
//! out or passes `undefined` (`body::defaults`, `args::check_call`). A call through `any`
//! (`c.toString()`, and `String(c)`, a template or `c + 1`, which call `toString` / `valueOf`
//! by name, and `JSON.stringify`'s `toJSON`) goes through the method's entry in the `any` table
//! with the missing argument as `undefined`, which a `number` parameter can't take.
//!
//! So the table's entry for such a method is a [`default_entry`]: a method of the class whose
//! defaulted parameters are `T | undefined`, which calls the method with each default where its
//! argument is `undefined` (`p === undefined ? default : p`), as the typed call would. A default
//! is evaluated only then, once. Typed calls still call the method itself: they cost nothing
//! more. A default that reads an earlier parameter, `this` or a closure is applied by the method
//! itself already, its parameter being `T | undefined` to callers (`defaults::in_callee`), and a
//! method with type parameters of its own keeps its own entry. A `T | null` parameter's entry
//! takes a `T | null | undefined`, so a passed `null` stays `null`; a method that hands back its
//! receiver (`crate::hand_back`) gets an entry that also returns `this`; and the entry throws
//! what its defaults throw, as a typed call placing them does.

pub(crate) mod arrows;
pub(crate) mod iface_methods;
pub(crate) mod method_calls;

use crate::collect::forwarders::{synth_method, Host, Target};
use crate::ctx::Ctx;
use crate::defs::ParamSig;
use crate::hir::{self, Def, DefId, ExprKind as H, LocalId, Nothing, PassMode, TyId, TyKind};

/// The entry of method `def` in the `any` table (module docs): `def` itself, or a method that
/// fills in the defaults its callers fill in. A method that hands back its receiver
/// (`crate::hand_back`) and is `called` through `any` by name returns `this` from its entry,
/// as its [`crate::hand_back::value_entry`] does.
pub(crate) fn default_entry(cx: &mut Ctx, def: DefId, called: bool) -> DefId {
    let def = cx.any_generic_entries.get(&def).copied().unwrap_or(def);
    let hands_back = crate::hand_back::hands_back(cx, def);
    if hands_back && !called {
        return def;
    }
    let filled = filled_params(cx, def);
    let f = cx.fn_info(def);
    let Some(owner) = f.owner.filter(|_| !filled.is_empty()) else {
        return crate::hand_back::late_value_entry(cx, def);
    };
    let (own_generics, has_this) = (f.generics.len(), f.this.is_some());
    let (fname, fparams, mut ret) = (f.name.clone(), f.params.clone(), f.ret);
    // An async method's call gives `Promise<T, E>` with what it is inferred to reject with
    // (`tasks::async_call_ret`); so does the entry, which returns it.
    let is_async = f.is_async;
    let this_mode = f.this.as_ref().map(|t| t.mode);
    if is_async {
        if let (Some(v), Some(e)) = (cx.ty.promise_payload(ret), cx.fn_throws(def)) {
            ret = cx.ty.promise_rejecting(v, e);
        }
    }
    let host = Host::adt(cx, owner);
    if own_generics != host.generics.len() || !has_this {
        return crate::hand_back::late_value_entry(cx, def);
    }
    let args: Vec<TyId> = (0..host.generics.len() as u32)
        .map(|i| cx.ty.param(i))
        .collect();
    let self_ty = cx.ty.intern(TyKind::Adt(owner, args.clone()));
    let qual = (cx.adt(owner))
        .map(|a| a.qual_name.clone())
        .unwrap_or_default();
    let short = fname.rsplit('.').next().unwrap_or_default();
    let name = format!("{qual}.<any {short}>");
    // The `any` table is made after `readonly::erase`, which gave the program's definitions
    // their final types (error-set variables solved: a closure parameter's `() => number`),
    // not `fn_info`: the entry's parameters take `def`'s.
    // The defaults and the result are as they were checked: they get those types here.
    let mut fparams = fparams;
    if let Some(Def::Fn(fd)) = &cx.defs[def.0 as usize] {
        for (p, hp) in fparams.iter_mut().zip(fd.params.iter().skip(1)) {
            p.ty = hp.ty;
        }
    }
    for d in fparams.iter_mut().filter_map(|p| p.default.as_mut()) {
        cx.erase_expr(d);
    }
    let ret = cx.erase_type(ret);
    let (params, defaults) = entry_params(cx, fparams, &filled);
    let mut_this = this_mode == Some(PassMode::BorrowMut);
    let target = Target::Default(def, args);
    let entry = synth_method(cx, &host, self_ty, name, params, ret, mut_this, target);
    if hands_back {
        crate::hand_back::return_receiver(cx, entry);
    }
    fill_defaults(cx, entry, 1, &filled, defaults);
    entry
}

/// The function a named function `def` is as a value (`const f: any = plain`, #4069): `def`
/// itself, or one entry per function (`Ctx::value_entries`, so the value is the same function
/// wherever it is taken) whose defaulted parameters are `T | undefined`, which calls `def` with
/// each default where its argument is `undefined`, as [`default_entry`] does for a method.
/// Its type is TypeScript's for the function (`(x?: number) => string`), so a call through the
/// value that leaves the argument out, typed or through `any`, gets the default; a direct call
/// still calls `def`. A static method is one too (it has no receiver). An async function's
/// entry returns its promise (`ret`: the promise type); the defaults are filled in before it
/// starts, as a typed call's are (#4084). So does a generator's (`ret`: the generator with its
/// errors), before the generator object exists, as in JavaScript (#4449).
pub(crate) fn value_entry(cx: &mut Ctx, def: DefId, ret: TyId) -> DefId {
    if let Some(&e) = cx.value_entries.get(&def) {
        return e;
    }
    crate::body::recheck::made_once(cx, |cx| make_value_entry(cx, def, ret))
}

fn make_value_entry(cx: &mut Ctx, def: DefId, ret: TyId) -> DefId {
    // Its defaults may not be checked yet: a module constant's initializer is checked early.
    crate::body::defaults::param_defaults(cx, def);
    let filled = filled_params(cx, def);
    let f = cx.fn_info(def);
    let plain = f.this.is_none();
    // An async function's errors reject its promise and a generator's are its result's: the
    // call throws none of them.
    let errors_in_result = f.is_async || f.is_generator || f.is_async_gen;
    if filled.is_empty() || !plain {
        return def;
    }
    // `f#value`: the function's own name to `hir::declared_fn_name` (its `name` as a value), and
    // its span, which keys its `length` (`hir::Program::fn_shapes`).
    let (name, span, module) = (format!("{}#value", f.name), f.span, f.module);
    let (generics, fparams, rest) = (f.generics.clone(), f.params.clone(), f.rest);
    let (params, defaults) = entry_params(cx, fparams, &filled);
    let mut info = crate::collect::fn_placeholder(
        name.clone(),
        span,
        span,
        module,
        crate::defs::FnKind::Free,
        None,
    );
    let targs: Vec<TyId> = (0..generics.len() as u32).map(|i| cx.ty.param(i)).collect();
    info.generics = generics;
    info.rest = rest;
    info.params = params.clone();
    info.ret = ret;
    info.fixed_modes = true;
    info.state = crate::defs::BodyState::Done;
    info.local_kinds = params
        .iter()
        .map(|_| crate::body::LocalKind::Param)
        .collect();
    info.throw_srcs = match errors_in_result {
        true => vec![],
        false => vec![crate::defs::ThrowSrc::Call(def, targs.clone(), span)],
    };
    let entry = cx.alloc_def(span, crate::defs::DefInfo::Fn(Box::new(info)));
    let read = |i: usize, p: &ParamSig| hir::Expr {
        kind: H::Local(
            LocalId(i as u32),
            match p.mode {
                PassMode::Owned => hir::UseMode::Move,
                PassMode::Copy => hir::UseMode::Copy,
                PassMode::BorrowMut => hir::UseMode::BorrowMut,
                PassMode::Borrow => hir::UseMode::Borrow,
            },
        ),
        ty: p.ty,
        span,
    };
    let call = hir::Expr {
        kind: H::Call {
            callee: hir::Callee::Def(def, targs),
            args: (params.iter().enumerate())
                .map(|(i, p)| crate::body::never_params::forwarded(cx, read(i, p)))
                .collect(),
        },
        ty: ret,
        span,
    };
    let unit = cx.ty.unit;
    let stmt = match ret == unit {
        true => hir::StmtKind::Expr(call),
        false => hir::StmtKind::Return(Some(call)),
    };
    let locals = (params.iter())
        .map(|p| hir::LocalDef {
            name: p.name.clone(),
            ty: p.ty,
            mutable: false,
            boxed: false,
            weak: false,
            cursor: false,
            span,
        })
        .collect();
    cx.defs[entry.0 as usize] = Some(Def::Fn(hir::FnDef {
        name,
        generics: targs_len(cx, entry),
        params: (params.iter().enumerate())
            .map(|(i, p)| hir::Param {
                local: LocalId(i as u32),
                ty: p.ty,
                mode: p.mode,
            })
            .collect(),
        ret,
        is_async: false,
        is_generator: false,
        self_ty: None,
        captures: vec![],
        shares_captures: false,
        calls_share: false,
        let_go: vec![],
        body: hir::Body {
            locals,
            block: hir::Block {
                stmts: vec![hir::Stmt { kind: stmt, span }],
                value: None,
                span,
            },
        },
        throws: None,
        span,
    }));
    fill_defaults(cx, entry, 0, &filled, defaults);
    cx.value_entries.insert(def, entry);
    entry
}

/// Function `d` (at type arguments `targs`) used as a value at `span`, directly or through a
/// wrapper that calls it with its own parameters (`FnCx::wrap`). A value entry and its function
/// are one value (`f#value` passes its params on to `f`; a wrapper of `f` may call `f#value`):
/// each gets what the value's callers pass, two params possibly one object, so each is a function
/// value (`Ctx::fn_values`: `ownership::finish::demote_fn_values`, the exclusive-access check).
pub(crate) fn note_fn_value(cx: &mut Ctx, d: DefId, targs: &[TyId], span: velt_common::Span) {
    cx.fn_values.push((d, targs.to_vec(), span));
    if cx.value_entries.is_empty() {
        return;
    }
    let target = value_target(cx, d);
    let entry = cx.value_entries.get(&target).copied();
    for f in [Some(target), entry].into_iter().flatten() {
        if f != d {
            cx.fn_values.push((f, targs.to_vec(), span));
        }
    }
}

/// The function `d` is the value of: `d` itself, or the function of a [`value_entry`].
pub(crate) fn value_target(cx: &Ctx, d: DefId) -> DefId {
    (cx.value_entries.iter())
        .find(|(_, &e)| e == d)
        .map_or(d, |(&f, _)| f)
}

fn targs_len(cx: &Ctx, d: DefId) -> u32 {
    cx.fn_info(d).generics.len() as u32
}

/// The parameter types of function `def` as a value whose calls fill in its defaults: those of
/// its [`value_entry`] (a defaulted parameter takes `undefined`), the generator wrappers'
/// too (`FnCx::generator_value`).
pub(crate) fn value_param_types(cx: &mut Ctx, def: DefId) -> Vec<TyId> {
    crate::body::defaults::param_defaults(cx, def);
    let filled = filled_params(cx, def);
    let params = cx.fn_info(def).params.clone();
    let (params, _) = entry_params(cx, params, &filled);
    params.iter().map(|p| p.ty).collect()
}

/// The parameters of `def` whose defaults its callers fill in (module docs): not one of a
/// type that takes `undefined` as it is, whose default the function applies itself, and not a
/// rest parameter, whose "default" is its empty array, which the call packs (`any_rest`).
fn filled_params(cx: &Ctx, def: DefId) -> Vec<usize> {
    let f = cx.fn_info(def);
    let rest = f.rest.then(|| f.params.len().wrapping_sub(1));
    (f.params.iter().enumerate())
        .filter(|&(i, p)| p.default.is_some() && Some(i) != rest && !takes_undefined(cx, p.ty))
        .map(|(i, _)| i)
        .collect()
}

/// An entry's parameters (those `filled` made to take `undefined`, and owned) and the defaults
/// it fills in, per parameter. A `T | null` becomes a `T | null | undefined`, whose `undefined`
/// is the outer option's nothing, so `null` stays a given value.
fn entry_params(
    cx: &mut Ctx,
    mut params: Vec<ParamSig>,
    filled: &[usize],
) -> (Vec<ParamSig>, Vec<Option<hir::Expr>>) {
    let defaults = params.iter().map(|p| p.default.clone()).collect();
    for (i, p) in params.iter_mut().enumerate() {
        p.default = None;
        if filled.contains(&i) {
            p.ty = match *cx.ty.kind(p.ty) {
                TyKind::Option(t, Nothing::Null) => cx.ty.option_of(t, Nothing::Both),
                _ => cx.ty.option_of(p.ty, Nothing::Undefined),
            };
            p.mode = PassMode::Owned;
        }
    }
    (params, defaults)
}

/// Does a parameter of type `t` take `undefined` as it is (`any`, `unknown`, `T | undefined`,
/// `T | null | undefined`), so that its callers pass `undefined` for a default the function
/// applies itself? A `T | null` doesn't: its `undefined` would be `null`.
pub(crate) fn takes_undefined(cx: &Ctx, t: TyId) -> bool {
    cx.dynamic(t).is_some() || cx.ty.nothing_of(t).is_some_and(Nothing::has_undefined)
}

/// In synthesized function `entry`, whose body calls `callee(this, p1, …)` (`first`: the
/// arguments before the parameters, the receiver of a method) in its last call statement, the
/// arguments of parameters `filled` become `p === undefined ? default : p` (`defaults`, per
/// parameter), each in a local of its own before the call (`let a = …; callee(this, p1, a)`,
/// so that no argument is moved while an earlier one is borrowed), and the entry throws what
/// the defaults throw.
fn fill_defaults(
    cx: &mut Ctx,
    entry: DefId,
    first: usize,
    filled: &[usize],
    defaults: Vec<Option<hir::Expr>>,
) {
    let Some(Def::Fn(mut f)) = cx.defs[entry.0 as usize].take() else {
        panic!("ICE: fill_defaults on a synthesized method");
    };
    let span = f.span;
    let is_call = |s: &hir::Stmt| match &s.kind {
        hir::StmtKind::Return(Some(c)) | hir::StmtKind::Expr(c) => {
            matches!(c.kind, H::Call { .. })
        }
        _ => false,
    };
    let at = (f.body.block.stmts.iter())
        .rposition(is_call)
        .expect("ICE: a synthesized method calls its target");
    let (target, mut call_args) = match &mut f.body.block.stmts[at].kind {
        hir::StmtKind::Return(Some(c)) | hir::StmtKind::Expr(c) => match &mut c.kind {
            H::Call { callee, args } => (callee.clone(), std::mem::take(args)),
            _ => panic!("ICE: a synthesized method ends in its call"),
        },
        _ => panic!("ICE: a synthesized method ends in its call"),
    };
    let mut throws = vec![];
    // Taken before a default runs, which may call another function that takes one.
    let mut lets = match target {
        hir::Callee::Def(d, _) => {
            crate::body::never_params::pass_on(cx, d, &mut f.body.locals, &mut call_args)
        }
        _ => vec![],
    };
    let mut args = vec![];
    for (k, a) in call_args.into_iter().enumerate() {
        // Parameter `i` is argument `i + first`.
        let i = k.wrapping_sub(first);
        let Some(Some(d)) = (k >= first && filled.contains(&i)).then(|| defaults[i].clone()) else {
            args.push(a);
            continue;
        };
        // What the default may throw, which a call placing it throws too (`placed_default`).
        if let Some(t) = cx.default_throws.get(&d.span) {
            throws.extend(t.iter().map(|s| s.used_at(span, |t| t)));
        }
        // Taken as it is passed (`hand_back::return_receiver` gives the callee's modes).
        f.params[k].mode = PassMode::Owned;
        let opt = f.params[k].ty;
        // A `T | null | undefined`'s payload is its `T | null` (`TyTable::payload`).
        let inner = (cx.ty.opt_payload(opt)).expect("ICE: a filled parameter is `T | undefined`");
        let H::Local(p, _) = a.kind else {
            panic!("ICE: a synthesized method passes its parameters");
        };
        // The default's own temporaries become the entry's locals.
        let mut d = d;
        let declared = crate::visit::detached_locals(&mut d);
        let map: Vec<LocalId> = (declared.into_iter())
            .map(|d| {
                f.body.locals.push(hir::LocalDef {
                    name: d.name().into(),
                    ty: d.ty.unwrap_or(cx.ty.error),
                    mutable: d.mutable,
                    boxed: false,
                    weak: false,
                    cursor: false,
                    span,
                });
                LocalId(f.body.locals.len() as u32 - 1)
            })
            .collect();
        crate::visit::remap_expr_locals(&mut d, &map);
        let given = LocalId(f.body.locals.len() as u32);
        f.body.locals.push(hir::LocalDef {
            name: "<given>".into(),
            ty: inner,
            mutable: false,
            boxed: false,
            weak: false,
            cursor: false,
            span,
        });
        let read = |l: LocalId, ty: TyId| hir::Expr {
            kind: H::Local(l, hir::UseMode::Move),
            ty,
            span,
        };
        let pat = |kind: hir::PatKind, ty: TyId| hir::Pat { kind, ty, span };
        let arms = vec![
            hir::Arm {
                pat: pat(hir::PatKind::None, opt),
                guard: None,
                body: d,
            },
            hir::Arm {
                pat: pat(
                    hir::PatKind::Some(Box::new(pat(
                        hir::PatKind::Binding(given, hir::UseMode::Move),
                        inner,
                    ))),
                    opt,
                ),
                guard: None,
                body: read(given, inner),
            },
        ];
        let value = hir::Expr {
            kind: H::Match {
                scrutinee: Box::new(read(p, opt)),
                arms,
            },
            ty: inner,
            span,
        };
        let arg = LocalId(f.body.locals.len() as u32);
        f.body.locals.push(hir::LocalDef {
            name: "<arg>".into(),
            ty: inner,
            mutable: false,
            boxed: false,
            weak: false,
            cursor: false,
            span,
        });
        lets.push(hir::Stmt {
            kind: hir::StmtKind::Let {
                local: arg,
                init: Some(value),
            },
            span,
        });
        args.push(read(arg, inner));
    }
    if let hir::StmtKind::Return(Some(c)) | hir::StmtKind::Expr(c) =
        &mut f.body.block.stmts[at].kind
    {
        if let H::Call { args: slot, .. } = &mut c.kind {
            *slot = args;
        }
    }
    f.body.block.stmts.splice(at..at, lets);
    let info = cx.fn_info_mut(entry);
    for &i in filled {
        info.params[i].mode = PassMode::Owned;
    }
    info.throw_srcs.extend(throws);
    // The `any` table is made after the errors are inferred (`throws::infer`): the entry's are
    // what its call and its defaults throw, with the inferred errors (no body is checked now).
    let srcs = cx.fn_info(entry).throw_srcs.clone();
    let t = crate::throws::srcs_final(cx, &srcs);
    let t = cx.join_errors(cx.fn_info(entry).throws, t);
    cx.fn_info_mut(entry).throws = t;
    f.throws = t.or(f.throws);
    cx.defs[entry.0 as usize] = Some(Def::Fn(f));
}
