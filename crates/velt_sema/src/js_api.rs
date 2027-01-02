//! The JS API the standard library provides (`body::expr::numbers::is_js_api`): user code sees
//! its integer results as `number`, like TypeScript.

use crate::ctx::Ctx;

/// The prelude modules that are Velt's own API, JS having no counterpart: the ordering protocol
/// (`compareTo`, https://veltlang.com/docs/reference/classes/ "Comparable"), the integer bit
/// counts and the checked, saturating and wrapping integer arithmetic. Their integer results
/// stay integers in user code (`x.trailingZeros()` indexes an array as it is). A Velt-only
/// prelude method goes in one of them, or in a new module listed here.
const VELT_PRELUDE: &[&str] = &[
    velt_common::std_module!(prelude_compare),
    velt_common::std_module!(prelude_bits),
    velt_common::std_module!(prelude_int_arith),
    velt_common::std_module!(prelude_int_arith_wide),
];

/// The modules and folders whose methods JavaScript has, whatever the program names: a value of such a
/// class comes from a call as well (`(await response.blob()).size` names no `Blob`), and `std/lang` holds
/// methods of the prelude's own types (`"a".localeCompare(b)`). A global whose class has methods that
/// take or give integers must be at or below one of them (a test reads std's files), but for the globals that are
/// Velt's own: `StringBuilder.appendInt` takes an `i64`, so a `number` with a fraction is an error, not
/// truncated.
const JS_METHODS: &[&str] = &[
    velt_common::std_module!(lang),
    velt_common::std_module!(collections_set),
    velt_common::std_module!(encoding_text),
    velt_common::std_module!(io_streams),
    velt_common::std_module!(net_http_fetch),
    velt_common::std_module!(net_url),
    velt_common::std_module!(task_signal),
    velt_common::std_module!(text_regex_regexp),
    velt_common::std_module!(text_regex_regexp_match),
];

/// The functions the compiler calls for a method of a string (`s.search(re)`).
const JS_FUNCTIONS: &str = velt_common::std_module!(text_regex_string_methods);

/// `BigInt`, whose `toI64()` gives the integer to a program that imports it from `velt/math`, and a number to
/// one that names the global.
const BIGINT: &str = velt_common::std_module!(math_bigint);
const BIGINT_GLOBAL: &str = concat!(velt_common::std_dir!(prelude_global), "bigint");

impl Ctx<'_> {
    /// Is the function `f` (fully qualified name, module) part of the JS API the standard library
    /// provides? Everything in a prelude module or a compiler hook's (std/lang/hooks) is, but for
    /// `VELT_PRELUDE`, and the methods in `JS_METHODS`. No other function a global names has an integer
    /// result (`fetch`, `btoa`). Where std has it says so alone, not which globals the program names or a save
    /// loads (but for `BIGINT`).
    pub(crate) fn is_js_api_fn(&self, module: usize, name: &str) -> bool {
        let m = self.modules[module];
        let path = m.path.trim_end_matches(".velt");
        if !m.is_std || VELT_PRELUDE.contains(&path) {
            return false;
        }
        // The compiler's hooks were prelude functions, and calls of them in a program's code (the code
        // sema writes) keep the prelude's conversions.
        path.starts_with(velt_common::std_dir!(prelude))
            || path.starts_with(velt_common::std_dir!(lang_hooks))
            || path == JS_FUNCTIONS
            || name
                .rsplit_once("::")
                .map_or(name, |(_, n)| n)
                .contains('.')
                && (JS_METHODS.iter().any(|g| at_or_below(path, g))
                    || path == BIGINT && self.names_bigint(self.modules.len()))
    }

    /// Is the global `BigInt` among the first `modules`? (A check by units holds every global: those the
    /// program doesn't name are `extra`.)
    fn names_bigint(&self, modules: usize) -> bool {
        self.has_module(BIGINT_GLOBAL, modules)
    }

    fn has_module(&self, path: &str, modules: usize) -> bool {
        (self.modules[..modules].iter())
            .any(|m| m.is_std && !m.extra && m.path.trim_end_matches(".velt") == path)
    }

    /// `Err` where the first name of the global `BigInt`, behind the first `had` modules, changes what code
    /// that has the class by an import reads of it.
    pub(crate) fn bigint_as_before(&self, had: usize) -> Result<(), String> {
        let first = !self.names_bigint(had) && self.names_bigint(self.modules.len());
        match first && self.has_module(BIGINT, had) {
            true => Err("the edit is the first to name the global `BigInt`".into()),
            false => Ok(()),
        }
    }
}

/// Is module path `path` the module `g` or one below it (`g/…`)?
fn at_or_below(path: &str, g: &str) -> bool {
    path.strip_prefix(g)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_syntax::ast::{Item, ItemKind, Module, TypeExprKind};

    /// The module `path` of std (`std/net/url`) and its own path (`std/net/url/index`).
    fn module(path: &str) -> (String, Module) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |p: String| Some((std::fs::read_to_string(root.join(&p)).ok()?, p));
        let (src, file) = read(format!("{path}.velt"))
            .or_else(|| read(format!("{path}/index.velt")))
            .unwrap_or_else(|| panic!("no module {path}"));
        let (module, _) = velt_syntax::parse_file(velt_common::FileId(0), &src);
        (file.trim_end_matches(".velt").to_string(), module)
    }

    /// Where the import `spec` in module `from` leads.
    fn target(from: &str, spec: &str) -> String {
        if let Some(rel) = spec.strip_prefix(velt_common::std_modules::SPECIFIER_PREFIX) {
            return format!("{}{rel}", velt_common::std_modules::CANONICAL_PREFIX);
        }
        let mut path: Vec<&str> = from.split('/').collect();
        path.pop();
        for part in spec.split('/') {
            match part {
                "." => {}
                ".." => _ = path.pop(),
                part => path.push(part),
            }
        }
        path.join("/")
    }

    /// The names `item` exports from another module: there, here, and which module.
    fn reexports(item: &Item) -> Vec<(&str, &str, &str)> {
        match &item.kind {
            ItemKind::Import(i) if item.exported && !i.from.is_empty() => (i.names.iter())
                .map(|n| {
                    let here = n.alias.as_ref().unwrap_or(&n.name);
                    (n.name.name.as_str(), here.name.as_str(), i.from.as_str())
                })
                .collect(),
            _ => vec![],
        }
    }

    /// The methods with an integer among their parameters or as their result of the class or interface `name`
    /// that `path` exports, or that function itself, and the module that has it.
    fn integers(path: &str, name: &str) -> (String, Vec<String>) {
        let (path, module) = module(path);
        let mut names = module.items.iter().flat_map(reexports);
        if let Some((there, _, spec)) = names.find(|n| n.1 == name) {
            return integers(&target(&path, spec), there);
        }
        let integer = |t: &velt_syntax::ast::TypeExpr| match &t.kind {
            TypeExprKind::Named { path, .. } => path.last().is_some_and(|n| {
                ["i64", "usize", "i32", "u32", "u16", "u8", "i16", "i8"].contains(&n.name.as_str())
            }),
            _ => false,
        };
        let has = |sig: &velt_syntax::ast::FnSig| {
            let params = sig.params.iter().map(|p| &p.ty);
            params.chain(&sig.ret).any(integer)
        };
        let of_class = module.items.iter().find_map(|item| match &item.kind {
            ItemKind::Class(t) | ItemKind::Struct(t) if t.name.name == name => Some(t),
            _ => None,
        });
        let methods = (of_class.iter().flat_map(|t| &t.methods))
            .map(|m| &m.decl)
            .chain(module.items.iter().filter_map(|item| match &item.kind {
                ItemKind::Function(f) if f.sig.name.name == name => Some(f),
                _ => None,
            }))
            .filter(|f| has(&f.sig))
            .map(|f| f.sig.name.name.clone())
            .collect();
        (path, methods)
    }

    #[test]
    fn a_class_of_a_global_gives_numbers_whatever_the_program_names() {
        let own = [BIGINT, velt_common::std_module!(text_string_builder)];
        let globals = velt_common::std_dir!(prelude_global);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (mut found, mut missing) = (vec![], vec![]);
        for file in std::fs::read_dir(dir.join(globals)).expect("std's globals") {
            let file = file.expect("a file").file_name();
            let file = file.to_string_lossy();
            let (path, global) = module(&format!("{globals}{}", file.trim_end_matches(".velt")));
            for (there, here, spec) in global.items.iter().flat_map(reexports) {
                let (path, methods) = integers(&target(&path, spec), there);
                if methods.is_empty() || own.contains(&path.as_str()) {
                    continue;
                }
                if !path.starts_with(velt_common::std_dir!(prelude))
                    && !JS_METHODS.iter().any(|g| at_or_below(&path, g))
                {
                    missing.push(format!("`{here}` of `{path}`: {methods:?}"));
                }
                found.push(here.to_string());
            }
        }
        assert!(
            missing.is_empty(),
            "integers, and not in JS_METHODS: {missing:#?}"
        );
        for class in [
            "Blob",
            "File",
            "Response",
            "Set",
            "URLSearchParams",
            "RegExp",
        ] {
            assert!(found.iter().any(|f| f == class), "{class}: {found:?}");
        }
    }
}
