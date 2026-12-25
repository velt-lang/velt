//! The order of a constructor's parameter defaults and its class's field initializers. In a class
//! without a base class, JavaScript runs the initializers first and then the constructor, whose
//! defaults are part of it; in a subclass the defaults come first, since the fields wait for
//! `super(…)`. Velt evaluates a default where the class is constructed, before both. Where that
//! can show, the constructor applies its defaults itself, at the start of its body
//! (`body::defaults` `default_prologue`): its parameters are `T | undefined` for its callers.

use velt_syntax::ast::{self, ExprKind as E};

use super::sigs::declared_mode;
use crate::ctx::{Ctx, Item};
use crate::hir::{DefId, Nothing, TyKind};

/// What evaluating an expression can show to, or see of, another one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Acts {
    /// Nothing: a literal, a closure, a new empty `Map`.
    No,
    /// It reads what another may change.
    Reads,
    /// It may change something, throw, or print: a call, or a property, which may be a getter.
    Runs,
}

/// Can the order of the two show?
fn order_shows(a: Acts, b: Acts) -> bool {
    a.max(b) == Acts::Runs && a.min(b) != Acts::No
}

/// The parameters of constructor `def` (written `ctor`) of class `decl` in `module` whose defaults
/// the constructor applies itself, made `T | undefined`: every one that isn't constant, where the
/// order of one and of a field initializer shows. A type that holds a `null` can't be one yet
/// (`undefined_only`), so with such a default they all stay where they are.
pub(super) fn after_fields(
    cx: &mut Ctx,
    def: DefId,
    module: usize,
    decl: &ast::TypeDecl,
    ctor: &ast::FnDecl,
) {
    if decl.extends.is_some() || cx.scopes[module].is_std {
        return;
    }
    let defaults: Vec<(usize, Acts)> = (ctor.sig.params.iter().enumerate())
        .filter(|(_, p)| !p.optional && !p.rest)
        .filter_map(|(i, p)| Some((i, acts(cx, module, p.default.as_ref()?))))
        .filter(|(_, a)| *a != Acts::No)
        .collect();
    let Some(most) = defaults.iter().map(|(_, a)| *a).max() else {
        return;
    };
    let fields = decl.fields.iter().filter(|f| !f.is_static);
    let shows = fields
        .filter_map(|f| f.default.as_ref())
        .any(|e| order_shows(acts(cx, module, e), most));
    if !shows {
        return;
    }
    let mut own = vec![];
    for (i, _) in defaults {
        let ty = cx.fn_info(def).params[i].ty;
        if crate::body::defaults::undefined_only(cx, ty).is_some() || cx.dynamic(ty).is_some() {
            continue; // Applied there already.
        }
        if cx.ty.nothing_of(ty).is_some()
            || matches!(
                cx.ty.kind(ty),
                TyKind::Param(_) | TyKind::Op(..) | TyKind::Error
            )
        {
            return;
        }
        own.push((i, ty));
    }
    for (i, ty) in own {
        let ty = cx.ty.option_of(ty, Nothing::Undefined);
        let mode = declared_mode(cx, ty);
        let p = &mut cx.fn_info_mut(def).params[i];
        (p.ty, p.mode) = (ty, mode);
    }
}

/// What evaluating `e`, in `module`, does.
fn acts(cx: &Ctx, module: usize, e: &ast::Expr) -> Acts {
    let all = |es: &mut dyn Iterator<Item = &ast::Expr>| {
        es.map(|e| acts(cx, module, e)).max().unwrap_or(Acts::No)
    };
    let runs = |a: Acts| if a == Acts::No { a } else { Acts::Runs };
    match &e.kind {
        E::Lit(_) | E::NumArray(_) | E::Arrow { .. } | E::Function(_) => Acts::No,
        E::Ident(id) if matches!(id.name.as_str(), "undefined" | "NaN" | "Infinity") => Acts::No,
        E::Ident(_) | E::This => Acts::Reads,
        E::Paren(expr) | E::NonNull(expr) | E::Cast { expr, .. } => acts(cx, module, expr),
        E::Array(items) => all(&mut items.iter()),
        E::Cond { cond, then, els } => all(&mut [&**cond, &**then, &**els].into_iter()),
        // Those of an object may run its `toString` or `valueOf`.
        E::Template { exprs, .. } => runs(all(&mut exprs.iter())),
        E::Unary { expr, .. } => runs(acts(cx, module, expr)),
        E::Binary { lhs, rhs, .. } => runs(all(&mut [&**lhs, &**rhs].into_iter())),
        E::Object(props) => props
            .iter()
            .map(|p| match p {
                ast::ObjectProp::KeyValue(_, v) => acts(cx, module, v),
                ast::ObjectProp::Spread(_) => Acts::Runs,
                ast::ObjectProp::Shorthand(_) => Acts::Reads,
                ast::ObjectProp::Method(_) => Acts::No,
            })
            .max()
            .unwrap_or(Acts::No),
        E::New { class, args } if is_collection(cx, module, class) => all(&mut args.iter()),
        _ => Acts::Runs,
    }
}

/// Is `class` one of the standard collections, whose construction runs no code of the program?
fn is_collection(cx: &Ctx, module: usize, class: &ast::TypeExpr) -> bool {
    let ast::TypeExprKind::Named { path, .. } = &class.kind else {
        return false;
    };
    let [name] = path.as_slice() else {
        return false;
    };
    matches!(
        name.name.as_str(),
        "Map" | "Set" | "WeakMap" | "WeakSet" | "Array"
    ) && match cx.lookup_item_at(module, &name.name, class.span) {
        None => true,
        Some(Item::Def(d)) => cx.std_class(d, &[name.name.as_str()]),
        Some(_) => false,
    }
}
