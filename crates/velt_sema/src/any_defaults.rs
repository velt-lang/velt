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
//! method with type parameters of its own keeps its own entry.

use crate::collect::forwarders::{synth_method, Host, Target};
use crate::ctx::Ctx;
use crate::defs::ParamSig;
use crate::hir::{self, Def, DefId, ExprKind as H, LocalId, Nothing, PassMode, TyId, TyKind};

/// The entry of method `def` in the `any` table (module docs): `def` itself, or a method that
/// fills in the defaults its callers fill in.
pub(crate) fn default_entry(cx: &mut Ctx, def: DefId) -> DefId {
    let f = cx.fn_info(def);
    // A rest parameter's "default" is its empty array, which the call packs (`any_rest`).
    let rest = f.rest.then(|| f.params.len().wrapping_sub(1));
    let filled: Vec<usize> = (f.params.iter().enumerate())
        .filter(|&(i, p)| p.default.is_some() && Some(i) != rest && !takes_undefined(cx, p.ty))
        .map(|(i, _)| i)
        .collect();
    let Some(owner) = f.owner.filter(|_| !filled.is_empty()) else {
        return def;
    };
    let (own_generics, has_this) = (f.generics.len(), f.this.is_some());
    let (fname, fparams, ret) = (f.name.clone(), f.params.clone(), f.ret);
    let this_mode = f.this.as_ref().map(|t| t.mode);
    let host = Host::adt(cx, owner);
    if own_generics != host.generics.len() || !has_this {
        return def;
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
    let defaults: Vec<Option<hir::Expr>> = fparams.iter().map(|p| p.default.clone()).collect();
    let mut params: Vec<ParamSig> = fparams;
    for (i, p) in params.iter_mut().enumerate() {
        p.default = None;
        if filled.contains(&i) {
            p.ty = cx.ty.intern(TyKind::Option(p.ty, Nothing::Undefined));
            p.mode = PassMode::Owned;
        }
    }
    let mut_this = this_mode == Some(PassMode::BorrowMut);
    let target = Target::Default(def, args);
    let entry = synth_method(cx, &host, self_ty, name, params, ret, mut_this, target);
    fill_defaults(cx, entry, &filled, defaults);
    entry
}

/// Does a parameter of type `t` take `undefined` as it is (`any`, `unknown`, `T | undefined`),
/// so that its callers pass `undefined` for a default the function applies itself?
fn takes_undefined(cx: &Ctx, t: TyId) -> bool {
    cx.dynamic(t).is_some() || cx.ty.nothing_of(t).is_some()
}

/// In synthesized method `entry`, whose body is `return callee(this, p1, …);`, the arguments of
/// parameters `filled` become `p === undefined ? default : p` (`defaults`, per parameter).
fn fill_defaults(cx: &mut Ctx, entry: DefId, filled: &[usize], defaults: Vec<Option<hir::Expr>>) {
    let Some(Def::Fn(mut f)) = cx.defs[entry.0 as usize].take() else {
        panic!("ICE: fill_defaults on a synthesized method");
    };
    let span = f.span;
    let call = match f.body.block.stmts.last_mut().map(|s| &mut s.kind) {
        Some(hir::StmtKind::Return(Some(call)) | hir::StmtKind::Expr(call)) => call,
        _ => panic!("ICE: a synthesized method ends in its call"),
    };
    let call_args = match &mut call.kind {
        H::Call { args, .. } => std::mem::take(args),
        _ => panic!("ICE: a synthesized method ends in its call"),
    };
    let mut args = vec![];
    for (k, a) in call_args.into_iter().enumerate() {
        // The receiver is argument 0; parameter `i` is argument `i + 1`.
        let i = k.wrapping_sub(1);
        let Some(Some(d)) = (k > 0 && filled.contains(&i)).then(|| defaults[i].clone()) else {
            args.push(a);
            continue;
        };
        let opt = f.params[k].ty;
        let TyKind::Option(inner, _) = *cx.ty.kind(opt) else {
            panic!("ICE: a filled parameter is `T | undefined`");
        };
        let H::Local(p, _) = a.kind else {
            panic!("ICE: a synthesized method passes its parameters");
        };
        // The default's own temporaries become the entry's locals.
        let mut d = d;
        let declared = crate::visit::detached_locals(&mut d);
        let map: Vec<LocalId> = (declared.into_iter())
            .map(|(ty, mutable)| {
                f.body.locals.push(hir::LocalDef {
                    name: "<default>".into(),
                    ty: ty.unwrap_or(cx.ty.error),
                    mutable,
                    boxed: false,
                    weak: false,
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
        args.push(hir::Expr {
            kind: H::Match {
                scrutinee: Box::new(read(p, opt)),
                arms,
            },
            ty: inner,
            span,
        });
    }
    if let H::Call { args: slot, .. } = &mut call.kind {
        *slot = args;
    }
    cx.defs[entry.0 as usize] = Some(Def::Fn(f));
}
