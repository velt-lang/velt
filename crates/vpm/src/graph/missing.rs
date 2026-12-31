//! What is said of an import that no dependency provides.

use crate::manifest::{official_package, renamed_import, split_scoped, RenamedImport};

/// Whether the import `spec` is of an official package, by its name or the one before.
pub fn is_official(spec: &str) -> bool {
    official_package(spec).is_some() || renamed_import(spec).is_some()
}

/// The error for the import `spec`, which no dependency of the importing package provides and no
/// npm package either.
pub fn not_provided(spec: &str) -> String {
    if let Some(official) = official_package(spec) {
        return format!("`{official}` is a separate package: run `velt add {official}`");
    }
    if let Some((scope, rest)) = split_scoped(spec) {
        let name = format!("@{scope}/{}", rest.split('/').next().unwrap_or(rest));
        return format!(
            "package `{name}` is not a dependency, and no npm package of that name was found (add it to `dependencies` with a `path`, or install it into `node_modules`)"
        );
    }
    if let Some(RenamedImport { old, new, import }) = renamed_import(spec) {
        return format!(
            "no dependency or npm package `{old}` was found; Velt's package of that name is now `{new}`: run `velt add {new}` and import `{import}`"
        );
    }
    let Some((npm, _)) = spec.split_once('/') else {
        return format!(
            "package `{spec}` is not a dependency, and no npm package of that name was found (add it with `velt add {spec}`, or install it into `node_modules`)"
        );
    };
    format!(
        "no dependency has the module `{spec}`, and no npm package `{npm}` was found (add the package it is in with `velt add`, or install it into `node_modules`)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_official_package_s_old_name_is_told_with_its_new_one() {
        assert_eq!(
            not_provided("http-server/websocket"),
            "no dependency or npm package `http-server` was found; Velt's package of that name is now `velt/net/http/server`: run `velt add velt/net/http/server` and import `velt/net/http/server/websocket`"
        );
        assert!(not_provided("sqlite").ends_with("and import `velt/db/sqlite`"));
        // Once an import path itself, with modules.
        for (spec, now) in [
            ("web/Page", "velt/net/http/router/Page"),
            ("velt/web", "velt/net/http/router"),
        ] {
            assert!(
                not_provided(spec).ends_with(&format!("import `{now}`")),
                "{spec}"
            );
        }
        for spec in ["http-servers", "velt/webs"] {
            assert!(!not_provided(spec).contains("velt/net"), "{spec}");
        }
    }
}
