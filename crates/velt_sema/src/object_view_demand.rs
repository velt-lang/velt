//! `Proxy` demanded before the bodies' check for a program that may read an object's field
//! through a view (`Ctx::field_views`, #4705): one that converts a value through `unknown` or
//! `any` (`x as unknown as T`, `x as any as T`) to an interface or an object type `T` with a field
//! of an object type. Such a conversion is where an object type's value may stand for an object
//! of another layout. Whether `Proxy` is loaded decides how bodies are checked (a value that may
//! be a view takes the typed proxy paths, `FnCx::uses_proxy`), so it is loaded here, up front,
//! rather than found missing later and the program checked again, and the bodies are checked as
//! in a program that makes proxies (`ObjectImpls::views_expected`): `Object.keys`, `for...in`
//! and `in` of a view ask the object it views. A program without such a conversion is checked
//! as before; where its check then turns views on (a conversion this doesn't see: `u as Ctx` of
//! a parameter `u: unknown`, `const c: Ctx = a` of an `a: any`, `cast<Ctx>(x)`), it is checked
//! again expecting them (`Ctx::views_too_late`, `crate::rounds`).

use velt_syntax::ast;
use velt_syntax::visit::{walk_module, Visit};

use crate::body::recheck::Mark;
use crate::body::{FnCx, Frame};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{TyId, TyKind};
use crate::resolve::TyEnv;

/// The global module that declares `Proxy`.
pub(crate) const PROXY_GLOBAL: &str = "std/prelude/global/proxy";

/// What decides whether conversions make views (`ObjectImpls::views`).
#[derive(Clone, Default)]
pub(crate) struct Views {
    /// The object types dynamic values are converted to that an object of another layout
    /// converted to `any` is a view at (`Ctx::note_view_target`).
    pub targets: Vec<TyId>,
    /// A target mentions type parameters (`u as Box<T>`): what it becomes is found where its
    /// function is instantiated.
    pub generic: bool,
    /// Bodies are checked as in a program whose values may be views: this module predicted
    /// one, or a round before found one (`Assumed::views`).
    pub expected: bool,
    /// Views were turned on that the bodies were not checked for (`Ctx::views_too_late`).
    pub late: bool,
    /// A round before found an operation a view can't do (`Ctx::views_refused`): no views.
    pub refused: bool,
    /// The pairs (object type, view type) `Ctx::field_views` was asked about: the object
    /// may be a view at that type, also where another pair turned views on.
    pub pairs: Vec<(TyId, TyId)>,
    /// The program's field writes (`object_copies::Write`: the type, the field's name, empty
    /// for a key known only at run time, and whether it goes through `any`), once its bodies
    /// are checked.
    pub writes: Vec<(Option<TyId>, String, bool)>,
}

crate::units::codec::structs! {
    Views { targets, generic, expected, late, refused, pairs, writes }
}

/// Demand `Proxy` when a user module converts through `unknown` or `any` to a type whose field
/// may be read through a view (module docs).
pub(crate) fn demand_proxy(cx: &mut Ctx) {
    if cx.any.is_none() || cx.object_impls.views.refused {
        return;
    }
    // A round before found a view only once its bodies were checked (`Ctx::views_too_late`).
    if !cx.object_impls.views.expected {
        cx.object_impls.views.expected = predicts_views(cx);
    }
    if cx.object_impls.views.expected && cx.prelude_adt("Proxy").is_none() {
        cx.demand_std(PROXY_GLOBAL);
    }
}

impl Ctx<'_> {
    /// Start this check with what an earlier round learned about views too late
    /// (`Ctx::views_changed`).
    pub(crate) fn assume_views(&mut self, assumed: &crate::body::lazy_std::Assumed) {
        self.object_impls.views.expected = assumed.views && !assumed.no_views;
        self.object_impls.views.refused = assumed.no_views;
    }

    /// A dynamic value converted to object type `t` (`x as Holder` of an `x: unknown`): once
    /// every body is checked, an object type of another layout converted to `any` that has
    /// `t`'s fields makes the program's conversions views (`Ctx::field_views`), so the
    /// conversion is that object, not a copy of it (#4709). A program converting no such
    /// object (`JSON.parse(s) as Holder`) needs none. `std`: in std's code, whose own types (the
    /// `Proxy` module's property descriptors) no view is made at.
    pub(crate) fn note_view_target(&mut self, t: TyId, std: bool) {
        let core = self.ty.opt_payload(t).unwrap_or(t);
        if self.view_object(core) {
            if !std && !self.object_impls.views.targets.contains(&core) {
                self.object_impls.views.targets.push(core);
            }
        } else if self.is_object_type(core) && self.has_type_params(core) {
            self.object_impls.views.generic = true;
        }
    }

    /// Is `t` a type a view can be made at: an object type (an anonymous one or a field-only
    /// interface's, also one with type arguments, `Box<number>`) that mentions no type
    /// parameter?
    pub(crate) fn view_object(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(..))
            && self.is_object_type(t)
            && !self.has_type_params(t)
    }

    /// `u as T` in `cast<T>`, `u as Box<T>`: the object types such a target becomes where its
    /// function is instantiated are targets of views too, decided there (`note_view_target`).
    pub(crate) fn note_instantiated_view_targets(&mut self) {
        if self.object_impls.sources.is_empty() || self.object_impls.views.refused {
            return;
        }
        let mut keep = |cx: &mut Ctx, t: TyId| {
            let t = cx.ty.opt_payload(t).unwrap_or(t);
            matches!(cx.ty.kind(t), TyKind::Param(_)) || cx.is_object_type(t)
        };
        for t in crate::any_iface_sites::instantiated_targets(self, &mut keep) {
            self.note_view_target(t, false);
        }
    }

    /// The pairs of `note_view_target`: the first object type converted to `any` of another
    /// layout than a target that a view can be made of turns views on.
    pub(crate) fn match_view_targets(&mut self) {
        if self.nothing_slots || self.object_impls.views.targets.is_empty() {
            return;
        }
        let targets = self.object_impls.views.targets.clone();
        let sources = self.object_impls.sources.clone();
        for &t in &targets {
            for &s in &sources {
                if !self.same_ty(s, t) && self.field_views(s, t) {
                    return;
                }
            }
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
