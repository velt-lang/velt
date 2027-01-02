//! `velt lsp`: a Language Server Protocol server for Velt (synchronous, on `lsp-server`).

//!
//! Features: diagnostics (parse + imports + sema, debounced, per open document), formatting
//! (`velt_fmt`), document symbols, go to definition, hover, completion (JSX tags and attributes
//! included), find references, rename, quick fixes (code actions), inlay hints, signature help,
//! doc comments in hover, completion and signature help ([`docs`]), semantic tokens, document
//! highlight and workspace symbols. Imports get their own help
//! ([`imports`]): the exports of the module inside `import { … }`, module specifiers after
//! `from "`, and auto-import of exported names that are not imported yet. Documents in a package's
//! `tsCompat` folders also get the TypeScript-compatibility lint's findings and fixes
//! ([`lint`]).
//! Program loading is injected through [`ProgramLoader`] (the CLI's loader lives in `veltc`, which
//! depends on this crate). Editor queries come from sema's IDE API ([`sema_query`] over
//! `velt_sema::ide`, which answers even when the program has errors); the AST-based [`index`]
//! is the fallback when sema has no answer (code the parser could not recover).
//!
//! Every request handler runs isolated: a panic becomes an error response, never a dead server.

mod analysis;
mod callable;
mod code_actions;
mod code_lens;
mod completion;
mod definition;
mod diagnostics;
mod disk_index;
mod docs;
mod documents;
mod highlight;
mod hover;
mod imports;
mod index;
mod inlay_hints;
mod jsx_completion;
mod line_index;
mod lint;
mod manifest;
mod names;
mod references;
mod registry;
mod rename;
mod sema_query;
mod semantic_tokens;
mod server;
mod signature;
mod signature_help;
mod symbols;
mod text_scan;
mod workspace_symbols;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use velt_common::{Diagnostic, Diagnostics, SourceMap};
use velt_sema::SourceModule;

pub use imports::index::{package_module_entries, std_module_entries};
pub use lsp_server::Connection;

/// Stack for the server's analysis thread: parsing and sema recurse along the AST (the same
/// reservation `velt build` uses; reserved, not committed, until used).
const SERVER_STACK_BYTES: usize = 256 << 20;

/// Result of loading a program for analysis.
pub struct LoadedProgram {
    /// All modules (prelude, the document, its imports).
    pub modules: Vec<SourceModule>,
    /// Index of the document's module in `modules`.
    pub root: usize,
    /// What [`ProgramLoader::load_more`] goes on from; `None`: the load took everything the check
    /// may need, and nothing more is asked of it.
    pub more: Option<Box<dyn std::any::Any + Send>>,
}

/// Loads a document and everything it imports, like `velt build` would.
pub trait ProgramLoader: Send + Sync {
    /// Load `root` and its imports into `sm`. `overlay` holds the unsaved text of open documents
    /// (keyed by the paths the server derived from their URIs) and wins over the disk. Import and
    /// syntax problems go into `diags`; `Err` means the root itself could not be read.
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String>;

    /// [`Self::load`] with the std modules `preload` (canonical paths) loaded up front: those a
    /// check of the document demanded that could not be served in the middle of it
    /// (`velt_sema::StdBatch::refused`), as `velt check` loads them for the check it starts
    /// again. The default ignores them, for a loader that takes everything up front.
    fn load_preloaded(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        preload: &[String],
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        let _ = preload;
        self.load(root, overlay, sm, diags)
    }

    /// The std modules `demanded` (canonical paths) that the check of the document at `root` found
    /// it needs, and what they import that the load has not loaded yet: what `velt check` does in
    /// the middle of its check, so that the editor and the command line run one demand set
    /// (`velt_sema::std_load`). `state` is [`LoadedProgram::more`] of the load, `base` its
    /// modules. The default loads nothing, for a loader that takes everything up front.
    #[allow(clippy::too_many_arguments)]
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
        let _ = (root, overlay, state, base, demanded, sm, diags);
        None
    }

    /// The modules a file at `from` can import by a non-relative specifier: the standard
    /// library's public modules (`velt/fs`) and the modules of the dependencies of the package
    /// containing `from`. Relative files are listed by the server itself. Used for specifier
    /// completion and auto-import; the default knows none.
    fn module_index(&self, from: &Path) -> Vec<ModuleEntry> {
        let _ = from;
        vec![]
    }

    /// The file that the specifier `spec`, imported by the file at `from`, names, exactly as
    /// [`ProgramLoader::load`] would resolve it; `None` when that import would fail (invalid, not
    /// found, ambiguous) or, for a loader that does not [resolve
    /// modules](ProgramLoader::resolves_modules), when it cannot tell. The import help reads
    /// modules outside the program through this, and checks the specifiers it writes. The
    /// default resolves nothing.
    fn resolve_module(&self, spec: &str, from: &Path) -> Option<PathBuf> {
        let _ = (spec, from);
        None
    }

    /// Whether [`ProgramLoader::resolve_module`] answers for every specifier, so that `None`
    /// means the import would fail (the import help then leaves out what would not load).
    fn resolves_modules(&self) -> bool {
        false
    }

    /// What to say above the errors that the document `modules[root]` has, when something outside it may
    /// be why: asked after each check that found some, so it must be quick. The span is in the
    /// document. `None` (the default): nothing.
    fn about_errors(
        &self,
        path: &Path,
        sm: &SourceMap,
        modules: &[SourceModule],
        root: usize,
    ) -> Option<Diagnostic> {
        let _ = (path, sm, modules, root);
        None
    }

    /// Diagnostics too slow to compute on every edit, for the program `modules` (`modules[root]`
    /// is the document at `path`) loaded into `sm`: those of the source generators, which may
    /// build and run a program. The loader copies what it needs into the job it returns, which
    /// the server runs on a thread of its own once the document has been analyzed, and adds
    /// what it finds to the document's diagnostics when it is done (requests never wait for
    /// it). Spans index `sm`'s files. `asked`: what the program asks the generators for. `None` (the
    /// default): they would find nothing.
    fn slow_diagnostics(
        &self,
        path: &Path,
        sm: &SourceMap,
        modules: &[SourceModule],
        root: usize,
        asked: &[velt_sema::generated::Asked],
    ) -> Option<SlowJob> {
        let _ = (path, sm, modules, root, asked);
        None
    }
}

/// A job computing a document's slow diagnostics ([`ProgramLoader::slow_diagnostics`]).
pub type SlowJob = Box<dyn FnOnce() -> Diagnostics + Send>;

/// A module an import specifier can name ([`ProgramLoader::module_index`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleEntry {
    /// The specifier as written in `from "…"`: `velt/fs`, `velt/collections`, `json`,
    /// `json/parse`.
    pub spec: String,
    /// The module's file.
    pub path: PathBuf,
    /// Where the module comes from.
    pub kind: ModuleKind,
    /// One line describing the module (a std module's header comment), or empty.
    pub doc: String,
}

/// Where a [`ModuleEntry`] comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleKind {
    /// The standard library (`velt/x`).
    Std,
    /// A dependency of the importing file's package (`name`, `name/sub`).
    Dependency,
}

/// Serve LSP over stdin/stdout until the client says `exit`.
pub fn serve_stdio(loader: &dyn ProgramLoader) -> Result<(), String> {
    let (connection, io_threads) = Connection::stdio();
    serve(connection, loader)?;
    io_threads
        .join()
        .map_err(|e| format!("language server I/O failed: {e}"))
}

/// Serve LSP on `connection` (initialize handshake, then the main loop) until `exit` or until the
/// client disconnects. Runs on a dedicated large-stack thread.
pub fn serve(connection: Connection, loader: &dyn ProgramLoader) -> Result<(), String> {
    // std's modules and function bodies are read back on these stacks: a thread of the parser's own
    // for each is thousands of threads for one document.
    let thread = |name: &str| {
        let builder = std::thread::Builder::new().name(name.into());
        builder.stack_size(SERVER_STACK_BYTES)
    };
    let (jobs, to_check) = crossbeam_channel::unbounded();
    let (found, done) = crossbeam_channel::unbounded();
    std::thread::scope(|s| {
        let checks = move || server::check(loader, &to_check, &found);
        let checks = move || velt_syntax::with_stack_of(SERVER_STACK_BYTES, checks);
        (thread("velt-lsp-check").spawn_scoped(s, checks))
            .map_err(|e| format!("cannot start the thread that checks: {e}"))?;
        let serve = || server::run(&connection, loader, jobs, done);
        let serve = move || velt_syntax::with_stack_of(SERVER_STACK_BYTES, serve);
        match thread("velt-lsp").spawn_scoped(s, serve) {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|_| Err("the language server crashed".into())),
            Err(e) => Err(format!("cannot start the language server thread: {e}")),
        }
    })
}
