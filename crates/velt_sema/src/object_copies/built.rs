//! The object types a program builds ([`Built`]).

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{Conversion, TyId};

/// The types of the object literals (`AdtLit`) in the program's bodies and constants. Generated
/// code is left out: the objects a generator builds (a value `JSON.parse` decodes) are made as
/// the compiler's own glue made them, which no literal of the program built.
#[derive(Default)]
pub(super) struct Built {
    /// Those of every literal, also one a conversion copies an object into.
    pub all: Vec<TyId>,
    /// Those of the literals the program writes.
    pub written: Vec<TyId>,
}

impl Built {
    pub(super) fn of(cx: &mut Ctx) -> Built {
        #[derive(Default)]
        struct Lits(FxHashSet<TyId>, FxHashSet<TyId>);
        impl crate::visit_ref::Visit for Lits {
            fn expr(&mut self, e: &crate::hir::Expr) {
                if let crate::hir::ExprKind::AdtLit { converted, .. } = &e.kind {
                    self.0.insert(e.ty);
                    if *converted == Conversion::No {
                        self.1.insert(e.ty);
                    }
                }
            }
        }
        let mut v = Lits::default();
        // The code the program has: by units, std's unit has every std function's body.
        crate::body::lazy_std::prepare_walk(cx);
        for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
            if let Some(crate::hir::Def::Fn(f)) = &cx.defs[i] {
                let generated = matches!(cx.info.get(i),
                    Some(crate::defs::DefInfo::Fn(f)) if cx.is_generated_module(f.module));
                if !generated {
                    crate::visit_ref::block(&f.body.block, &mut v);
                }
            }
        }
        for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::GLOBAL) {
            if let crate::defs::DefInfo::Global(g) = &cx.info[i] {
                if let Some(e) = &g.init {
                    crate::visit_ref::expr(e, &mut v);
                }
            }
        }
        Built {
            all: v.0.into_iter().collect(),
            written: v.1.into_iter().collect(),
        }
    }
}
