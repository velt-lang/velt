//! A minimal [`ProgramLoader`] for protocol tests: relative imports only (`./x` → `x.velt` next to
//! the importer) and relative JSX runtimes (`// @jsxImportSource ./ui` → `ui/jsx-runtime.velt`),
//! sources from the overlay or the disk, no std or packages. [`StdLoader`] adds `velt/x` imports
//! from a test's own std root (no prelude) and lists its modules. The real loader lives in
//! `veltc` (which depends on this crate) and has its own LSP integration test there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use velt_common::{Diagnostic, Diagnostics, SourceMap};
use velt_sema::SourceModule;
use velt_syntax::ast;

use crate::{LoadedProgram, ProgramLoader};

pub struct TestLoader;

impl ProgramLoader for TestLoader {
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        load(root, overlay, sm, diags, None)
    }

    fn resolve_module(&self, spec: &str, from: &Path) -> Option<PathBuf> {
        resolve(spec, from, None)
    }
}

/// [`TestLoader`] plus `velt/x` imports from the std root it holds.
pub struct StdLoader(pub PathBuf);

impl ProgramLoader for StdLoader {
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        load(root, overlay, sm, diags, Some(&self.0))
    }

    fn module_index(&self, _from: &Path) -> Vec<crate::ModuleEntry> {
        crate::std_module_entries(&self.0)
    }

    fn resolve_module(&self, spec: &str, from: &Path) -> Option<PathBuf> {
        resolve(spec, from, Some(&self.0))
    }
}

/// The file `spec` names from `from`, as [`load`] resolves it, if it exists.
fn resolve(spec: &str, from: &Path, std_root: Option<&Path>) -> Option<PathBuf> {
    let file = if let Some(rel) = spec.strip_prefix("./") {
        from.parent()?.join(format!("{rel}.velt"))
    } else {
        std_file(std_root?, spec.strip_prefix("velt/")?)
    };
    file.is_file().then_some(file)
}

/// The file of std module `rel`: `<std>/<rel>.velt`, else the folder module `<std>/<rel>/index.velt`.
fn std_file(std: &Path, rel: &str) -> PathBuf {
    let file = std.join(format!("{rel}.velt"));
    if file.is_file() {
        file
    } else {
        std.join(rel).join("index.velt")
    }
}

fn load(
    root: &Path,
    overlay: &HashMap<PathBuf, String>,
    sm: &mut SourceMap,
    diags: &mut Diagnostics,
    std_root: Option<&Path>,
) -> Result<LoadedProgram, String> {
    let read = |p: &Path| {
        overlay
            .get(p)
            .cloned()
            .or_else(|| std::fs::read_to_string(p).ok())
    };
    let src = read(root).ok_or_else(|| format!("cannot read `{}`", root.display()))?;
    let mut paths = vec![root.to_path_buf()];
    let mut modules = vec![parse(sm, root, src, "main".into(), diags)];
    let mut next = 0;
    while next < modules.len() {
        let dir = paths[next].parent().unwrap_or(Path::new("")).to_path_buf();
        // `(spec, span, is the JSX runtime)`: a file may also import its runtime by name.
        let mut specs: Vec<_> = import_specs(&modules[next].ast)
            .into_iter()
            .map(|(spec, span)| (spec, span, false))
            .collect();
        let runtime = modules[next].ast.jsx_import_source.as_ref();
        if let Some(source) = runtime {
            specs.push((
                format!("{source}/jsx-runtime"),
                modules[next].ast.span,
                true,
            ));
        }
        for (spec, span, is_runtime) in specs {
            let (file, canonical) = if let Some(rel) = spec.strip_prefix("./") {
                (dir.join(format!("{rel}.velt")), rel.to_string())
            } else if let (Some(rel), Some(std)) = (spec.strip_prefix("velt/"), std_root) {
                (std_file(std, rel), format!("std/{rel}"))
            } else {
                continue;
            };
            let index = match paths.iter().position(|p| *p == file) {
                Some(i) => i,
                None => match read(&file) {
                    Some(src) => {
                        paths.push(file.clone());
                        modules.push(parse(sm, &file, src, canonical, diags));
                        modules.len() - 1
                    }
                    None => {
                        let msg = format!("cannot find module `{spec}`");
                        diags.push(Diagnostic::error(msg, span));
                        continue;
                    }
                },
            };
            let canonical = modules[index].path.clone();
            if is_runtime {
                modules[next].jsx_runtime = Some(canonical);
            } else {
                modules[next].imports.push((spec, canonical));
            }
        }
        next += 1;
    }
    Ok(LoadedProgram {
        modules,
        root: 0,
        more: None,
    })
}

fn parse(
    sm: &mut SourceMap,
    path: &Path,
    src: String,
    canonical: String,
    diags: &mut Diagnostics,
) -> SourceModule {
    let file = sm.add(path, src);
    let (ast, parse_diags) = velt_syntax::parse_file(file, &sm.get(file).src);
    diags.extend(parse_diags);
    SourceModule {
        is_std: canonical.starts_with("std/"),
        package: None,
        worker_class: Default::default(),
        extra: false,
        path: canonical,
        file,
        ast: ast.into(),
        imports: Default::default(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
    }
}

fn import_specs(module: &ast::Module) -> Vec<(String, velt_common::Span)> {
    module
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ast::ItemKind::Import(i) => Some((i.from.clone(), i.from_span)),
            _ => None,
        })
        .collect()
}
