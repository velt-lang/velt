//! `velt lsp`: runs the language server (`velt_lsp`) on stdio with the CLI's module loader, so the
//! editor resolves imports (relative, `std/`, packages) exactly like `velt build`, and lists the
//! modules it can import (the std root's public modules, the package's dependencies) for import
//! completion.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use velt_common::{Diagnostic, Diagnostics, SourceMap};
use velt_lsp::{LoadedProgram, ModuleEntry, ProgramLoader, SlowJob};
use velt_sema::SourceModule;
use vpm::{OpenOptions, PackageGraph};

use crate::generate::clean::{self, Clean};
use velt_loader as loader;

#[path = "lsp_packages.rs"]
mod packages;
pub(crate) use packages::load_options;
use packages::{list_dependencies, variant_target};

/// Serve until the client exits.
pub fn lsp_command() -> Result<(), String> {
    let served = velt_lsp::serve_stdio(&CliLoader::default());
    // A generator host still running for a background check must not outlive the server.
    crate::generate::stop_all();
    served
}

/// [`ProgramLoader`] over [`loader::load_program`]. A package's dependency graph is installed like
/// the first `velt build` does, and again whenever its saved `package.velt` or a
/// `package.local.velt` for it changes (so editing the dependencies needs no server restart).
#[derive(Default)]
pub struct CliLoader {
    /// Package root → what was installed for it.
    packages: Mutex<HashMap<PathBuf, Installed>>,
    /// The std root's public modules, listed once.
    std_modules: Mutex<Option<(PathBuf, Vec<ModuleEntry>)>>,
    /// The generated code known to be right.
    clean: Clean,
}

/// A package as installed from one state of its manifest and its local files.
struct Installed {
    /// The files it was installed from.
    stamp: Vec<ManifestStamp>,
    /// Its graph (`None`: not installable, package imports fail).
    graph: Option<Arc<PackageGraph>>,
    /// The modules of its dependencies, listed on first use.
    dependency_modules: Option<Arc<Vec<ModuleEntry>>>,
}

/// When a file was last written, and its size: what tells a saved change apart (`None`: it isn't there).
type ManifestStamp = Option<(std::time::SystemTime, u64)>;

/// The stamps of the package's `package.velt` and of every `package.local.velt` there can be for it, which
/// is in its folder or above.
fn manifest_stamp(root: &Path) -> Vec<ManifestStamp> {
    let stamp = |file: PathBuf| {
        let meta = std::fs::metadata(file).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    };
    let own = root.join(vpm::manifest::MANIFEST_FILE);
    let locals = root.ancestors().map(|d| d.join(vpm::manifest::LOCAL_FILE));
    std::iter::once(own).chain(locals).map(stamp).collect()
}

impl CliLoader {
    /// `f` of the installed package containing `file` (installed again when its manifest
    /// changed); `None` outside a package.
    fn with_package<T>(&self, file: &Path, f: impl FnOnce(&mut Installed) -> T) -> Option<T> {
        let root = vpm::manifest::find_package_root(file.parent()?)?;
        let stamp = manifest_stamp(&root);
        let mut packages = self.packages.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = packages.get(&root).is_some_and(|p| p.stamp == stamp);
        if !fresh {
            let host = velt_codegen_cl::host_triple();
            let opts = OpenOptions {
                locked: false,
                target: Some(&host),
            };
            let graph = super::project::Project::open(&root, opts)
                .map_err(|e| eprintln!("velt-lsp: cannot install `{}`: {e}", root.display()))
                .ok()
                .map(|p| Arc::new(p.graph));
            let installed = Installed {
                stamp,
                graph,
                dependency_modules: None,
            };
            packages.insert(root.clone(), installed);
        }
        packages.get_mut(&root).map(f)
    }

    /// An already installed graph with a package containing `file` (none is installed).
    fn installed_graph(&self, file: &Path) -> Option<Arc<PackageGraph>> {
        let packages = self.packages.lock().unwrap_or_else(|e| e.into_inner());
        packages
            .values()
            .filter_map(|p| p.graph.clone())
            .find(|g| g.enclosing_package(file).is_some())
    }

    fn graph(&self, file: &Path) -> Option<Arc<PackageGraph>> {
        self.with_package(file, |p| p.graph.clone()).flatten()
    }

    /// The modules of the dependencies of the package containing `file`, as package specifiers
    /// resolve them (listed once per installed manifest).
    fn dependency_modules(&self, file: &Path) -> Arc<Vec<ModuleEntry>> {
        let listed = self.with_package(file, |p| {
            let graph = p.graph.clone();
            p.dependency_modules
                .get_or_insert_with(|| Arc::new(list_dependencies(graph.as_deref(), file)))
                .clone()
        });
        listed.unwrap_or_default()
    }

    /// The std root's public modules (listed on first use), as `velt/` specifiers resolve them.
    fn std_modules(&self) -> Vec<ModuleEntry> {
        let Some(root) = loader::std_root() else {
            return vec![];
        };
        let mut cached = self.std_modules.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((listed, entries)) = cached.as_ref() {
            if *listed == root {
                return entries.clone();
            }
        }
        let entries: Vec<ModuleEntry> = velt_lsp::std_module_entries(&root)
            .into_iter()
            .filter(|e| {
                matches!(
                    loader::resolve_spec(&e.spec, &root),
                    Ok(loader::ModuleRef::Std { .. })
                )
            })
            .collect();
        *cached = Some((root, entries.clone()));
        entries
    }
}

impl CliLoader {
    /// The package graph of the document at `root`. A std file is checked as the std module it
    /// is, without a package: the std root's `package.velt` is the manifest's type declarations,
    /// not a manifest to install.
    fn graph_of(&self, root: &Path) -> Option<Arc<PackageGraph>> {
        let std_root = loader::std_root();
        let in_std = std_root.as_deref().is_some_and(|s| loader::in_std(root, s));
        if in_std {
            None
        } else {
            self.graph(root)
        }
    }
}

impl ProgramLoader for CliLoader {
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        self.load_preloaded(root, overlay, &[], sm, diags)
    }

    fn load_preloaded(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        preload: &[String],
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        let graph = self.graph_of(root);
        let opts = load_options(root, overlay, graph.as_deref(), preload);
        let loaded = loader::load_program(sm, root, opts, diags)?;
        let more: Box<dyn std::any::Any + Send> = Box::new(loaded.state);
        Ok(LoadedProgram {
            modules: loaded.modules,
            root: loaded.root,
            more: loader::demand_std_on().then_some(more),
        })
    }

    fn load_more(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        state: &mut (dyn std::any::Any + Send),
        base: &[SourceModule],
        demanded: &[String],
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Option<velt_sema::StdBatch> {
        let state = state.downcast_mut::<loader::LoadState>()?;
        let graph = self.graph_of(root);
        let opts = load_options(root, overlay, graph.as_deref(), &[]);
        Some(loader::load_more(sm, state, base, demanded, &opts, diags))
    }

    fn module_index(&self, from: &Path) -> Vec<ModuleEntry> {
        let mut out = self.std_modules();
        out.extend(self.dependency_modules(from).iter().cloned());
        out
    }

    fn resolve_module(&self, spec: &str, from: &Path) -> Option<PathBuf> {
        // Only bare specifiers (dependencies, whose names may start with `velt/` as std's modules
        // do, `paths` aliases, `#name`s) need a package graph: the one
        // already installed for a document that contains `from` (its own package or one of its
        // dependencies), as `load` resolves a dependency's imports. Nothing is installed here: a
        // dependency is never installed as a project of its own.
        let bare = !spec.starts_with("./") && !spec.starts_with("../");
        let graph = if bare {
            self.installed_graph(from)
        } else {
            None
        };
        let packages = graph.as_deref().map(|g| g as &dyn loader::PackageResolver);
        // `#name`s resolve for the target `from` is checked for: the default one, or the one
        // whose build uses `from` when it is a variant only another target uses.
        let target = graph.as_deref().and_then(|g| variant_target(g, from));
        let std = loader::std_root();
        loader::resolve_module(spec, from, std.as_deref(), packages, target.as_deref())
    }

    fn resolves_modules(&self) -> bool {
        true
    }

    fn about_errors(
        &self,
        path: &Path,
        sm: &SourceMap,
        modules: &[SourceModule],
        root: usize,
    ) -> Option<Diagnostic> {
        let graph = self.installed_graph(path)?;
        crate::driver::jsx_runtime::note(sm, &graph, modules, root)
    }

    fn slow_diagnostics(
        &self,
        path: &Path,
        sm: &SourceMap,
        modules: &[SourceModule],
        root: usize,
        asked: &[velt_sema::generated::Asked],
    ) -> Option<SlowJob> {
        if asked.is_empty() {
            return None;
        }
        let keys = clean::keys(sm, modules, asked);
        let known = keys.as_ref().is_some_and(|k| self.clean.has(k));
        let says = std::env::var_os("VELT_SEMA_TIMINGS").is_some();
        let name = path.file_name().unwrap_or_default().display().to_string();
        let say = move |what: &str| {
            if says {
                eprintln!("velt-lsp: generators for {name}: {what}");
            }
        };
        say(if known { "known" } else { "asked" });
        if known {
            return None;
        }
        // The package `load` installed for it, if any (a std file has none).
        let graph = self.installed_graph(path);
        let program = crate::generate::editor::Program::copy(sm, modules, root, graph)?;
        let clean = self.clean.clone();
        Some(Box::new(move || {
            let (found, read) = program.generator_diagnostics();
            if let (Some(read), Some(keys)) = (read, keys) {
                clean.note(keys, read);
                say("right");
            }
            found
        }))
    }
}

#[cfg(test)]
#[path = "lsp_std_tests.rs"]
mod std_tests;
#[cfg(test)]
#[path = "lsp_tests.rs"]
mod tests;
