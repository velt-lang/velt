//! Find references and rename, from sema's reference table (`velt_sema::ide::Analysis::references`),
//! across every module of the document's program.
//!
//! Rename is offered for locals, parameters and items (functions, types, constants) declared
//! outside the standard library. Uses through an import alias keep the alias (only spans spelled
//! like the old name are edited); renaming at the alias (`import x from`, `import { f as x }`)
//! renames the alias, in its module only. The signatures of an overloaded function and its
//! implementation are one name.

use velt_common::Span;
use velt_sema::ide::{self, DefKind, DefRef};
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
fn named_at(analysis: &Analysis, offset: u32) -> Option<(DefRef, Option<&ast::Ident>)> {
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
fn declarations(analysis: &Analysis, def: &DefRef) -> Vec<Span> {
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
fn uses(ide: &ide::Analysis, def: &DefRef, declared: &[Span]) -> Vec<Span> {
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

/// Spans to replace with `new_name` to rename the definition at `offset`, or why it cannot be
/// renamed.
pub fn rename(analysis: &Analysis, offset: u32, new_name: &str) -> Result<Vec<Span>, String> {
    let (def, alias) = named_at(analysis, offset).ok_or("there is no symbol to rename here")?;
    let renamable = matches!(
        def.kind,
        DefKind::Local
            | DefKind::Parameter
            | DefKind::Function
            | DefKind::Struct
            | DefKind::Class
            | DefKind::Interface
            | DefKind::Enum
            | DefKind::TypeAlias
            | DefKind::Constant
    );
    if !renamable || def.name == "this" {
        return Err(format!("`{}` cannot be renamed", def.name));
    }
    if analysis.is_std(def.module) {
        return Err(format!(
            "`{}` is declared in the standard library",
            def.name
        ));
    }
    if !is_identifier(new_name) {
        return Err(format!("`{new_name}` is not a valid identifier"));
    }
    let ide = analysis
        .ide
        .as_ref()
        .ok_or("the program has not been analyzed")?;
    let refs = uses(ide, &def, &declarations(analysis, &def));
    // At a name an import gives the definition (`import x from`, `import { f as x }`): that
    // local name, in this module only (#1916).
    let file = analysis.file();
    let here = (refs.iter()).find(|s| s.file == file && s.lo <= offset && offset <= s.hi);
    let spelled = here.map_or(def.name.as_str(), |s| analysis.snippet(*s));
    let spelled = alias.map_or(spelled, |a| a.name.as_str());
    if spelled != def.name {
        let declared = aliases(analysis)
            .filter(|(name, alias)| alias.name == spelled && refs.contains(&name.span))
            .map(|(_, alias)| alias.span);
        let mut spans: Vec<Span> = (refs.iter().copied())
            .filter(|s| s.file == file && analysis.snippet(*s) == spelled)
            .chain(declared)
            .collect();
        spans.sort_by_key(|s| (s.lo, s.hi));
        spans.dedup();
        return Ok(spans);
    }
    Ok(refs
        .into_iter()
        .filter(|s| analysis.snippet(*s) == def.name)
        .collect())
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let head = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$');
    head && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !crate::completion::is_keyword(name)
}
