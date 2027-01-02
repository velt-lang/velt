//! A load of modules to be written as JavaScript ([`crate::LoadOptions::for_js`]): which imports it
//! follows, and how the page's variant of a `#name` is read to be compared.

use velt_common::{Diagnostics, FileId, Span};
use velt_syntax::ast::{self, ExprKind as E, Lit};
use velt_syntax::visit::{walk_module, Visit};

/// Does `import` say of all it takes that they are types? Nothing is left of it in JavaScript.
pub(crate) fn types_only(import: &ast::Import) -> bool {
    import.type_only
        || !import.names.is_empty()
            && import.namespace.is_none()
            && import.names.iter().all(|n| n.type_only)
}

/// The modules `import("./page")` names, with the place of each name.
pub(crate) fn dynamic_imports(module: &ast::Module) -> impl Iterator<Item = (String, Span)> {
    struct Found(Vec<(String, Span)>);
    impl<'a> Visit<'a> for Found {
        fn expr(&mut self, e: &'a ast::Expr) {
            let E::Call { callee, args, .. } = &e.kind else {
                return;
            };
            if !matches!(&callee.kind, E::Ident(i) if i.name == "import") {
                return;
            }
            if let Some(E::Lit(Lit::Str(spec))) = args.first().map(|a| &a.kind) {
                self.0.push((spec.clone(), args[0].span));
            }
        }
    }
    let mut found = Found(vec![]);
    walk_module(module, &mut found);
    found.0.into_iter()
}

/// A variant of a `#name`, of which only the exports are compared: the page's
/// (`page`) may have in its bodies what a program can't.
pub(crate) fn parse_variant(file: FileId, src: &str, page: bool) -> (ast::Module, Diagnostics) {
    if !page {
        return velt_syntax::parse_file(file, src);
    }
    let options = velt_syntax::ParseOptions {
        for_js: true,
        ..Default::default()
    };
    let parsed = velt_syntax::parse_with(file, src, &options);
    (parsed.module, parsed.diags)
}

/// What to do instead for an import of a file that bundlers take and a browser doesn't: a style, data, a picture.
pub(crate) fn no_module(spec: &str) -> Option<&'static str> {
    let extension = std::path::Path::new(spec).extension()?.to_str()?;
    match extension.to_ascii_lowercase().as_str() {
        "css" | "scss" | "sass" | "less" => {
            Some("link the style in the page's HTML: `<link rel=\"stylesheet\" href=\"…\">`")
        }
        "json" => Some("`fetch` it, or export the value from a `.ts` file"),
        "svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "ico" | "woff" | "woff2"
        | "mp3" | "mp4" | "webm" | "pdf" | "txt" | "html" | "md" | "wasm" => {
            Some("name it by the address that the server gives it at")
        }
        _ => None,
    }
}
