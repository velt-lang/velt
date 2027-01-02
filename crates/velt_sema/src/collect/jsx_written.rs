//! The second definition of a function whose JSX can be written to an output instead of returned
//! (`body/expr/jsx/write_fn.rs`), where the module's JSX runtime asks for it: `function Row(props)
//! { return <li/>; }` is also declared as `Row <JSX out>(props, <output>): void`, a name no source
//! can spell. Only written JSX calls it; everything else gets the first, which returns an element.

use velt_common::Span;
use velt_syntax::ast;

use super::exports::export_of;
use super::ItemDefs;
use crate::body::expr::jsx::{declares_items, Returned, ASKS, OUT_PARAM};
use crate::ctx::{Ctx, Item};
use crate::hir::DefId;

/// The runtime's `Out` in a module with such definitions (a `JSX.Out` may be another's: a module can
/// have a `JSX` of its own).
const OUT_TYPE: &str = "<JSX output>";

fn name_of(function: &str) -> String {
    format!("{function} {OUT_PARAM}")
}

/// Is `name` (qualified) a second definition's?
pub(crate) fn is_second(name: &str) -> bool {
    name.ends_with(OUT_PARAM)
}

/// The name of the function whose code `name` is, if it is a second definition's; else `name`.
pub(crate) fn name_of_first(name: &str) -> &str {
    name.strip_suffix(OUT_PARAM).map_or(name, str::trim_end)
}

/// The second definition of `d`, a function (or a constant, which has none).
pub(crate) fn second_of(cx: &Ctx, d: DefId) -> Option<DefId> {
    let f = cx.try_fn(d)?;
    let name = f.name.rsplit("::").next()?;
    let Item::Def(second) = cx.scopes[f.module].items.get(&name_of(name))? else {
        return None;
    };
    // (Not a nested function or a method of the same name.)
    (cx.static_copy_of.get(second) == Some(&d)).then_some(*second)
}

/// Declares the second definitions of the modules `ms` whose runtime asks for them; once every module's items are declared and the runtimes bound.
pub(super) fn declare(cx: &mut Ctx, ms: impl Iterator<Item = usize>, items: &mut ItemDefs) {
    for m in ms {
        declare_from(cx, m, 0, items);
    }
}

/// [`declare`] for the functions of module `m` from its item `from` on.
pub(super) fn declare_from(cx: &mut Ctx, m: usize, from: usize, items: &mut ItemDefs) {
    let Some(t) = asks(cx, m) else { return };
    // An editor asks what each name of the source is, which the first definition tells.
    // (Without an `Out` the runtime is refused, `write::writer`.)
    let Some(out) = export_of(cx, t, "Out").filter(|_| !cx.recording()) else {
        return;
    };
    cx.scopes[m].items.insert(OUT_TYPE.to_string(), out);
    let module = cx.modules[m];
    for item in &module.ast.items[from..] {
        let Some(f) = second(item) else { continue };
        let Some(Item::Def(first)) = cx.scopes[m].items.get(first_name(item)).copied() else {
            continue;
        };
        // Definitions borrow their syntax for the whole check (as `default_snapshots`).
        let item = Box::leak(Box::new(ast::Item {
            kind: ast::ItemKind::Function(f),
            exported: false,
            span: item.span,
        }));
        let from = items.len();
        super::declare::declare_item(cx, m, item, items);
        if let [d] = items[from..] {
            cx.static_copy_of.insert(d, first);
        }
    }
}

/// What the passes after the bodies' check report of a function's two definitions is of one place in
/// the source: said once.
pub(crate) fn say_once(cx: &mut Ctx) {
    if !cx.jsx.asks.borrow().values().any(Option::is_some) {
        return;
    }
    let mut said = rustc_hash::FxHashSet::default();
    cx.diags.retain(|d| {
        let at = d.labels.first().map(|l| l.span);
        said.insert((at, d.message.clone()))
    });
}

fn first_name(item: &ast::Item) -> &str {
    match &item.kind {
        ast::ItemKind::Function(f) => &f.sig.name.name,
        _ => "",
    }
}

/// The JSX runtime of module `m`, if it asks for its JSX to be written. (Found when first asked: a
/// package's module may have been declared by a check before this one, `crate::units`.)
pub(crate) fn asks(cx: &Ctx, m: usize) -> Option<usize> {
    let module = cx.modules[m];
    let path = module.jsx_runtime.as_ref().filter(|_| !module.is_std)?;
    if let Some(known) = cx.jsx.asks.borrow().get(&m) {
        return *known;
    }
    let runtime = cx.modules.iter().position(|x| x.path == *path);
    let found = runtime.filter(|&t| {
        export_of(cx, t, ASKS).is_some() && export_of(cx, t, "jsxComponent").is_some()
    });
    cx.jsx.asks.borrow_mut().insert(m, found);
    found
}

/// The edited function `item` of module `m` as its second definition, and that definition; `None`
/// when it has none. An error when the edit gives it one, or takes it.
pub(crate) fn again(
    cx: &Ctx,
    m: usize,
    first: DefId,
    item: &ast::Item,
) -> Result<Option<(DefId, ast::FnDecl)>, String> {
    match (second_of(cx, first), second(item)) {
        (None, None) => Ok(None),
        (None, _) if asks(cx, m).is_none() => Ok(None),
        (Some(d), Some(f)) => Ok(Some((d, f))),
        _ => Err("the edit changes whether a function's JSX can be written".into()),
    }
}

/// The second definition of `item`, if it is a function that can have one.
fn second(item: &ast::Item) -> Option<ast::FnDecl> {
    let ast::ItemKind::Function(f) = &item.kind else {
        return None;
    };
    let s = &f.sig;
    let plain = !s.is_async && !s.is_generator && !s.is_unsafe && f.overloads.is_empty();
    let no_tag = s.name.name.starts_with(|c: char| c.is_ascii_lowercase());
    let props = match s.params.as_slice() {
        [] => true,
        [p] => !p.optional && !p.rest && p.default.is_none(),
        _ => false,
    };
    if !plain || no_tag || !props || s.this_param.is_some() {
        return None;
    }
    let returned = Returned::of(&f.body);
    // What a body declares is a definition of its own (`nested`), of that one body.
    if !returned.jsx || returned.in_try || declares_items(&f.body) {
        return None;
    }
    let at = Span::new(s.name.span.file, s.name.span.lo, s.name.span.lo);
    let id = |name: &str| ast::Ident {
        name: name.to_string(),
        span: at,
    };
    let named = |path: Vec<ast::Ident>| ast::TypeExpr {
        kind: ast::TypeExprKind::Named { path, args: vec![] },
        span: at,
    };
    let mut f = f.clone();
    f.sig.name = id(&name_of(&s.name.name));
    // (Its place says how many parameters `Row.length` counts.)
    f.sig.span = at;
    f.sig.ret = Some(named(vec![id("void")]));
    f.sig.params.push(ast::Param {
        name: id(OUT_PARAM),
        pattern: None,
        ty: named(vec![id(OUT_TYPE)]),
        default: None,
        decorators: vec![],
        optional: false,
        rest: false,
        span: at,
    });
    Some(f)
}
