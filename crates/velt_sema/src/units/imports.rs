//! The imports of std's modules, kept with std's unit (`codec::unit`) for the modules a check has
//! only as stubs (`CheckOptions::std_stubs`).

use rustc_hash::FxHashMap;

use crate::module_state::{evaluates, Imports};
use crate::SourceModule;

/// A module's imports: specifier, path, whether the import evaluates the module
/// (`module_state::evaluates`).
pub(crate) type Kept = Vec<(String, String, bool)>;

/// Each module's imports, in source order. The same for every program that has all of std: the
/// loader leaves out a std module's re-exports that nothing asked for a name of
/// (`SourceModule::imports`), and resolves others late, as the program's imports go.
pub(crate) fn of_modules(modules: &[&SourceModule]) -> Vec<Kept> {
    use velt_syntax::ast::ItemKind;
    let paths: rustc_hash::FxHashSet<&str> = modules.iter().map(|m| m.path.as_str()).collect();
    let of = |m: &&SourceModule| {
        let mut out: Kept = vec![];
        let mut add = |spec: &str, path: String| {
            if !out.iter().any(|(s, ..)| s == spec) {
                out.push((spec.to_string(), path, evaluates(m, spec)));
            }
        };
        for item in &m.ast.items {
            let spec = match &item.kind {
                ItemKind::Import(i) if !i.from.is_empty() => &i.from,
                ItemKind::Augment(a) => match &a.module {
                    Some((spec, _)) => spec,
                    None => continue,
                },
                _ => continue,
            };
            let loaded = m.imports.iter().find(|(s, _)| s == spec);
            let path = match loaded {
                Some((_, path)) => path.clone(),
                // One left out: std's modules name each other `velt/<module>`.
                None => match spec.strip_prefix("velt/") {
                    Some(rest) if m.is_std => format!("std/{rest}"),
                    _ => continue,
                },
            };
            if loaded.is_some() || paths.contains(path.as_str()) {
                add(spec, path);
            }
        }
        // What the load added without an import of the source's.
        let mut rest: Vec<&(String, String)> = m.imports.iter().collect();
        rest.sort();
        for (spec, path) in rest {
            add(spec, path.clone());
        }
        out
    };
    modules.iter().map(of).collect()
}

/// `Ctx::import_targets` of the `imports` kept.
pub(crate) fn targets<'m>(
    imports: &[Imports<'m>],
    modules: &[&'m SourceModule],
) -> Vec<FxHashMap<&'m str, usize>> {
    let mut by_path: FxHashMap<&str, usize> = FxHashMap::default();
    for (i, m) in modules.iter().enumerate() {
        by_path.entry(m.path.as_str()).or_insert(i);
    }
    (imports.iter())
        .map(|of| {
            (of.iter())
                .filter_map(|&(spec, path, _)| Some((spec, *by_path.get(path)?)))
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(path: &str, src: &str, imports: &[(&str, &str)]) -> SourceModule {
        let (ast, diags) = velt_syntax::parse_file(velt_common::FileId(0), src);
        assert!(diags.is_empty(), "{diags:?}");
        SourceModule {
            path: path.into(),
            is_std: true,
            package: None,
            worker_class: Default::default(),
            extra: false,
            file: velt_common::FileId(0),
            ast: ast.into(),
            imports: (imports.iter())
                .map(|(s, p)| (s.to_string(), p.to_string()))
                .collect(),
            jsx_runtime: None,
            lazy_bodies: Default::default(),
        }
    }

    #[test]
    fn a_barrel_s_imports_are_the_same_whichever_the_load_followed() {
        let src = "export { A } from \"velt/x/a\";
export { B } from \"velt/x/b\";
";
        let (a, b) = (("velt/x/a", "std/x/a"), ("velt/x/b", "std/x/b"));
        let kept = |followed: &[(&str, &str)]| {
            let barrel = module("std/x", src, followed);
            let (a, b) = (module("std/x/a", "", &[]), module("std/x/b", "", &[]));
            of_modules(&[&barrel, &a, &b])
        };
        let all = kept(&[a, b]);
        let want =
            [(a.0, a.1, true), (b.0, b.1, true)].map(|(s, p, e)| (s.to_string(), p.to_string(), e));
        assert_eq!(all[0], want);
        for followed in [&[b, a][..], &[b], &[]] {
            assert_eq!(kept(followed), all);
        }
    }
}
