//! Hover: the description of the definition under the cursor (from sema; locals include their
//! inferred type), else the type of the innermost expression, else the AST-based declaration
//! signature (when sema has no answer). A documented definition's doc comment follows its
//! signature, below a rule ([`docs`]). On the specifier of an import: the module, and whether it is
//! the standard library's or a package's, with its version ([`import_hover`]).

use std::path::Path;

use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind};
use velt_common::Span;
use velt_syntax::ast;
use vpm::manifest::MANIFEST_FILE;

use crate::analysis::Analysis;
use crate::index::{self, scope};
use crate::line_index::LineIndex;
use crate::{definition, docs, sema_query, signature};

/// Hover contents for byte `offset` of the document.
pub fn hover(analysis: &Analysis, offset: u32) -> Option<Hover> {
    if let Some(hover) = import_hover(analysis, offset) {
        return Some(hover);
    }
    let word = sema_query::word_at(analysis.text(), offset);
    let word_span = word.map(|(lo, hi)| Span::new(analysis.file(), lo, hi));
    let (span, text, doc) = if let Some(def) = sema_query::def_at(analysis, offset) {
        let doc = docs::markdown_for(analysis, &def);
        (word_span.unwrap_or(def.span), def.detail, doc)
    } else if let Some(ty) = sema_query::type_at(analysis, offset) {
        let span = word_span.unwrap_or(Span::new(analysis.file(), offset, offset));
        (span, ty, None)
    } else {
        let info = scope::at_offset(analysis, offset);
        let decl = definition::resolve(analysis, &info)?;
        let span = info.reference.as_ref().map_or(decl.name_span, |r| r.span());
        let doc = docs::doc_at(analysis, decl.name_span).map(|d| d.render_markdown());
        (span, signature::decl(analysis, &decl), doc)
    };
    Some(shown(analysis, span, fenced(&text), doc))
}

/// `head` over `span`, with `doc` below a rule.
fn shown(analysis: &Analysis, span: Span, head: String, doc: Option<String>) -> Hover {
    let mut value = head;
    if let Some(doc) = doc.filter(|d| !d.is_empty()) {
        value.push_str("\n\n---\n\n");
        value.push_str(&doc);
    }
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range: Some(LineIndex::new(analysis.text()).range(span.lo, span.hi)),
    }
}

/// The hover of the specifier at `offset` of an `import` or `export … from` of a module of the
/// standard library or a package: names under `velt/` are of both, so it says which. `None`
/// elsewhere, and for the program's own modules.
fn import_hover(analysis: &Analysis, offset: u32) -> Option<Hover> {
    let import = (analysis.module().ast.items.iter()).find_map(|item| match &item.kind {
        ast::ItemKind::Import(i) if (i.from_span.lo..i.from_span.hi).contains(&offset) => Some(i),
        _ => None,
    })?;
    let target = index::import_target(analysis, analysis.root, &import.from)?;
    let module = &analysis.modules[target];
    let origin = match &module.package {
        Some(_) => package_of(&analysis.sm.get(module.file).path)?,
        None if module.is_std => "Part of the standard library.".to_string(),
        None => return None,
    };
    let head = format!(
        "{}\n\n{origin}",
        fenced(&format!("module \"{}\"", import.from))
    );
    let doc = docs::module_doc(analysis, module.file).map(|d| d.render_markdown());
    Some(shown(analysis, import.from_span, head, doc))
}

/// The package that has `file`, by the nearest `package.velt` above it: its name and version.
fn package_of(file: &Path) -> Option<String> {
    let root = (file.ancestors().skip(1)).find(|dir| dir.join(MANIFEST_FILE).is_file())?;
    let package = vpm::Manifest::from_dir(root).ok()?.package;
    Some(format!("Package `{}` {}.", package.name, package.version))
}

/// `text` in a `velt` code fence longer than any run of backticks in it (a string literal type
/// may contain three), so the text cannot end the fence.
fn fenced(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}velt\n{text}\n{fence}")
}

#[cfg(test)]
mod fence_tests {
    use super::fenced;

    #[test]
    fn the_fence_outlasts_backticks_in_the_text() {
        assert_eq!(fenced("const x: i64"), "```velt\nconst x: i64\n```");
        assert_eq!(
            fenced("type T = \"```\""),
            "````velt\ntype T = \"```\"\n````"
        );
    }
}
