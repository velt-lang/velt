//! Where the types of the namespace `JSX` of an automatic runtime come from.

use velt_common::Span;
use velt_syntax::ast;

use super::managed;
use crate::collect::export_of;
use crate::ctx::{Ctx, Item};
use crate::hir::TyId;
use crate::resolve::TyEnv;

/// The namespace the runtime's types are named under.
const JSX: &str = "JSX";

/// Does runtime module `t` export a namespace `JSX`? (It then is the only one `tsc` reads.)
pub(super) fn exports_jsx_namespace(cx: &Ctx, t: usize) -> bool {
    JSX_MEMBERS
        .iter()
        .any(|m| export_of(cx, t, &format!("{JSX}.{m}")).is_some())
}

/// The members of `JSX` the compiler reads.
const JSX_MEMBERS: [&str; 6] = [
    "Element",
    "ElementType",
    "IntrinsicElements",
    "IntrinsicAttributes",
    "ElementChildrenAttribute",
    managed::NAME,
];

/// What `JSX.<name>` names for the JSX of module `m` with runtime module `t`, the one that wins
/// first, and the module each is in. As in `tsc`, a namespace the runtime exports (`exported`) is
/// the only one read; else the runtime's flat exports, then the module's own and every other
/// declaration of the global namespace, which merge.
pub(super) fn namespace_items(
    cx: &mut Ctx,
    m: usize,
    t: usize,
    exported: bool,
    name: &str,
) -> Vec<(Item, usize)> {
    let key = format!("{JSX}.{name}");
    let mut items = vec![];
    if let Some(i) = export_of(cx, t, &key) {
        items.push((i, t));
    }
    if !exported {
        if let Some(i @ Item::Def(d)) = export_of(cx, t, name) {
            if cx.try_fn(d).is_none() && cx.global(d).is_none() {
                items.push((i, t));
            }
        }
        let declaring = cx.global_namespaces.get(JSX).cloned().unwrap_or_default();
        for dm in std::iter::once(m).chain(declaring) {
            if let Some(i) = cx.scopes[dm].items.get(&key).copied() {
                items.push((i, dm));
            }
        }
    }
    items
}

/// The types `JSX.<name>` names ([`namespace_items`]).
pub(super) fn namespace_types(
    cx: &mut Ctx,
    m: usize,
    t: usize,
    exported: bool,
    name: &str,
    at: Span,
) -> Vec<TyId> {
    let items = namespace_items(cx, m, t, exported, name);
    let names = [JSX, name];
    let path = names.iter().map(|n| ast::Ident {
        name: n.to_string(),
        span: at,
    });
    let written = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: path.collect(),
            args: vec![],
        },
        span: at,
    };
    let mut out = vec![];
    for (item, dm) in items {
        let ty = cx.item_type(item, name, &[], &written, &TyEnv::new(dm, &[]));
        if !out.contains(&ty) {
            out.push(ty);
        }
    }
    out
}
