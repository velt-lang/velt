//! The stubs of the std functions and constants no checked code reaches (an empty body, or a
//! constant of `void` value), which a program holds so that every definition has one
//! (`hir::Program::unchecked`); lowering never builds them.

use rustc_hash::FxHashSet;

use super::deferred;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo};
use crate::hir::{self, DefId, ExprKind as E};

/// The deferred definitions nothing reached, each given a stub (an empty function, or a
/// constant of `void` value) so that every definition has one; for `hir::Program::unchecked`.
pub(crate) fn stub_unreached(cx: &mut Ctx) -> FxHashSet<DefId> {
    let mut out = FxHashSet::default();
    // By units, of std's unit only its constants may be left to stub here: its functions with a
    // body are filled (`units_stubs` stubs those the program doesn't reach), and reading another
    // definition's record decodes it.
    let unit = match cx.units_stage {
        crate::units::Stage::App => (cx.unit_base as usize).min(cx.unit_sums.places.len()),
        _ => 0,
    };
    for i in 0..cx.info.len() {
        let d = DefId(i as u32);
        if i < unit
            && (cx.unit_sums.places.get(i)).is_some_and(|p| p.0 != crate::units::kind::GLOBAL)
        {
            continue;
        }
        if cx.defs.holds(i) || !deferred(cx, d) {
            continue;
        }
        let def = match &cx.info[i] {
            DefInfo::Fn(f) if f.state == BodyState::Unchecked => fn_stub(cx, d),
            DefInfo::Global(g) if g.state == BodyState::Unchecked => {
                // `finalize::build_defs` makes its definition (a constant's is built there).
                let unit = cx.ty.unit;
                let span = g.span;
                if let DefInfo::Global(g) = &mut cx.info[i] {
                    g.ty = unit;
                    g.init = Some(hir::Expr {
                        kind: E::Lit(hir::Lit::Unit),
                        ty: unit,
                        span,
                    });
                }
                out.insert(d);
                continue;
            }
            _ => continue,
        };
        cx.defs[i] = Some(def);
        out.insert(d);
    }
    out
}

/// The stub of function `d` (an empty body, the parameters and return type its checked body
/// would have), which a program holds for a function no checked code reaches
/// (`hir::Program::unchecked`): [`stub_unreached`]'s, and by units the unit's own
/// (`units::Summaries`), for the std functions a program's walk doesn't reach.
pub(crate) fn fn_stub(cx: &Ctx, d: DefId) -> hir::Def {
    let DefInfo::Fn(f) = &cx.info[d.0 as usize] else {
        panic!("ICE: a stub of a definition that is no function");
    };
    // `this` first, as `body::driver::declare_params` declares them.
    let this = f
        .this
        .as_ref()
        .map(|t| ("this".to_string(), t.ty, t.mode, f.name_span));
    let params: Vec<_> = (this.into_iter())
        .chain(
            f.params
                .iter()
                .map(|p| (p.name.clone(), p.ty, p.mode, p.span)),
        )
        .collect();
    let locals = (params.iter())
        .map(|(name, ty, _, span)| hir::LocalDef {
            name: name.clone(),
            ty: *ty,
            mutable: false,
            boxed: false,
            weak: false,
            cursor: false,
            span: *span,
        })
        .collect();
    let params = (params.iter().enumerate())
        .map(|(k, (_, ty, mode, _))| hir::Param {
            local: hir::LocalId(k as u32),
            ty: *ty,
            mode: *mode,
        })
        .collect();
    hir::Def::Fn(hir::FnDef {
        name: f.name.clone(),
        generics: f.generics.len() as u32,
        params,
        // As the checked body would (`crate::hand_back`).
        ret: match crate::hand_back::hands_back(cx, d) {
            true => cx.ty.unit,
            false => f.ret,
        },
        is_async: f.is_async || f.is_async_gen,
        is_generator: f.is_generator,
        self_ty: (f.this.as_ref())
            .filter(|_| !f.has_this_param())
            .map(|t| t.ty),
        captures: vec![],
        shares_captures: false,
        calls_share: false,
        let_go: vec![],
        body: hir::Body {
            locals,
            block: hir::Block {
                stmts: vec![],
                value: None,
                span: f.span,
            },
        },
        throws: None,
        span: f.span,
    })
}
