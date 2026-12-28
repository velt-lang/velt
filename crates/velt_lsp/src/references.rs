//! Find references, from sema's reference table (`velt_sema::ide::Analysis::references`), across every
//! module of the document's program. The signatures of an overloaded function and its implementation are
//! one name.

use velt_common::Span;
use velt_sema::ide::{self, DefRef};
use velt_syntax::ast;

use crate::analysis::Analysis;
use crate::sema_query;

/// Spans naming the definition at `offset` (its declaration only if `include_declaration`).
pub fn references(analysis: &Analysis, offset: u32, include_declaration: bool) -> Vec<Span> {
    let (Some(ide), Some((def, _))) = (analysis.ide.as_ref(), named_at(analysis, offset)) else {
        return vec![];
    };
    let declared = declarations(analysis, &def);
    (uses(ide, &def, &declared).into_iter())
        .filter(|s| include_declaration || !declared.contains(s))
        .collect()
}

/// The document's imports that give a name another (`import { f as x }`): both.
fn aliases(analysis: &Analysis) -> impl Iterator<Item = (&ast::Ident, &ast::Ident)> {
    let imports = analysis.module().ast.items.iter().filter(|i| !i.exported);
    imports
        .filter_map(|item| match &item.kind {
            ast::ItemKind::Import(import) => Some(&import.names),
            _ => None,
        })
        .flatten()
        .filter_map(|n| Some((&n.name, n.alias.as_ref()?)))
}

/// The definition named at `offset`, with the alias where that is what stands there: sema has no
/// reference for the alias in its import.
pub fn named_at(analysis: &Analysis, offset: u32) -> Option<(DefRef, Option<&ast::Ident>)> {
    if let Some(def) = sema_query::def_at(analysis, offset) {
        return Some((def, None));
    }
    let covers = |s: Span| s.lo <= offset && offset <= s.hi;
    let (name, alias) = aliases(analysis).find(|(_, alias)| covers(alias.span))?;
    let def = analysis.ide.as_ref()?.def_of(name.span)?;
    (def.span != Span::DUMMY).then_some((def, Some(alias)))
}

/// Where `def` is declared: more than one place for an overloaded function or method, whose signatures
/// sema makes functions of their own.
pub fn declarations(analysis: &Analysis, def: &DefRef) -> Vec<Span> {
    let functions = |item: &'_ ast::Item| -> Vec<Vec<Span>> {
        let methods = match &item.kind {
            ast::ItemKind::Function(f) => return vec![names(f)],
            ast::ItemKind::Class(d) | ast::ItemKind::Struct(d) => &d.methods,
            ast::ItemKind::Extend(x) => &x.methods,
            _ => return vec![],
        };
        methods.iter().map(|m| names(&m.decl)).collect()
    };
    let module = analysis.modules.get(def.module);
    (module.into_iter().flat_map(|m| &m.ast.items))
        .flat_map(functions)
        .find(|names| names.contains(&def.span))
        .unwrap_or_else(|| vec![def.span])
}

/// The names of `f`'s signatures and of its implementation.
fn names(f: &ast::FnDecl) -> Vec<Span> {
    let sigs = f.overloads.iter().chain([&f.sig]);
    sigs.map(|s| s.name.span).collect()
}

/// Every span that names `def`, which is `declared` there, in order.
pub fn uses(ide: &ide::Analysis, def: &DefRef, declared: &[Span]) -> Vec<Span> {
    let mut spans: Vec<Span> = (declared.iter())
        .flat_map(|span| {
            let span = *span;
            ide.references(&DefRef {
                span,
                ..def.clone()
            })
        })
        .collect();
    // A signature as a whole stands for the call of the implementation it makes.
    let is_signature = |s: &Span| {
        (declared.iter()).any(|d| s != d && s.file == d.file && s.lo <= d.lo && d.hi <= s.hi)
    };
    spans.retain(|s| !is_signature(s));
    spans.sort_by_key(|s| (s.file, s.lo, s.hi));
    spans.dedup();
    spans
}
