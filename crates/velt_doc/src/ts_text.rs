//! Text and name helpers of the TypeScript declaration printer (ts.rs).

use velt_syntax::ast::{GenericParam, TypeExpr, TypeExprKind};

/// `shared<T>`: the same `T` in TypeScript.
pub(crate) fn is_transparent(name: &str) -> bool {
    name == "shared"
}

/// Generic parameters' names.
pub(crate) fn names_of(generics: &[GenericParam]) -> Vec<String> {
    generics.iter().map(|g| g.name.name.clone()).collect()
}

/// A class member (`text`, possibly several lines) indented in its body, its doc comment above.
pub(crate) fn indented(doc: &str, text: &str) -> String {
    let mut out = String::new();
    for line in doc.lines() {
        out.push_str(&format!("  {line}\n"));
    }
    out.push_str(&format!("  {text}\n"));
    out
}

/// A number, string or boolean literal (what an untyped `const` may show in a declaration).
pub(crate) fn is_literal(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    matches!(text, "true" | "false")
        || (!digits.is_empty()
            && digits
                .chars()
                .all(|c| c.is_ascii_hexdigit() || "._xXoObBeE+".contains(c))
            && digits.starts_with(|c: char| c.is_ascii_digit()))
        || ((text.starts_with('"') && text.ends_with('"')
            || text.starts_with('\'') && text.ends_with('\''))
            && text.len() >= 2)
}

/// `type X = X`: the alias of a type the compiler provides (`i8x16`).
pub(crate) fn is_self_alias(ty: &TypeExpr, name: &str) -> bool {
    matches!(&ty.kind, TypeExprKind::Named { path, args }
        if args.is_empty() && path.len() == 1 && path[0].name == name)
}

/// Whether type text `ty` mentions the name `name` (as a whole word).
pub(crate) fn mentions(ty: &str, name: &str) -> bool {
    ty.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .any(|w| w == name)
}
