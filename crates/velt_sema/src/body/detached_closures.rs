//! Closures made in an expression checked outside any body: a field's initializer or a
//! parameter's default. The body it is placed in (a constructor's, each `new`'s, each call's)
//! gives its temporaries new numbers (`visit::rebase_detached_locals`, `FnCx::adopt_detached`),
//! and there may be many of those bodies, while a closure has one definition, whose captures
//! name its creator's locals:
//!
//! ```ts
//! class K { g: Fx = fn as unknown as Fx; }   // the closure calling the `unknown`, a temporary
//! ```
//!
//! So a function of its own makes each such closure: `make(temporary)`, whose parameters are
//! what the closure captures (#5751).

use super::LocalKind;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, ParamSig};
use crate::hir::{self, Def, DefId, ExprKind as H, Intrinsic, LocalId, PassMode, TyKind, UseMode};

/// Has a function of its own make each closure of `e`, checked with `own` type parameters, that
/// captures a temporary of `e` (module docs).
pub(super) fn make_apart(cx: &mut Ctx, e: &mut hir::Expr, own: usize) {
    crate::visit::exprs_in(e, &mut |x| {
        let H::Closure(c) = x.kind else { return };
        if let Some(call) = maker_call(cx, c, x, own) {
            x.kind = call;
        }
    });
}

/// The call making closure `c`, which `x` makes; `None` when it captures nothing.
fn maker_call(cx: &mut Ctx, c: DefId, x: &hir::Expr, own: usize) -> Option<H> {
    let Some(Def::Fn(f)) = &mut cx.defs[c.0 as usize] else {
        return None;
    };
    if f.captures.is_empty() {
        return None;
    }
    // What it captures, by the locals of `e`: from here on the maker's parameters, which the
    // closure outlives.
    let mut taken = vec![];
    for (k, cap) in f.captures.iter_mut().enumerate() {
        let p = (f.params.iter_mut())
            .find(|p| p.local == cap.inner)
            .expect("ICE: a capture is a parameter of the closure");
        let lent = matches!(cap.mode, PassMode::Borrow | PassMode::BorrowMut);
        if lent {
            cap.mode = PassMode::Owned;
            p.mode = PassMode::Owned;
        }
        taken.push((cap.outer, p.ty, cap.mode, lent));
        cap.outer = LocalId(k as u32);
    }
    let span = x.span;
    let of = cx.fn_info(c);
    let (module, mut generics) = (of.module, of.generics.clone());
    // A generic function value's closure has the type parameters of its type after them
    // (`body::expr::generic_values`), which only a call of it gives.
    generics.names.truncate(own);
    generics.bounds.truncate(own);
    generics.constraints.truncate(own);
    let name = format!("{}#make", of.name);
    let mut info =
        crate::collect::fn_placeholder(name.clone(), span, span, module, FnKind::Free, None);
    let count = generics.names.len() as u32;
    info.generics = generics;
    info.params = (taken.iter().enumerate())
        .map(|(k, &(_, ty, mode, _))| ParamSig {
            name: format!("c{k}"),
            span,
            ty,
            mode,
            default: None,
        })
        .collect();
    info.ret = x.ty;
    info.fixed_modes = true;
    info.state = BodyState::Done;
    info.local_kinds = vec![LocalKind::Param; taken.len()];
    let d = cx.alloc_def(span, DefInfo::Fn(Box::new(info)));
    let params = (taken.iter().enumerate())
        .map(|(k, &(_, ty, mode, _))| hir::Param {
            local: LocalId(k as u32),
            ty,
            mode,
        })
        .collect();
    let locals = (taken.iter().enumerate())
        .map(|(k, &(_, ty, ..))| hir::LocalDef {
            name: format!("c{k}"),
            ty,
            mutable: false,
            boxed: false,
            weak: false,
            cursor: false,
            span,
        })
        .collect();
    let block = hir::Block {
        stmts: vec![hir::Stmt {
            kind: hir::StmtKind::Return(Some(x.clone())),
            span,
        }],
        value: None,
        span,
    };
    cx.defs[d.0 as usize] = Some(Def::Fn(hir::FnDef {
        name,
        generics: count,
        params,
        ret: x.ty,
        is_async: false,
        is_generator: false,
        self_ty: None,
        captures: vec![],
        shares_captures: false,
        calls_share: false,
        let_go: vec![],
        body: hir::Body { locals, block },
        throws: None,
        span,
    }));
    let args = (taken.into_iter())
        .map(|(l, ty, mode, lent)| {
            let read = |mode| hir::Expr {
                kind: H::Local(l, mode),
                ty,
                span,
            };
            match (mode, lent) {
                (PassMode::Copy, _) => read(UseMode::Copy),
                (_, false) => read(UseMode::Move),
                // It only borrowed the temporary: the maker's is a share of it.
                (_, true) => hir::Expr {
                    kind: H::Call {
                        callee: hir::Callee::Intrinsic(Intrinsic::Share),
                        args: vec![read(UseMode::Borrow)],
                    },
                    ty,
                    span,
                },
            }
        })
        .collect();
    let targs = (0..count).map(|i| cx.ty.intern(TyKind::Param(i))).collect();
    Some(H::Call {
        callee: hir::Callee::Def(d, targs),
        args,
    })
}
