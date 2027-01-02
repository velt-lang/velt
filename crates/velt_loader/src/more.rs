//! Loading in the middle of a check (#2161 (a1), docs/internals/design/lazy-std.md "Loading on
//! demand"): [`load_more`] goes on from a finished [`load_program`](crate::load_program) with the
//! std modules sema demands, and what they import that is not loaded yet. Modules it serves are
//! appended in demand order, each before its imports, and follow the (a1) rule
//! ([`crate::std_index`]): a module that breaks it is an internal error, since the check cannot
//! take it in place. The rule is applied to the parses at hand, so no index entry is read.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use velt_common::{Diagnostic, Diagnostics, SourceMap, Span};
use velt_sema::{SourceModule, StdBatch};
use velt_syntax::ast;

use crate::{
    ambient, case, conditional, locate::Origin, paths::file_key, std_ast, std_index, wanted,
};
use crate::{LoadOptions, Loader};

/// What a load keeps for [`load_more`]. Moving it out of the load costs nothing; the modules'
/// paths and imports are copied only when a demand comes.
#[derive(Default)]
pub struct LoadState {
    /// Per module: its path, file and imports; a module [`load_more`] served also has its import
    /// items (those it may have to resolve again), which its [`base`](Self::base) ones have in
    /// the caller's modules.
    pub(crate) modules: Vec<SourceModule>,
    /// How many of `modules` are the caller's.
    pub(crate) base: usize,
    pub(crate) origins: Vec<(PathBuf, Origin)>,
    pub(crate) by_file: HashMap<PathBuf, usize>,
    pub(crate) dir_names: case::DirNames,
    pub(crate) keys: crate::paths::FileKeys,
    pub(crate) npm: vpm::npm::NpmResolver,
    pub(crate) clashes: HashMap<String, Result<(), crate::locate::LocateError>>,
    pub(crate) shadowed: HashSet<String>,
    pub(crate) wanted: wanted::WantedByModule,
    pub(crate) resolved: HashSet<usize>,
    pub(crate) effects: HashMap<PathBuf, bool>,
    pub(crate) skipped: HashMap<(usize, String), Option<(PathBuf, PathBuf)>>,
    pub(crate) harness: Option<usize>,
    pub(crate) std_imports: Option<std::sync::Arc<vpm::imports::ImportMap>>,
    /// The build's conditions, which select the variant a `#name` is.
    pub(crate) conditions: Vec<String>,
    /// The old-extension imports already warned about, so a module loaded later doesn't warn again.
    pub(crate) warned_old_extension: HashSet<String>,
    /// std's snapshot ([`crate::std_snapshot`]), read once per program.
    pub(crate) snapshot: Option<crate::std_snapshot::StdSnapshot>,
    /// The program's files whose parse gave their module alone ([`crate::ParsedFiles`]).
    pub(crate) parsed_alone: HashSet<velt_common::FileId>,
    /// How many of the program's files the load parsed itself.
    pub parses: usize,
    /// The globals no module named.
    pub(crate) left_out: crate::globals::LeftOut,
}

impl LoadState {
    /// The conditions the load selected each `#name`'s variant by (the target's, and the
    /// build's: the executor's reactor, a debug runtime): which of std's files the load may have.
    pub fn conditions(&self) -> &[String] {
        &self.conditions
    }

    /// Writes what the load adds to std's snapshot, for a caller that doesn't drop this: a load
    /// that finds none compares each of std's files with the toolchain's, byte by byte.
    pub fn save_snapshot(&mut self) {
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.save();
        }
    }

    /// The hash of std file `path`'s contents ([`vpm::probe::content_hash`]) when the load took
    /// it from std's snapshot, which keeps it with the file: `None` for a file read from disk.
    pub fn std_file_hash(&self, path: &Path) -> Option<String> {
        self.snapshot.as_ref()?.served_hash(path)
    }

    /// The hash of the contents of std file `path`, which the load may not have
    /// ([`vpm::probe::content_hash`]): the snapshot's when its entry is of the file as it is on
    /// disk (no read), else the file read and hashed; noted as read for the build stamp. `None`
    /// when it cannot be read.
    pub fn std_file_hash_unread(&self, path: &Path) -> Option<String> {
        if let Some(hash) = self.std_file_hash_kept(path) {
            return Some(hash);
        }
        let text = vpm::probe::read_to_string(path).ok()?;
        Some(vpm::probe::content_hash(text.as_bytes()))
    }

    /// [`Self::std_file_hash_unread`] when std's snapshot holds the file as it is on disk, without
    /// a read; `None` otherwise (noted as read for the build stamp when found).
    pub fn std_file_hash_kept(&self, path: &Path) -> Option<String> {
        self.snapshot.as_ref().and_then(|s| s.unchanged_hash(path))
    }

    /// The key of std's unit just read this file. `hash` is of those bytes, `stat` its
    /// settled size and time checked before and after the read. A memo hit doesn't count.
    pub fn std_file_hashed(&self, path: &Path, stat: (u64, u128), hash: &str) {
        if let Some(snapshot) = &self.snapshot {
            snapshot.hashed(path, stat, hash);
        }
    }

    /// The text of std file `path` for a stub of its module, which the check takes from std's
    /// unit on disk (veltc's check by units, `velt_sema::CheckOptions::std_stubs`): the
    /// snapshot's when it holds the file as it is on disk, its parse not decoded (then
    /// [`Self::std_file_hash`] has its hash), else the disk's. Noted as read for the build stamp
    /// either way.
    pub fn read_std_unparsed(&self, path: &Path) -> std::io::Result<String> {
        if let Some(snapshot) = &self.snapshot {
            if let Some(src) = snapshot.read_unparsed(path) {
                snapshot.note_key(path, || self.keys.of(path));
                return Ok(src);
            }
        }
        vpm::probe::read_to_string(path)
    }

    /// What reads the text of std file `path` for a stub of its module on its first use
    /// ([`velt_common::SourceMap::add_deferred`]), when std's snapshot holds the file as it is on
    /// disk: noted as read for the build stamp now, as [`Self::read_std_unparsed`] notes it, and
    /// failing when the file changed meanwhile. `None`: read it now ([`Self::read_std_unparsed`]).
    ///
    /// `listed`: its size and time, for a caller that has them of every std file and noted what the
    /// build makes of them (`vpm::probe::note_tree`): neither asked for nor noted here.
    pub fn deferred_std_unparsed(
        &self,
        path: &Path,
        listed: Option<(u64, u128)>,
    ) -> Option<velt_common::DeferredRead> {
        self.snapshot
            .as_ref()?
            .deferred_unparsed(path, listed, &self.keys)
    }
}

impl<'a, 'o> Loader<'a, 'o> {
    pub(crate) fn new(
        sm: &'a mut SourceMap,
        diags: &'a mut Diagnostics,
        opts: &'a LoadOptions<'o>,
        overlay: HashMap<PathBuf, String>,
        mut state: LoadState,
    ) -> Self {
        // A later load of the same check may read std's files whole ([`load_more`]).
        if let Some(snapshot) = &mut state.snapshot {
            snapshot.set_skeletons(opts.std_skeletons);
        }
        Loader {
            base: &[],
            sm,
            diags,
            opts,
            snapshot: (state.snapshot)
                .or_else(|| crate::std_snapshot::open_for(opts, &mut state.keys)),
            std_parser: std_ast::StdParser::new(opts.std_ast_cache),
            overlay,
            modules: state.modules,
            origins: state.origins,
            by_file: state.by_file,
            std_key: opts.std_root.as_deref().map(file_key),
            extra_phase: false,
            std_extras: false,
            dir_names: state.dir_names,
            keys: state.keys,
            globals: vec![],
            said: Default::default(),
            warned_old_extension: state.warned_old_extension,
            npm: state.npm,
            clashes: state.clashes,
            shadowed: state.shadowed,
            dev_imports: Vec::new(),
            ambient: ambient::Ambients::new(opts.packages),
            global_vars: vec![],
            wanted: state.wanted,
            resolved: state.resolved,
            effects: state.effects,
            skipped: state.skipped,
            harness: state.harness,
            conditions: conditional::load_conditions(opts),
            std_imports: state.std_imports,
            std_imports_done: Default::default(),
            variant_checks: vec![],
            variant_tables: HashMap::new(),
            variant_sigs: HashMap::new(),
            variant_stars: HashMap::new(),
            variant_busy: Default::default(),
            variant_star_busy: Default::default(),
            variant_cut: false,
            variant_page: false,
            parsed_alone: state.parsed_alone,
            parses: state.parses,
            size: (0, 0),
        }
    }

    /// What [`load_more`] goes on from (`modules` is the caller's by now).
    pub(crate) fn into_state(self) -> LoadState {
        LoadState {
            modules: self.modules,
            base: 0,
            origins: self.origins,
            by_file: self.by_file,
            dir_names: self.dir_names,
            keys: self.keys,
            npm: self.npm,
            clashes: self.clashes,
            shadowed: self.shadowed,
            wanted: self.wanted,
            resolved: self.resolved,
            effects: self.effects,
            skipped: self.skipped,
            harness: self.harness,
            std_imports: self.std_imports,
            conditions: self.conditions,
            warned_old_extension: self.warned_old_extension,
            snapshot: self.snapshot,
            parsed_alone: self.parsed_alone,
            parses: self.parses,
            left_out: Default::default(),
        }
    }
}

/// Do the std modules a check may demand load during it? Not with `VELT_EAGER_STD`, which loads
/// them up front to compare (docs/internals/design/lazy-std.md "Loading on demand"), or with
/// `VELT_CHECK_ALL_STD`, which checks every definition of what is loaded.
pub fn demand_std_on() -> bool {
    std::env::var_os("VELT_EAGER_STD").is_none() && std::env::var_os("VELT_CHECK_ALL_STD").is_none()
}

/// `m` without its syntax, but for the items `resolve_imports` reads when `imports` is set.
fn skeleton(m: &SourceModule, imports: bool) -> SourceModule {
    let items = match imports {
        false => vec![],
        true => (m.ast.items.iter())
            .filter(|i| matches!(i.kind, ast::ItemKind::Import(_) | ast::ItemKind::Augment(_)))
            .cloned()
            .collect(),
    };
    SourceModule {
        path: m.path.clone(),
        is_std: m.is_std,
        package: m.package.clone(),
        worker_class: m.worker_class,
        extra: m.extra,
        file: m.file,
        ast: (ast::Module {
            items,
            span: m.ast.span,
            jsx_import_source: m.ast.jsx_import_source.clone(),
            typescript: m.ast.typescript,
            value_catches: m.ast.value_catches.clone(),
            fn_names: m.ast.fn_names.clone(),
        })
        .into(),
        imports: m.imports.clone(),
        jsx_runtime: m.jsx_runtime.clone(),
        lazy_bodies: m.lazy_bodies.clone(),
    }
}

/// The specifier that names std module `path` (canonical) from inside std.
fn specifier(path: &str) -> Option<String> {
    let rel = path.strip_prefix(velt_common::std_modules::CANONICAL_PREFIX)?;
    Some(format!(
        "{}{rel}",
        velt_common::std_modules::SPECIFIER_PREFIX
    ))
}

/// Load the std modules `demanded` (canonical paths) and what they import that is not loaded: the
/// modules, new to this load, in order. `base` is the modules of the load `state` came from (a
/// longer list that starts with them does too). `opts` are the load's.
pub fn load_more(
    sm: &mut SourceMap,
    state: &mut LoadState,
    base: &[SourceModule],
    demanded: &[String],
    opts: &LoadOptions,
    diags: &mut Diagnostics,
) -> StdBatch {
    // As `load_up_front`: a std root (a test's, `VELT_STD`'s) may not have what is demanded, or be
    // there at all. The module stays missing, and the hook's lookup finds nothing.
    let in_std_root = |path: &&String| {
        specifier(path).is_none() || opts.std_root.as_deref().is_some_and(|s| exists(s, path))
    };
    let demanded: Vec<&String> = demanded.iter().filter(in_std_root).collect();
    if demanded.is_empty() || !base.iter().any(|m| m.is_std) {
        return StdBatch::default();
    }
    let mut taken = std::mem::take(state);
    if taken.modules.is_empty() {
        taken.modules = base.iter().map(|m| skeleton(m, false)).collect();
        taken.base = base.len();
    }
    let first_base = taken.base;
    let left_out = std::mem::take(&mut taken.left_out);
    let overlay = (opts.overlay.iter().flat_map(|o| o.iter()))
        .map(|(p, s)| (file_key(p), s.clone()))
        .collect();
    let mut loader = Loader::new(sm, diags, opts, overlay, taken);
    loader.base = &base[..first_base];
    let start = loader.modules.len();
    let imports_before: Vec<usize> = loader.modules.iter().map(|m| m.imports.len()).collect();
    let mut queue = VecDeque::new();
    if let Some(importer) = (loader.modules.iter()).position(|m| m.is_std) {
        for path in demanded {
            match specifier(path) {
                // The compiler's import, not the source's: no visibility rule.
                Some(spec) => {
                    loader.import(importer, &spec, Span::DUMMY, false, &mut queue);
                }
                None => loader.diags.push(Diagnostic::error(
                    format!("ICE: `{path}` was demanded, and it is no std module"),
                    Span::DUMMY,
                )),
            }
        }
        loader.resolve_all(&mut queue);
    }
    let mut out = StdBatch::default();
    for (i, before) in imports_before.iter().enumerate() {
        let m = &loader.modules[i];
        for (spec, target) in &m.imports[*before..] {
            out.imports
                .push((m.path.clone(), spec.clone(), target.clone()));
        }
    }
    for m in &mut loader.modules[start..] {
        let kept = skeleton(m, true);
        for why in std_index::violations(&m.ast) {
            if opts.refuse_out_of_rule {
                out.refused.push(format!("`{}` {why}", m.path));
                continue;
            }
            loader.diags.push(Diagnostic::error(
                format!(
                    "ICE: std module `{}` was demanded during the check, and it cannot be served in place: {why}",
                    m.path
                ),
                Span::DUMMY,
            ));
        }
        out.modules.push(std::mem::replace(m, kept));
    }
    *state = loader.into_state();
    state.left_out = left_out;
    state.base = first_base;
    out
}

/// [`LoadOptions::preload`]: those std modules, after the program's own (a std root without one
/// leaves it out, as a demand would find it missing).
pub(crate) fn preload(loader: &mut Loader, queue: &mut VecDeque<usize>) {
    let Some(std) = loader.opts.std_root.clone() else {
        return;
    };
    let Some(importer) = loader.modules.iter().position(|m| m.is_std) else {
        return;
    };
    for path in loader.opts.preload {
        let Some(spec) = specifier(path) else {
            continue;
        };
        if exists(&std, path) {
            loader.import(importer, &spec, Span::DUMMY, false, queue);
        }
    }
    loader.resolve_all(queue);
}

/// Without [`LoadOptions::demand_std`]: every module a demand could ask for, after everything
/// else, in table order, and the executor in Velt when it is selected (sema demands it for a
/// program that runs something on it, #2649 P3(a)). A test's own std root may not have them.
pub(crate) fn load_up_front(loader: &mut Loader, queue: &mut VecDeque<usize>) {
    let Some(std) = loader.opts.std_root.clone() else {
        return;
    };
    let Some(importer) = loader.modules.iter().position(|m| m.is_std) else {
        return;
    };
    // No module of the program's own load ([`SourceModule::extra`]).
    loader.std_extras = true;
    // The executor in Velt where it runs the program: a native target (the `std-scheduler`
    // condition) or WebAssembly (#3905); with it, what std calls by role (`hookCall`, #2882).
    let conditions = super::conditional::load_conditions(loader.opts);
    let executor = (conditions.iter()).any(|c| c == vpm::imports::STD_SCHEDULER || c == "wasm");
    // A debug compiler's cell check under it too (velt_sema `lazy_std` `sched_hooks`); none
    // when the caller serves them on demand still (`LoadOptions::demand_executor`).
    let cells = velt_common::std_module!(lang_hooks_sched_cells);
    // A JS host's turns too (`HOST_MODULES`), which WASI can't compile.
    let js_host = conditions.iter().any(|c| c == "js");
    let sched = (EXECUTOR_MODULES.iter().copied())
        .chain(HOST_MODULES.iter().copied().filter(|_| js_host))
        .filter(|_| executor && !loader.opts.demand_executor)
        .filter(|m| *m != cells || cfg!(debug_assertions));
    let paths =
        (velt_common::std_hooks::ON_DEMAND_MODULES.iter().copied()).filter(|p| loaded_up_front(p));
    for path in paths.chain(sched) {
        let Some(spec) = specifier(path) else {
            continue;
        };
        if !exists(&std, path) {
            continue;
        }
        loader.import(importer, &spec, Span::DUMMY, false, queue);
    }
    loader.resolve_all(queue);
}

/// Is `path` (a canonical std module path) one that [`load_up_front`] loads for every program? Any
/// other, a caller with std up front (`VELT_EAGER_STD`) still lets a check demand, as without it:
/// the executor's, the iteration of an `any`, those of `Proxy`, or the TLS client's and server's,
/// whose demand is refused, so that the program is checked again with them (`preload`).
pub fn loaded_up_front(path: &str) -> bool {
    velt_common::std_hooks::ON_DEMAND_MODULES.contains(&path) && !json_replace_module(path)
}

/// The executor in Velt's modules sema demands as a program needs them: its hooks, a debug
/// compiler's cell check, and what std calls by role (#2882): its blocking pool, its reactor, its
/// child processes and its resolver.
const EXECUTOR_MODULES: &[&str] = &[
    velt_common::std_module!(lang_hooks_sched),
    velt_common::std_module!(lang_hooks_program_thread),
    velt_common::std_module!(lang_hooks_sched_spawn),
    velt_common::std_module!(lang_hooks_sched_blocking),
    velt_common::std_module!(lang_hooks_sched_cells),
    velt_common::std_module!(lang_hooks_sched_io),
    velt_common::std_module!(process_child_reactor),
    velt_common::std_module!(net_dns_lookup_sched),
];

/// The executor's modules of a JS host only: the turns the host drives (velt_common
/// `prebuilt::HOST_MODULES`), and the host values module, whose exports (std/host/rt.velt,
/// `velt_host_str_ptr` and the others) the glue of the executor's string host functions calls
/// (velt_sema `lazy_std` `sched_hooks` demands it on demand).
const HOST_MODULES: &[&str] = &[
    velt_common::std_module!(lang_hooks_sched_host),
    velt_common::std_module!(host_host_ref),
];

/// The module of `JSON.stringify(value, replacer)` with a replacer function, which the prelude's
/// `jsonStringifyReplaced` demands with a `hookCall` of `json_stringify_replaced` (#3774). Not
/// loaded up front with the rest (`load_up_front`): it imports the prelude's JSON modules, which
/// only a program that names `JSON` loads, so a program without a replacer function has none of
/// it either way. With it the walk a replacer returning `any` is lowered to
/// (`json_stringify_replaced_any_spaced`, the prelude's json/this_walk.velt), which imports them
/// too, and only `Function`'s prelude module imports otherwise; and the modules of a
/// `console.log` whose format string is known only as the program runs (#4542): its formatter,
/// which sema demands where it writes such a line, and the module of the formatter's `%j` of an
/// `any` (`jsonAny`), which it calls by role. That module imports the prelude's JSON, whose
/// `JSON.stringify` of an `any` needs a generator: loaded up front, every program would have
/// JSON, and with all of std checked (`VELT_CHECK_ALL_STD`) a generator host's own build would
/// need a generator, a cycle.
const JSON_REPLACE_MODULES: &[&str] = &[
    velt_common::std_module!(lang_hooks_json_replace),
    velt_common::std_module!(lang_hooks_json_revive),
    velt_common::std_module!(prelude_json_this_walk),
    velt_common::std_module!(prelude_json_any),
    velt_common::std_module!(lang_hooks_console_format_plan),
    velt_common::std_module!(lang_hooks_console_format_value),
    velt_common::std_module!(lang_hooks_console_format_scalars),
    velt_common::std_module!(lang_hooks_console_format_typed),
];

/// Is `path` (a canonical std module path) a module of `JSON.stringify`'s replacer function, or of
/// a format string known as the program runs ([`JSON_REPLACE_MODULES`])?
fn json_replace_module(path: &str) -> bool {
    JSON_REPLACE_MODULES.contains(&path)
}

/// Does std root `std` hold module `path` as a file?
fn exists(std: &Path, path: &str) -> bool {
    let rel = path
        .strip_prefix(velt_common::std_modules::CANONICAL_PREFIX)
        .unwrap_or(path);
    vpm::probe::is_file(&std.join(format!("{rel}.velt")))
}

#[cfg(test)]
#[path = "more_tests.rs"]
mod tests;
