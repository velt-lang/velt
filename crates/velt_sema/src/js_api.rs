//! The JS API the standard library provides (`body::expr::numbers::is_js_api`): user code sees
//! its integer results as `number`, like TypeScript.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::SourceModule;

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

/// The modules of Velt-only globals (no JavaScript counterpart): like `VELT_PRELUDE`, their
/// integer parameters and results stay integers (`StringBuilder.appendInt` takes an `i64`, so a
/// `number` with a fraction is an error, not truncated).
const VELT_GLOBAL_MODULES: &[&str] = &[velt_common::std_module!(text_string_builder)];

impl<'m> Ctx<'m> {
    /// Is the function `f` (fully qualified name, module) part of the JS API the standard
    /// library provides? Everything in a prelude module or a compiler hook's (std/lang/hooks) is,
    /// but for `VELT_PRELUDE`. In a module the prelude's globals
    /// re-export from (`velt/net/http` and its submodules such as `std/fetch/response`, `velt/net/url`,
    /// `velt/task`), the methods are (of the re-exported classes and the classes they use), and
    /// the top-level functions the globals re-export (`fetch`), but not its other functions:
    /// `velt/task`'s `workerCount()` is a Velt API whether or not the program names
    /// `AbortController`, which loads that module's global.
    pub(crate) fn is_js_api_fn(&self, module: usize, name: &str) -> bool {
        let Some(names) = self.js_api_modules().get(&module) else {
            return false;
        };
        let Some(names) = names else {
            return true;
        };
        let local = name.rsplit_once("::").map_or(name, |(_, n)| n);
        local.contains('.') || names.contains(local)
    }

    /// Which modules are that API is asked anew, with those a reload loaded behind the first `had`. `Err`: one
    /// the program imported before is of the API now, as a global the edit names gives it, so what the
    /// code left alone reads of it would be another type.
    pub(crate) fn js_api_with_loaded(&mut self, had: usize) -> Result<(), String> {
        if self.modules.len() == had {
            return Ok(());
        }
        let Some(before) = self.js_api_modules.take() else {
            return Ok(());
        };
        let now = self.js_api_modules();
        let other = |m: &usize| *m < had && before.get(m) != now.get(m);
        let own = (self.import_targets.iter().zip(&self.modules)).filter(|(_, m)| !m.is_std);
        let changed = own.flat_map(|(of, _)| of.values().copied()).find(other);
        match changed {
            Some(m) => Err(format!(
                "a global the edit names makes `{}` a part of JavaScript's API",
                self.modules[m].path
            )),
            None => Ok(()),
        }
    }

    fn js_api_modules(&self) -> &FxHashMap<usize, Option<FxHashSet<String>>> {
        self.js_api_modules.get_or_init(|| {
            let modules = &self.modules;
            // The std modules by path (the first of a path, as a search in order finds). A check
            // by units holds all of std (`SourceModule::extra`), every global included: the
            // program's own load decides, as in a whole-program check, so the globals it doesn't
            // name, and the re-exports of modules it doesn't load, count for nothing.
            let mut by_path: FxHashMap<&str, &SourceModule> = FxHashMap::default();
            for m in modules.iter().filter(|m| m.is_std && !m.extra) {
                by_path.entry(m.path.as_str()).or_insert(m);
            }
            // For each module path a global re-exports from: the names it re-exports.
            let mut reexported: FxHashMap<&str, FxHashSet<String>> = FxHashMap::default();
            for g in modules.iter().filter(|g| {
                g.is_std && !g.extra && g.path.starts_with(velt_common::std_dir!(prelude_global))
            }) {
                for item in &g.ast.items {
                    let velt_syntax::ast::ItemKind::Import(imp) = &item.kind else {
                        continue;
                    };
                    let Some((_, path)) = g.imports.iter().find(|(spec, _)| *spec == imp.from)
                    else {
                        continue;
                    };
                    let names = reexported.entry(path.as_str()).or_default();
                    names.extend(imp.names.iter().map(|n| n.name.name.clone()));
                    // And the module that defines each name, through std's own re-exports
                    // (`fetch` → velt/net/http/fetch/fetch → `Response` from fetch/response).
                    for n in &imp.names {
                        if let Some(def) = defining_module(&by_path, path, &n.name.name) {
                            reexported
                                .entry(def)
                                .or_default()
                                .insert(n.name.name.clone());
                        }
                    }
                }
            }
            let mut out = FxHashMap::default();
            for (i, m) in modules.iter().enumerate() {
                if !m.is_std || VELT_GLOBAL_MODULES.contains(&m.path.trim_end_matches(".velt")) {
                    continue;
                }
                // The compiler's hooks were prelude functions, and calls of them in a program's
                // code (the code sema writes) keep the prelude's conversions.
                if m.path.starts_with(velt_common::std_dir!(prelude))
                    || m.path.starts_with(velt_common::std_dir!(lang_hooks))
                {
                    if !VELT_PRELUDE.contains(&m.path.trim_end_matches(".velt")) {
                        out.insert(i, None);
                    }
                    continue;
                }
                let mut names: Option<FxHashSet<String>> = None;
                for (_, n) in reexported.iter().filter(|(g, _)| at_or_below(&m.path, g)) {
                    names
                        .get_or_insert_with(FxHashSet::default)
                        .extend(n.iter().cloned());
                }
                if let Some(names) = names {
                    out.insert(i, Some(names));
                }
            }
            out
        })
    }
}

/// Is module path `path` the module `g` or one below it (`g/…`)?
fn at_or_below(path: &str, g: &str) -> bool {
    path.strip_prefix(g)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The std module that defines `name`, starting at the module `path` and following its
/// re-exports (`export { name } from "…"`); `None` when that module is not loaded. `by_path`
/// holds the std modules by path.
fn defining_module<'m>(
    by_path: &FxHashMap<&str, &'m SourceModule>,
    path: &'m str,
    name: &str,
) -> Option<&'m str> {
    let mut path = path;
    let mut name = name.to_string();
    // A re-export chain is short; the bound only stops a cycle.
    for _ in 0..16 {
        let m = *by_path.get(path)?;
        let next = m.ast.items.iter().find_map(|item| match &item.kind {
            velt_syntax::ast::ItemKind::Import(imp) if item.exported && !imp.from.is_empty() => {
                let n = imp
                    .names
                    .iter()
                    .find(|n| n.alias.as_ref().unwrap_or(&n.name).name == name)?;
                let (_, target) = m.imports.iter().find(|(spec, _)| *spec == imp.from)?;
                Some((target.as_str(), n.name.name.clone()))
            }
            _ => None,
        });
        match next {
            Some((target, original)) => {
                path = target;
                name = original;
            }
            None => return Some(path),
        }
    }
    None
}
