//! Views of objects (`Ctx::field_views`, #4705, #4709): an object cast to an object type of
//! another layout through `unknown` or `any` is a view of that object where the pair of types
//! is one a view works for (`crate::view_refusal`). Only casts and the getters of interface
//! fields make views ([`Views::casts`], [`Views::getters`]).
//!
//! Which pairs are accepted is known once every body is checked, and a program with views is
//! checked differently (a value that may be a view takes the typed proxy paths,
//! `FnCx::program_makes_proxies`: `Object.keys`, `for...in` and `in` of a view ask the object it
//! views), with `Proxy` loaded, so it is checked again then (`Ctx::views_changed`,
//! `crate::rounds`). For a program that casts a value through `unknown` or `any` (`x as unknown as
//! T`) to an interface or an object type `T` with a field of an object type, the first check
//! expects them already; it is checked again without where there are none.

use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{walk_module, Visit};

use crate::body::recheck::Mark;
use crate::body::{FnCx, Frame};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::resolve::TyEnv;

/// The global module that declares `Proxy`.
pub(crate) const PROXY_GLOBAL: &str = "std/prelude/global/proxy";

/// What decides whether conversions make views (`ObjectImpls::views`).
#[derive(Clone, Default)]
pub(crate) struct Views {
    /// The object types dynamic values are cast to (`FnCx::note_view_cast`).
    pub targets: Vec<TyId>,
    /// A cast's type mentions type parameters (`u as Box<T>`): what it becomes is found where
    /// its function is instantiated.
    pub generic: bool,
    /// Bodies are checked as in a program whose values may be views: this module predicted
    /// one, or a round before found one (`Assumed::views`).
    pub expected: bool,
    /// A round before found that the program can't have views (`Ctx::views_changed`).
    pub refused: bool,
    /// The pairs (field type, interface's field type) `Ctx::field_views` was asked about.
    pub pairs: Vec<(TyId, TyId)>,
    /// The names of the fields of those getters.
    pub fields: Vec<String>,
    /// The program's field writes (`object_copies::Write`: the type, the field's name, empty
    /// for a key known only at run time, and whether it goes through `any`), once its bodies
    /// are checked.
    pub writes: Vec<(Option<TyId>, String, bool)>,
    /// The setter calls that write back the value just read, after a part of it changed
    /// (`iface_nested.rs`), by span.
    pub write_backs: Vec<Span>,
    /// Where the casts that may make views are, by the span of the value cast
    /// (`hir::ObjectViews::casts`).
    pub casts: Vec<Span>,
    /// The getters of interface fields that may make views (`hir::ObjectViews::getters`).
    pub getters: Vec<DefId>,
    /// The pairs (object type, view type) a view works for (`Ctx::accepted_views`).
    pub accepted: Vec<(TyId, TyId)>,
}

impl Views {
    /// What lowering makes views of.
    pub(crate) fn into_program(mut self) -> hir::ObjectViews {
        // Types that are one once lowered need no view.
        self.accepted.retain(|(s, t)| s != t);
        if self.accepted.is_empty() {
            return hir::ObjectViews::default();
        }
        self.casts.sort_unstable_by_key(|s| (s.file.0, s.lo, s.hi));
        hir::ObjectViews {
            pairs: self.accepted,
            casts: self.casts,
            getters: self.getters,
        }
    }

    /// Does the program have a conversion that may make a view?
    pub(crate) fn asked(&self) -> bool {
        !self.targets.is_empty() || !self.pairs.is_empty() || self.generic
    }
}

crate::units::codec::structs! {
    Views { targets, generic, expected, refused, pairs, fields, writes, write_backs, casts, getters, accepted }
}

/// Demand `Proxy` when a user module converts through `unknown` or `any` to a type whose field
/// may be read through a view (module docs).
pub(crate) fn demand_proxy(cx: &mut Ctx) {
    if cx.any.is_none() || cx.object_impls.views.refused {
        return;
    }
    // A round before found a view only once its bodies were checked (`Ctx::views_changed`).
    if !cx.object_impls.views.expected {
        cx.object_impls.views.expected = predicts_views(cx);
    }
    if cx.object_impls.views.expected && cx.prelude_adt("Proxy").is_none() {
        cx.demand_std(PROXY_GLOBAL);
    }
    if cx.object_impls.views.expected {
        cx.note_dyn_members();
    }
}

impl Ctx<'_> {
    /// Start this check with what an earlier round learned about views too late
    /// (`Ctx::views_changed`).
    pub(crate) fn assume_views(&mut self, assumed: &crate::body::lazy_std::Assumed) {
        self.object_impls.views.expected = assumed.views && !assumed.no_views;
        // `VELT_NO_OBJECT_VIEWS=1` (for the tests): as with none accepted.
        let off = std::env::var_os("VELT_NO_OBJECT_VIEWS").is_some_and(|v| v == "1");
        self.object_impls.views.refused = assumed.no_views || off;
    }

    /// A dynamic value cast to object type `t` (`x as Holder` of an `x: unknown`).
    fn note_view_target(&mut self, t: TyId) {
        let core = self.ty.opt_payload(t).unwrap_or(t);
        if self.view_object(core) {
            if !self.object_impls.views.targets.contains(&core) {
                self.object_impls.views.targets.push(core);
            }
        } else if self.has_type_params(core) {
            self.object_impls.views.generic = true;
        }
    }

    /// Is `t` a type a view can be made at: an object type (an anonymous one or a field-only
    /// interface's, also one with type arguments, `Box<number>`) that mentions no type
    /// parameter? Not a function with properties, which is called (velt_vir `add_proxiable`).
    pub(crate) fn view_object(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(..))
            && self.is_object_type(t)
            && self.typeof_tag(t) != "function"
            && !self.has_type_params(t)
    }

    /// `u as T` in `cast<T>`, `u as Box<T>`: the object types such a target becomes where its
    /// function is instantiated.
    pub(crate) fn instantiated_view_targets(&mut self) -> Vec<TyId> {
        if !self.object_impls.views.generic || self.object_impls.sources.is_empty() {
            return vec![];
        }
        let mut keep = |cx: &mut Ctx, t: TyId| {
            let t = cx.ty.opt_payload(t).unwrap_or(t);
            matches!(cx.ty.kind(t), TyKind::Param(_)) || cx.is_object_type(t)
        };
        let mut out = crate::any_iface_sites::instantiated_targets(self, &mut keep);
        for t in &mut out {
            *t = self.ty.opt_payload(*t).unwrap_or(*t);
        }
        out.retain(|&t| self.view_object(t));
        out
    }
}

impl FnCx<'_, '_> {
    /// `h`, what a cast in the program's source made of its value: where that is a dynamic value
    /// converted to an object type (or a type parameter, which may be one), a place a view may
    /// be made ([`Views::casts`]).
    pub(crate) fn note_view_cast(&mut self, h: &hir::Expr) {
        let H::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } = &h.kind
        else {
            return;
        };
        let [value] = args.as_slice() else {
            return;
        };
        if self.cx.scopes[self.module].is_std || value.span == Span::DUMMY {
            return;
        }
        let core = self.cx.ty.opt_payload(h.ty).unwrap_or(h.ty);
        let param = matches!(self.cx.ty.kind(core), TyKind::Param(_));
        if !param && !self.cx.is_object_type(core) {
            return;
        }
        self.cx.note_view_target(h.ty);
        if !self.cx.object_impls.views.casts.contains(&value.span) {
            self.cx.object_impls.views.casts.push(value.span);
        }
    }
}

/// Does a user module convert through `unknown` or `any` to a type whose field may be read
/// through a view (module docs)?
fn predicts_views(cx: &mut Ctx) -> bool {
    let modules = cx.modules.clone();
    for (m, module) in modules.iter().enumerate() {
        if cx.scopes[m].is_std {
            continue;
        }
        let mut casts = Casts { found: vec![] };
        walk_module(&module.ast, &mut casts);
        if casts.found.into_iter().any(|t| viewed_target(cx, m, t)) {
            return true;
        }
    }
    false
}

/// The targets of the conversions `x as unknown as T` and `x as any as T` in a module.
struct Casts<'a> {
    found: Vec<&'a ast::TypeExpr>,
}

impl<'a> Visit<'a> for Casts<'a> {
    fn expr(&mut self, e: &'a ast::Expr) {
        let ast::ExprKind::Cast { expr, ty } = &e.kind else {
            return;
        };
        let mut inner = &**expr;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        let ast::ExprKind::Cast { ty: through, .. } = &inner.kind else {
            return;
        };
        let dynamic = matches!(&through.kind, ast::TypeExprKind::Named { path, args }
            if args.is_empty() && path.len() == 1 && matches!(path[0].name.as_str(), "unknown" | "any"));
        if dynamic {
            self.found.push(ty);
        }
    }
}

/// Is `t`, written in module `m`, an interface or an object type with a field of an object type
/// (or an optional one)? Resolved and rolled back: the check of the bodies resolves it again
/// and reports what is wrong with it.
fn viewed_target(cx: &mut Ctx, m: usize, t: &ast::TypeExpr) -> bool {
    let mark = Mark::here(cx);
    let diags = cx.diags.len();
    let env = TyEnv::new(m, &[]);
    let mut g = FnCx::new(cx, m, env, Frame::new(FnKind::Free, None));
    let ty = g.resolve(t);
    drop(g);
    let found = has_object_field(cx, ty);
    cx.diags.truncate(diags);
    mark.rollback(cx);
    found
}

fn has_object_field(cx: &Ctx, ty: TyId) -> bool {
    let fields = match cx.ty.kind(ty) {
        TyKind::Adt(d, _) if cx.is_object_type(ty) => cx.adt(*d).map(|a| &a.fields),
        TyKind::Dyn(d, _) => cx.iface(*d).map(|i| &i.fields),
        _ => None,
    };
    fields.is_some_and(|fs| {
        fs.iter().any(|f| {
            let core = cx.ty.opt_payload(f.ty).unwrap_or(f.ty);
            cx.is_object_type(core)
        })
    })
}
