//! The defaults of an arrow called through `any` (`((x: number, by = 2) => x * by) as any`). An
//! arrow whose parameter has only a default takes the type TypeScript infers for it (`number`),
//! and each typed call that leaves the argument out places the default, as for a function. A call
//! through `any` knows only the function type, whose values may be any arrow of that type. So
//! each such default gets a function of its own here, `() => default`, which lowering calls
//! where an argument is missing or `undefined`, for the arrow whose code the value has
//! (`hir::Program::arrow_defaults`, velt_vir `fn_shapes.rs`): a typed call pays nothing.
//!
//! A default that throws is applied by the arrow itself instead (`defaults::untyped_param`),
//! as is one whose parameter's type is written (`by: number = 2`, `defaults::in_callee`).

use crate::body::defaults::takes_undefined;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind};
use crate::hir::{self, Def, DefId, LocalId};

/// Makes the functions of the program's arrows' defaults (module docs).
pub(crate) fn default_fns(cx: &mut Ctx) {
    cx.arrow_defaults.clear();
    if cx.any.is_none() || cx.units_stage == crate::units::Stage::Std {
        return;
    }
    // By units, the arrows of a user module come after std's unit, whose records stay unread.
    let first = match cx.units_stage {
        crate::units::Stage::App => cx.unit_base,
        _ => 0,
    };
    let fns = crate::body::lazy_std::defs_of(cx, crate::units::kind::FN);
    let fns = (fns.into_iter().map(|i| DefId(i as u32))).filter(|d| d.0 >= first);
    for d in fns {
        let DefInfo::Fn(f) = &cx.info[d.0 as usize] else {
            continue;
        };
        let own = f.kind == FnKind::Closure && !cx.scopes[f.module].is_std;
        if !own || cx.defs[d.0 as usize].is_none() || f.params.iter().all(|p| p.default.is_none()) {
            continue;
        }
        let span = f.span;
        for i in placed_params(cx, d) {
            if let Some(e) = default_fn(cx, d, i) {
                cx.arrow_defaults.push((span, i as u32, e));
            }
        }
    }
}

/// The parameters of arrow `d` whose defaults its callers place: not one whose default the arrow
/// applies itself (`defaults::in_callee`), and not a rest parameter, whose "default" is its empty
/// array.
fn placed_params(cx: &Ctx, d: DefId) -> Vec<usize> {
    let f = cx.fn_info(d);
    let fixed = f.params.len() - usize::from(f.rest);
    (f.params[..fixed].iter().enumerate())
        .filter(|(_, p)| p.default.is_some())
        .filter(|(_, p)| cx.dynamic(p.ty).is_none() && !takes_undefined(cx, p.ty))
        .map(|(i, _)| i)
        .collect()
}

/// The function that gives the default of parameter `i` of arrow `d`; `None` for one whose type
/// is known only per instantiation.
fn default_fn(cx: &mut Ctx, d: DefId, i: usize) -> Option<DefId> {
    let f = cx.fn_info(d);
    let (module, p) = (f.module, f.params.get(i)?);
    let (name, ty) = (format!("{}#default{i}", f.name), p.ty);
    let mut value = p.default.clone()?;
    let span = value.span;
    if cx.has_type_params(ty) || cx.ty.has_error(ty) {
        return None;
    }
    let throws = cx.default_throws.get(&span).cloned();
    let mut info = crate::collect::fn_placeholder(name, span, span, module, FnKind::Free, None);
    info.ret = ty;
    info.fixed_modes = true;
    info.state = BodyState::Done;
    info.throw_srcs = (throws.iter().flatten())
        .map(|s| s.used_at(span, |t| t))
        .collect();
    let name = info.name.clone();
    // The default's own temporaries are the function's locals.
    let declared = crate::visit::detached_locals(&mut value);
    let locals: Vec<hir::LocalDef> = (declared.into_iter())
        .map(|l| hir::LocalDef {
            name: l.name().into(),
            ty: l.ty.unwrap_or(cx.ty.error),
            mutable: l.mutable,
            boxed: false,
            weak: false,
            cursor: false,
            span,
        })
        .collect();
    let map: Vec<LocalId> = (0..locals.len() as u32).map(LocalId).collect();
    crate::visit::remap_expr_locals(&mut value, &map);
    let e = cx.alloc_def(span, DefInfo::Fn(Box::new(info)));
    cx.defs[e.0 as usize] = Some(Def::Fn(hir::FnDef {
        name,
        generics: 0,
        params: vec![],
        ret: ty,
        is_async: false,
        is_generator: false,
        self_ty: None,
        captures: vec![],
        shares_captures: false,
        body: hir::Body {
            locals,
            block: hir::Block {
                stmts: vec![hir::Stmt {
                    kind: hir::StmtKind::Return(Some(value)),
                    span,
                }],
                value: None,
                span,
            },
        },
        throws: None,
        span,
    }));
    Some(e)
}
