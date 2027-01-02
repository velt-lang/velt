//! The compilation pipeline: load → parse → sema → lower → verify → codegen → link.
//! Library-style so `velt build`, `velt run`, `velt test` and tests share it. The pipeline runs on a
//! dedicated thread with a large stack: recursive passes over deeply nested ASTs would overflow the
//! 1 MB Windows main thread.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use velt_common::{std_hooks, Diagnostics, SourceMap};
use velt_sema::hir;
use velt_vir::vir;

use crate::backend::Backend;
use crate::cli::Emit;
use velt_loader as loader;

pub(crate) mod all_std;
pub(crate) mod c_sources;
mod checks;
mod cpu_check;
mod debug_runtime;
mod error_arguments;
mod executable;
mod file_names;
mod for_js;
mod heap_hooks;
mod host_modules;
pub(crate) mod jsx_runtime;
mod last_counted;
mod load_stage;
mod looked;
pub(crate) mod memory;
mod one_cause;
mod one_go;
mod optimize;
mod options;
mod other_release;
mod output;
pub(crate) mod outside;
pub(crate) mod package_program;
mod packages_left_out;
mod pipeline;
mod recover;
mod regex_images;
mod sema_stage;
pub(crate) mod std_known;
mod std_load;
mod std_summary;
pub(crate) mod units_background;
pub(crate) mod units_dir;
pub(crate) mod units_key;
mod units_lowering;
pub(crate) mod units_memory;
mod units_net;
mod units_pay;
mod units_power;
mod verify_stage;
mod vir_key;
pub(crate) use debug_runtime::debug_runtime;
pub(crate) use last_counted::{has_starter, leave_starter, Start, COUNTED_START};
use load_stage::{load_modules, load_stage};
pub(crate) use sema_stage::KeptHandover;
use sema_stage::{check_loaded, sema_stage};
use std_load::load_options;
pub(crate) use std_load::{Served, StdLoad};
mod warm;
pub(crate) use units_pay::{apart as rounds_apart, check_starts};
pub use warm::{between_saves, compile_for_jit_warm, copy_files, DevStart, GONE, MORE, PLACES};
pub(crate) mod stamp;
pub(crate) mod std_cache;
pub(crate) use std_cache::{
    compared_with_library, decline_library, lasting, library_checked, library_file_changed,
    library_is_linked, library_runs, library_waits, pin_library, prebuilt_library_entries,
    prebuilt_library_files, prebuilt_link_library, prebuilt_say_link, prebuilt_ship, prebuilt_warm,
    HookLibrary, NOT_STORED, PREBUILT_SAY,
};
mod timings;

pub use checks::{check, check_for_lint, check_noted, check_with, check_with_modules};
use executable::build_on_current_thread;
pub use file_names::NamesFor;
pub use for_js::load_for_js;
pub(crate) use looked::project_settled;
pub use looked::Looked;
use optimize::{optimize_serving, optimize_stage};
pub use options::{BuildOptions, HostBuild};
pub(crate) use output::library_name;
use output::{codegen_units, link_stage, write_file};
pub use output::{default_dir, run_output, OutputPaths};
pub use outside::check_generator_host;
use pipeline::on_pipeline_thread;

/// What [`check_with`] checks besides [`BuildOptions::input`].
#[derive(Clone, Debug, Default)]
pub struct CheckScope {
    /// The root must define `main` (a package's entry); without it the root may be a library
    /// module (a `main` that is there is validated either way).
    pub require_main: bool,
    /// Further modules checked as library modules in the same run (`velt check` in a package:
    /// every module under `src/` and `tests/`); modules they share are loaded and checked once.
    pub extra_roots: Vec<PathBuf>,
    /// Check every definition of std the loaded modules hold, reached or not (`velt check
    /// --std`).
    pub eager_std: bool,
    /// Check by units (`velt_sema::CheckOptions::units`; `VELT_UNITS` for `velt check`).
    pub units: bool,
    /// A `hookCall` of a prebuilt hook may call its module's object, where the build cache holds
    /// it, instead of loading the module (`std_cache::prebuilt`): builds that link, `velt dev`'s
    /// JIT (in a library it loads) and `velt check`.
    pub prebuilt: bool,
    /// std modules loaded up front (velt_loader `LoadOptions::preload`): those an earlier check
    /// of the program demanded that could not be served in the middle of it ([`sema_stage`]).
    pub preload: Vec<String>,
    /// The program is checked for the `velt dev` JIT (`velt_sema::CheckOptions::jit`).
    pub jit: bool,
    /// A check by units from std's unit on disk, the std it doesn't reach as stubs
    /// (`all_std::load`); one that can't be served so is checked as [`Self::whole`] says.
    pub std_stubs: bool,
    /// Of a check by units (`all_std::for_units`): the scope of the whole-program check it came
    /// from, which checks the program instead when std's unit can't serve it (none on disk for
    /// these std sources, a program that shapes std's unit, `get message()` on an error class).
    /// Only with `VELT_UNITS_MAKE` is such a check made by units, with all of std, keeping std's
    /// unit for the next (`all_std::making`).
    pub whole: Option<Box<CheckScope>>,
    /// Nothing lowers the checked program (`velt check`: `velt_sema::CheckOptions::check_only`).
    pub check_only: bool,
    /// The loaded modules are read after the check ([`check_with_modules`]). Such a check never goes
    /// by units: std's modules may be stubs then, without the items a second look at them needs.
    pub modules_read: bool,
}

/// What a successful build produced.
#[derive(Debug)]
pub enum Artifact {
    /// `--emit vir`: the VIR text (`Display`).
    Vir(String),
    /// `--emit llvm`: the LLVM IR text.
    Llvm(String),
    /// `--emit obj`: the object file.
    Object(PathBuf),
    /// The linked executable.
    Executable(PathBuf),
}

/// Why a build stopped.
#[derive(Debug)]
pub enum BuildError {
    /// Stage errors; they are in [`Session::diagnostics`].
    Diagnostics,
    /// A non-source error (IO, codegen, linker) — printed as `error: <msg>`.
    Failed(String),
    /// Internal compiler error (e.g. VIR verification failed).
    Ice(String),
}

/// State of one compiler invocation: sources, accumulated diagnostics (errors and warnings), timings.
#[derive(Default)]
pub struct Session {
    /// The files of the std modules the program loaded, those loaded during the check included.
    pub std_files: Vec<velt_common::FileId>,
    /// The key std's unit is kept on disk under, found once (`units_key::units_std_key`).
    pub units_key: Option<u64>,
    pub second_look: bool, // A second check for what errors come from (`jsx_runtime`).
    pub checked_twice: bool, // The errors are such a check's too, whose files aren't here.
    /// The packages that are of another release than this velt (`other_release`).
    pub other_releases: Vec<other_release::OtherRelease>,
    /// Can the program's packages be in std's unit, as its last check found?
    pub packages_fit: velt_sema::PackagesFit,
    /// Those of them that may be there, as its last load found them.
    pub(crate) packages: units_pay::packages::Once,
    /// Every std file below the std root, listed once (`all_std::std_files_once`).
    pub std_file_list: all_std::StdList,
    /// The program's text as its load was guessed from it, for the note after its check.
    texts: Option<units_pay::Texts>,
    /// The last load has stubs of the std it doesn't reach (`all_std::load`).
    pub stubbed: bool,
    /// This check, of all of std, keeps what it finds of its functions (`std_known::made`).
    pub make_std_known: bool,
    pub entry_world: bool, // `velt_sema::CheckOptions`
    /// The prebuilt objects a check by units may call ([`sema_stage`]).
    pub(crate) unit_objects: Option<std::sync::Arc<std_cache::Finder>>,
    /// The load of a check by units found no std unit on disk to serve it, and doesn't make one
    /// (`all_std::load`): the check is a whole-program check instead (`CheckScope::whole`), whose
    /// load reports again what that one did. The number of diagnostics before that load.
    pub units_unserved: Option<usize>,
    /// How many errors of a check by units had the program checked again whole (`units_net`).
    pub(crate) whole_again: Option<usize>,
    /// Which of the session's diagnostics the last load of the program reported: a check thrown
    /// away for a load again (`sema_stage`) takes them out, as that load reports them again.
    pub load_reported: std::ops::Range<usize>,
    /// The globals the program's load left out ([`velt_loader::LaterGlobals`]), and those of them
    /// the code its generators wrote uses, which `sema_stage` loads up front.
    pub(crate) later_globals: velt_loader::LaterGlobals,
    pub(crate) globals_wanted: Vec<String>,
    /// All loaded source files.
    pub sm: SourceMap,
    /// Diagnostics from every stage so far.
    pub diagnostics: Diagnostics,
    /// Per-stage wall-clock times.
    pub timings: Vec<(&'static str, Duration)>,
    /// What the process had used when this session started, for the timings of a `velt dev` reload
    /// ([`Session::of_reload`]); nothing for a process's first session.
    pub(crate) before: memory::Before,
    /// The compiler's memory at the end of each stage, printed with `--timings`.
    pub memory: Vec<(&'static str, memory::Reading)>,
    /// When each stage ended and when its data was freed.
    pub lifetimes: memory::Lifetimes,
    /// Breakdown of some stages: `(stage, step, time)` (optimizer passes, codegen steps).
    pub details: Vec<(&'static str, &'static str, Duration)>,
    /// Print [`Session::details`] under their stage (`--timings`).
    pub show_details: bool,
    /// `velt dev`: the counted types of the previous version, which lowering starts from, and
    /// after lowering the new version's (`velt_vir::lower_seeded`). `None`: lowering as always.
    pub counted_seed: Option<velt_vir::CountedSeed>,
    /// Which loaded files came from packages that can supply counted types.
    pub(crate) starter_files: std::collections::BTreeMap<velt_common::FileId, String>,
    /// `velt dev`: what a program lowered whole does with the counted types of its last start
    /// (`last_counted.rs`).
    pub dev_start: DevStart,
    /// `velt dev`: `Some` asks for the checked program's interface summary, which replaces it
    /// (`velt_sema::interface`). `None`: none is made.
    pub interfaces: Option<std::sync::Arc<velt_sema::interface::Summary>>,
    /// `velt dev`: note what the build looks at ([`Session::looked`]). When what the packages come from was
    /// read: the process's start.
    pub looks: Option<std::time::SystemTime>,
    pub looked: Option<Looked>,
    /// The running version's, which a warm reload may change by the edited functions alone.
    pub running: Option<std::sync::Arc<velt_sema::interface::Summary>>,
    /// `velt dev`: keep the check of the program (`velt_sema::KeptCheck`, in [`Session::kept`]),
    /// when it can be kept (dev-warm-front-end.md step 3, "C2").
    pub keep_check: bool,
    /// The room for edits a warm reload's load fits the program's files into (`compile_for_jit_warm`);
    /// without it a build that keeps its check makes new room (velt_loader `EditRoom`).
    pub edit_room: Option<loader::EditRoom>,
    /// The kept check of the last build, owning the program's parsed modules.
    pub kept: Option<velt_sema::KeptCheck>,
    pub(crate) next_load: units_lowering::NextLoad, // What the load before leaves it.
    /// Why a warm reload (`compile_for_jit_warm`) needs the cold front end.
    pub warm_refused: Option<String>,
    /// `velt dev`: the closures of the version before this one, whose numbers this one's keep
    /// (`velt_sema::ClosureNames`); empty for the first.
    pub closures_before: Option<std::sync::Arc<velt_sema::ClosureNames>>,
    /// The save changed literals alone: each closure is the one in its place. For a cold build that a
    /// warm one is compared with.
    pub closures_in_place: bool,
    /// Those of this version, once checked.
    pub closures: Option<std::sync::Arc<velt_sema::ClosureNames>>,
    /// The closures of this version that only give a function of the program another type, each with that
    /// function's name ([`warm::number_closures`]).
    pub stand_for: Vec<(String, String)>,
    /// `velt dev`: keep the lowering of a JIT build ([`Session::kept_lowering`]).
    pub keep_lowering: bool,
    /// The kept lowering (velt_vir `KeptLowering`): a warm reload lowers its edited files into
    /// it ([`Session::splice_files`]).
    pub kept_lowering: Option<velt_vir::KeptLowering>,
    /// A warm reload's edited files, whose functions are lowered into the kept lowering.
    pub splice_files: Option<Vec<velt_common::FileId>>,
    /// The functions and constants that hold another value, where the edit changes values alone.
    pub splice_values: Option<Vec<hir::DefId>>,
    /// A warm reload's program got the numbers of the version before, or why not
    /// (`velt_sema::KeptCheck::align`).
    pub aligned: Option<Result<velt_sema::Aligned, String>>,
    /// Why the kept lowering could not take a warm reload.
    pub splice_refused: Option<String>,
    /// A warm reload changed literals alone: the last version's finished program got the new
    /// ones (`velt_sema::LiteralEdit`).
    pub literals_only: bool,
    /// The last `velt dev` version's optimized program, which a splice changes.
    pub dev_program: Option<vir::Program>,
    /// After how many functions a lowering puts bodies away (`velt_vir::LowerOptions::packs_after`),
    /// where a test asks for another number than `warm`'s or `one_go`'s.
    pub packs_after: Option<usize>,
    /// What the debug pipeline kept of its run over [`Session::dev_program`].
    pub debug_kept: Option<velt_opt::DebugKept>,
    /// What was read of its functions while they were optimized, for the JIT session that takes it
    /// as its first version (`velt_codegen_cl::DevSession::knows`).
    pub dev_read: Vec<Option<velt_codegen_cl::FunctionRead>>,
    /// What a call in an earlier version of this process may still pass.
    pub dev_params: velt_opt::DevParams,
    /// The functions a splice changed in the program the build gives (a JIT reload compares
    /// only those with the running version).
    pub dev_changed: Option<velt_vir::Changed>,
    /// The program being compiled goes to an object function by function (`one_go`), whose code is
    /// then here.
    one_go: bool,
    /// The program is wanted as it was lowered: the optimizer leaves it alone.
    #[cfg(test)]
    lowered_only: bool,
    ready: Option<velt_codegen_cl::Ready>,
    /// The check's kept check and what it borrows, until the driver hands them over.
    pub(crate) pending_kept: Option<KeptHandover>,
    /// The process ends with this build, so what the check of a small program made is left to the system
    /// ([`units_pay::is_large`]): freeing it node by node was 3 % of its build. `velt run` frees it, as it
    /// waits for the program.
    pub ends: bool,
    /// `-v`: say at once that the build waits for another of its output (`std_cache::Place::lock`).
    pub verbose: bool,
    /// Reports the build was asked for (`--report`), printed after the diagnostics.
    pub reports: Vec<String>,
    /// What codegen took from the build cache: `(found, of, what)` ("functions", "codegen
    /// units"); `None` without a cache.
    pub cached: Option<(usize, usize, &'static str)>,
    /// The clang that compiled the LLVM backend's units (its `--version` banner, after zig's version
    /// for zig's clang), for `--timings`.
    pub clang: Option<String>,
    /// Objects of std functions the program links instead of compiling (`std_cache`).
    pub std_objects: Vec<PathBuf>,
    /// What a library gives its host (`--emit lib`).
    library: Option<Vec<String>>,
    /// Lowering also reports the cycle-capable entries (`velt_vir::lower_with_cycle_sites`)
    /// into [`Session::cycle_sites`], their spans in [`Session::sm`]: `velt check --perf`.
    pub want_cycle_sites: bool,
    pub cycle_sites: Vec<velt_vir::CycleSite>,
    /// The prebuilt hook modules' objects the check found and called (`std_cache::prebuilt`).
    pub(crate) prebuilt: Vec<(&'static str, std_cache::Found)>,
    /// This build's turn at its output (`std_cache::Place::lock`), until the build returns.
    pub turn: Option<std::fs::File>,
    /// What the program reaches outside itself (`outside::reaches`), worked out before it is
    /// optimized: for a build that links.
    pub reaches: Option<String>,
    /// What the source generators the build ran read, as build-stamp `file` entries
    /// (`crate::generate`): a changed generator rebuilds the program. The C headers of its
    /// constants and C functions too (`native::read_c_constants`, `native::c_stamp_inputs`).
    pub generator_inputs: Vec<String>,
    /// Which of `generator_inputs` are the files of std's prebuilt hook objects the check found, one range for each
    /// check: what the cache had then ([`Self::read_by_generators`]).
    pub(crate) hook_inputs: Vec<std::ops::Range<usize>>,
    /// The program or a package of it declares generated functions (`crate::generate`; std's own
    /// aside): a check that ends with errors doesn't say in `generator_inputs` what their generators read.
    pub declares_generated: bool,
    /// This builds a source generator host, whose generators must not reach outside the
    /// program (no I/O, clock, randomness or native code: [`check_generator_host`]).
    pub generator_build: bool,
    pub whole_panics: bool, // `velt_sema::CheckOptions`
    /// The build has the program's regular expressions compiled ([`regex_images`]).
    pub regex_images: bool,
    /// What they were compiled to, until the lowering has it.
    pub(crate) patterns_made: Option<String>,
    /// Run no source generator: what would need one is an error ([`BuildOptions::no_generators`]).
    pub no_generators: bool,
    /// The errors source generators gave (also in `diagnostics`): what they reported, and their
    /// failures (`crate::generate::report`). The editor shows these after its own check.
    pub generator_reports: Diagnostics,
    /// The system libraries of the C libraries the program's `declare c` functions name
    /// (`crate::native::c_links`: `sqlite3`, `framework:Accelerate`), set by the check.
    pub c_libs: Vec<String>,
    /// The packages with native code the program allows, and their unsafe code (set by the
    /// check; `velt check` lists them).
    pub native: Vec<crate::native::NativePackage>,
    /// The digests of the C declarations of packages built here that passed the header check,
    /// per package root and library (set by the check; `velt native headers` records them).
    pub c_checked: crate::native::CChecked,
    /// The `declare c const` values read from headers here, for `c-headers.json`; set by the check.
    pub c_constants: crate::native::CConstants,
    /// The `generator_inputs` of the two above.
    pub c_inputs: Vec<String>,
    /// The program or a package of it declares C functions or variables (`native::has_c`); set by the check.
    pub has_c: bool,
    /// The pools' sizes the manifests set, by C library (`vpm::PackageGraph::native_threads`),
    /// which lowering folds into the program's async C calls; set by the check.
    pub native_threads: Vec<(String, usize)>,
    /// The search for std's prebuilt objects, begun beside the load of a program for `velt dev`'s JIT.
    pub(crate) hooks_ahead: Option<std_cache::Ahead>,
}

impl Session {
    /// `generator_inputs` without the files of std's hook objects, each once: two builds of the same sources have the
    /// same, also where the cache had those objects for one of them alone.
    pub(crate) fn read_by_generators(&self) -> Vec<String> {
        let hooks = |i: &usize| self.hook_inputs.iter().any(|r| r.contains(i));
        let read = (self.generator_inputs.iter().enumerate()).filter(|(i, _)| !hooks(i));
        let mut read: Vec<String> = read.map(|(_, line)| line.clone()).collect();
        read.sort_unstable();
        read.dedup();
        read
    }

    /// An empty session.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether any error diagnostic was reported.
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.is_error())
    }

    /// All diagnostics rendered, separated by one blank line (empty if none), and after them, where a
    /// terminal shows it, what is to be said of packages of another release that have errors.
    pub fn render_diagnostics(&self) -> String {
        let said = one_cause::grouped(&self.diagnostics);
        let errors = said.iter().map(|d| d.render(&self.sm));
        let parts: Vec<String> = errors.chain(other_release::said(self)).collect();
        parts.join("\n\n")
    }

    fn record(&mut self, stage: &'static str, start: Instant) {
        self.record_time(stage, start.elapsed());
    }

    /// Record that `stage` took `d`, and the memory at its end for `--timings`.
    pub(crate) fn record_time(&mut self, stage: &'static str, d: Duration) {
        self.timings.push((stage, d));
        self.lifetimes.push(stage);
        if self.show_details {
            self.memory.extend(memory::read().map(|r| (stage, r)));
        }
    }

    /// Record the breakdown `steps` of `stage` (printed under it with `--timings`).
    pub fn record_details(&mut self, stage: &'static str, steps: &[(&'static str, Duration)]) {
        let steps = steps.iter().map(|&(step, d)| (stage, step, d));
        self.details.extend(steps);
    }

    fn stop_if_errors(&self) -> Result<(), BuildError> {
        if self.has_errors() {
            Err(BuildError::Diagnostics)
        } else {
            Ok(())
        }
    }
}

/// The prebuilt hook modules' objects a check of the program may call (`std_cache::prebuilt`):
/// none for a source generator's host, or where `scope` asks for none.
fn prebuilt_finder(
    sess: &Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> Option<std_cache::Finder> {
    match (scope.prebuilt && !sess.generator_build, scope.jit) {
        (false, _) => None,
        (true, false) => std_cache::Finder::for_build(opts),
        (true, true) => std_cache::Finder::for_jit(opts, sess.verbose, sess.hooks_ahead.as_ref()),
    }
}

/// Is the build's target wasm32 (`velt_sema::CheckOptions::wasm32`)?
pub(crate) fn wasm32(opts: &BuildOptions) -> bool {
    (opts.target.as_deref()).is_some_and(|t| t.trim().starts_with("wasm32"))
}

/// Front half of the pipeline: source file → verified VIR. Stops after the first stage with errors.
pub fn compile_to_vir(sess: &mut Session, opts: &BuildOptions) -> Result<vir::Program, BuildError> {
    compile_to_vir_linking(sess, opts, VirFor::Other)
}

/// Where the VIR [`compile_to_vir_linking`] makes goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VirFor {
    /// The link: std functions may be left to the std cache's objects.
    Link,
    /// The JIT in this process (`velt dev`): no link, and C variables by their own names
    /// (`LowerOptions::jit`).
    Jit,
    /// Anything else (a check, a test of the VIR): no link.
    Other,
}

/// [`compile_to_vir`] for `dest`.
fn compile_to_vir_linking(
    sess: &mut Session,
    opts: &BuildOptions,
    dest: VirFor,
) -> Result<vir::Program, BuildError> {
    let mut scope = CheckScope {
        require_main: true,
        prebuilt: dest == VirFor::Link && opts.emit == Emit::Exe || dest == VirFor::Jit,
        jit: dest == VirFor::Jit,
        ..CheckScope::default()
    };
    let whole = scope.clone();
    sess.regex_images = regex_images::wanted(sess, opts, dest);
    sess.hooks_ahead =
        (scope.jit && !sess.generator_build).then(|| std_cache::Ahead::begin(opts, sess.verbose));
    // What a check again starts from: the files and diagnostics from before this one.
    let before = (sess.sm.files().count(), sess.diagnostics.len());
    let loaded = units_lowering::load(sess, opts, dest, &mut scope)?;
    velt_common::stop::has_read(true);
    let units = scope.units;
    let rounds = units_pay::Rounds::count(sess, opts, &scope, &loaded);
    let c_sources = c_sources::begin(sess, opts, dest, &loaded);
    let checked = check_loaded(sess, opts, &scope, loaded, before.1)?;
    c_sources.keep();
    if let Some(rounds) = rounds {
        rounds.note(sess, opts, true);
    }
    if !regex_images::make(sess, &checked)? {
        let why = "its regular expressions are larger compiled than what compiles them";
        sess.regex_images = false;
        return units_lowering::whole_again(sess, opts, dest, &whole, before, why);
    }
    let mut refused = None;
    let lowered = lower_checked(sess, opts, dest, checked, units.then_some(&mut refused));
    match refused {
        Some(why) => units_lowering::whole_again(sess, opts, dest, &whole, before, &why),
        None => lowered,
    }
}

/// Lowering, verification and the optimizer for a checked program (`compile_to_vir_linking`).
/// With `refused`, a program checked by units: a lowering that meets what the check left out
/// sets it to why (`velt_vir::refusing`), and the result is no program.
fn lower_checked(
    sess: &mut Session,
    opts: &BuildOptions,
    dest: VirFor,
    mut checked: hir::Program,
    refused: Option<&mut Option<String>>,
) -> Result<vir::Program, BuildError> {
    warm::number_closures(sess, &mut checked);
    warm::summarize(sess, &checked);
    let patterns_made = match sess.patterns_made.take() {
        Some(made) => Some(made),
        None => regex_images::of(sess, &checked)?,
    };
    let mut hir = memory::Noted::new(Some(Box::new(checked)), "hir freed", &sess.lifetimes);

    let t = Instant::now();
    let std_root = loader::std_root();
    let target = opts.target();
    let line_info = opts.has_line_info();
    // Lowering reads the source map and the counted types while the session lends its kept
    // lowering.
    let sm = std::mem::take(&mut sess.sm);
    let located = pipeline::Located(&sm);
    let last = (hir.as_deref()).and_then(|h| last_counted::LastCounted::of(sess, opts, dest, h));
    let seed_in = sess.counted_seed.take();
    let start = last.as_ref().and_then(|l| l.seed());
    let native_threads = sess.native_threads.clone();
    let asked = std::cell::RefCell::default();
    let names = file_names::FileNames::of(opts);
    let edited = |path: &std::path::Path| names.is_edited(path);
    let lower_opts = velt_vir::LowerOptions {
        source_map: Some(&sm),
        std_root: std_root.as_deref(),
        std_places_short: opts.release && !opts.debug_info && velt_codegen_llvm::is_wasm(&target),
        file_names: Some(&|path| names.name(path)),
        edited_files: match sess.keep_lowering {
            true => Some(&edited),
            false => None,
        },
        debug_as_shown: opts.release,
        // A debug compiler links the debug runtime, which checks that no two tasks use one
        // captured variable's cell (#916); release programs and release compilers skip it. So
        // does a source generator host under either executor: it runs no tasks, so the check would
        // find nothing, and under the executor in Velt its table (std's, #2832) would reach system
        // functions (`check_generator_host`).
        cell_checks: !opts.release && cfg!(debug_assertions) && !sess.generator_build,
        lock_checks: !opts.release && !sess.generator_build,
        // Variables for debuggers in debug builds made for debugging that keep their line
        // information (they refer to its files); release builds with `-g` keep line information
        // only, and their optimizations stay as they are.
        debug_info: !opts.release && opts.debug_vars && line_info,
        debug_std: opts.debug_std || std::env::var_os("VELT_DEBUG_STD").is_some_and(|v| v == "1"),
        target: Some(&target),
        // Generic instances shared by shape: debug builds only, for now (shape-sharing.md).
        shapes: !opts.release,
        // For builds that keep code (#5249), of which there are none yet; `VELT_UNWIND_PADS=1`.
        pads: false,
        no_cpu_extensions: Backend::of_build(opts) == Backend::Cranelift,
        counted_seed: start.or(seed_in.as_ref()),
        jit: dest == VirFor::Jit,
        heap_hooks: heap_hooks::heap_hooks(dest == VirFor::Jit, &target),
        // A native build that links a debug runtime loads std's checking allocator, whose
        // report and check end the program (WebAssembly's hooks are wasi-libc's).
        library: opts.emit.library(),
        heap_checks: debug_runtime() && !velt_codegen_llvm::is_wasm(&target),
        native_threads: &native_threads,
        regex_images: patterns_made.as_deref(),
        cycle_sites: false,
        // A generator host's build prints nothing: its types are not the program's (#3633).
        debug_report: !sess.generator_build,
        // The JIT's program calls it where `velt dev`'s library of lasting modules has it.
        executor_object: match dest {
            VirFor::Jit => lasting::has(std_hooks::prebuilt::EXECUTOR),
            _ => {
                let wasm = velt_codegen_llvm::is_wasm(&target);
                !opts.emit.library() && std_hooks::prebuilt::executor_object(wasm, opts.release)
            }
        },
        entries: false,
        asked: std_cache::asked::wanted().then_some(&asked),
        packs_after: (sess.one_go).then(|| sess.packs_after.unwrap_or(one_go::PACKS_AFTER)),
    };
    let mut dev_opt = None;
    let lower = || -> Result<Result<vir::Program, Vec<velt_common::Diagnostic>>, BuildError> {
        let sites_of = match (sess.want_cycle_sites, hir.as_deref()) {
            (true, Some(hir)) => Some(velt_vir::lower_with_cycle_sites(hir, &lower_opts)),
            _ => None,
        };
        let lowered = match sites_of {
            Some(r) => r.map(|(p, sites)| {
                sess.cycle_sites = sites;
                p
            }),
            None => match warm::lower_kept(sess, &mut hir, &lower_opts, seed_in.is_some()) {
                Ok(Some((p, how))) => {
                    let start = sess.kept_lowering.as_mut().and_then(|k| k.take_start());
                    if let (Some(last), true) = (&last, how == warm::DevOpt::Whole) {
                        // Nothing to start from says that the next is to start from nothing.
                        last.keep(start.unwrap_or_default());
                    }
                    dev_opt = Some(how);
                    Ok(p)
                }
                Ok(None) => match hir.as_deref() {
                    Some(hir) if seed_in.is_some() => {
                        velt_vir::lower_seeded(hir, &lower_opts).map(|(p, seed)| {
                            sess.counted_seed = Some(seed);
                            p
                        })
                    }
                    Some(hir) => match &last {
                        Some(last) => velt_vir::lower_started(hir, &lower_opts).map(|(p, seed)| {
                            last.keep(seed);
                            p
                        }),
                        None => velt_vir::lower_checked(hir, &lower_opts),
                    },
                    None => return Err(BuildError::Ice("no checked program".into())),
                },
                Err(diags) => Err(diags),
            },
        };
        Ok(lowered)
    };
    let lowered = units_lowering::lower(refused.is_some(), lower);
    drop(located);
    sess.sm = sm;
    let lowered = units_lowering::refused(lowered, refused)?;
    // A lowering that gives no counted types (a splice) keeps them.
    if sess.counted_seed.is_none() {
        sess.counted_seed = seed_in;
    }
    let mut program = match lowered {
        Ok(p) => p,
        Err(diags) => {
            sess.diagnostics.extend(diags);
            all_std::settled(sess)?;
            return Err(BuildError::Ice("lowering reported no errors".into()));
        }
    };
    // Lowering's line tables read std files on their first use: one whose read failed stops it.
    all_std::settled(sess)?;
    // A kept lowering holds the program it lowered.
    let kept = sess.kept_lowering.take();
    let lowered_hir = (kept.as_ref().map(|k| k.hir()))
        .or(hir.as_deref())
        .ok_or_else(|| BuildError::Ice("no checked program".into()))?;
    host_modules::check_build(sess, opts, lowered_hir, &program)?;
    sess.kept_lowering = kept;
    // Nothing after lowering reads the HIR: freed before the VIR is verified and optimized.
    if sess.ends {
        std::mem::forget(hir.take());
    } else if !matches!(dev_opt, Some(warm::DevOpt::Done(_))) {
        // (A save frees little, and gives that back once the new code runs: `warm::between_saves`.)
        drop(hir);
        memory::give_back();
    }
    if !line_info && !opts.report_numbers {
        // Panic messages already carry their locations; only debug info needs these.
        program.clear_places();
    }
    sess.record("lower", t);

    // (The arms of the optimizer below that go through `warm::optimize_kept`.)
    let kept = match &dev_opt {
        Some(how) => *how == warm::DevOpt::Whole,
        None => sess.dev_start != DevStart::Not && dest == VirFor::Jit,
    };
    // (`one_go` verifies those it compiles: one that an earlier build compiled was verified then. A debug
    // compiler verifies all of them.)
    let later = kept || (sess.one_go && !cfg!(debug_assertions));
    verify_stage::run(sess, &program, dev_opt.as_ref(), later)?;
    // What each function asked while it was lowered, with its code (`VELT_ASKED`).
    std_cache::asked::write(&program, asked.take()).map_err(BuildError::Failed)?;

    // What runs before std's start-up check of the CPU is compiled for the baseline CPU, and
    // the std cache never serves it compiled for `--cpu` (`velt_vir::start_up`).
    match &dev_opt {
        Some(warm::DevOpt::Done(changed)) => {
            velt_vir::start_up::mark_baseline_changed(&mut program, changed)
        }
        _ => velt_vir::start_up::mark_baseline(&mut program),
    }
    // On WebAssembly too: only the executor's object on a JS host keeps its own writer and panic
    // end (`prebuilt_object::build`); every other object calls the program's.
    if dest == VirFor::Link {
        std_cache::prebuilt_export_calls_out(sess, &mut program);
    }
    // For the stamp. Before the optimizer: what reaches nothing that counts is known by its
    // functions' names (std's writer, a lock's waits, a harness's other files), which the inliner
    // takes away; and before the std cache, whose declarations hide what their functions reach.
    // Set either way: an earlier compile on this session must not leave its answer for this one.
    sess.reaches = (dest == VirFor::Link).then(|| outside::reaches(&program, &sess.prebuilt));
    // The std cache (#1728), around the optimizer. A generator host stays whole:
    // `check_generator_host` looks through its code.
    let std_use = match dest == VirFor::Link && !sess.generator_build {
        true => std_cache::wanted(opts),
        false => std_cache::Use::Off,
    };
    sess.dev_changed = None;
    match dev_opt {
        Some(warm::DevOpt::Done(changed)) => {
            velt_opt::debug_delta_heap_calls(&mut program, &changed.functions);
            sess.dev_changed = Some(changed);
        }
        Some(warm::DevOpt::Whole) => warm::optimize_kept(sess, opts, &mut program)?,
        None if kept => warm::optimize_kept(sess, opts, &mut program)?,
        None => std_cache::stage::optimize(sess, opts, &target, std_use, &mut program)?,
    }
    if let Some(kept) = &mut sess.kept_lowering {
        kept.leave_numbers(&program);
    }
    // The JIT compiles for this machine's CPU, so `baseline` changes nothing there; marked again
    // once the allocator calls are std's hooks (`velt_opt::heap_calls`), a version is marked as
    // a warm reload's, whose kept functions call the hooks already, is.
    if dest == VirFor::Jit {
        match &sess.dev_changed {
            Some(changed) => velt_vir::start_up::mark_baseline_changed(&mut program, changed),
            None => velt_vir::start_up::mark_baseline(&mut program),
        }
    }
    if dest == VirFor::Link {
        std_cache::prebuilt_link(sess, opts, &target, &mut program)?;
    }
    if opts.report_numbers {
        sess.reports.push(crate::numbers_report::render(&program));
        if !line_info {
            program.clear_places();
        }
    }
    Ok(program)
}

/// Full build per `opts.emit`, run on a large-stack thread.
pub fn build(sess: &mut Session, opts: &BuildOptions) -> Result<Artifact, BuildError> {
    let _at_work = crate::build_cache::at_work();
    on_pipeline_thread(sess, |sess| {
        let built = build_on_current_thread(sess, opts);
        // `velt run` goes on to the program, which holds up no build.
        sess.turn = None;
        built
    })
}

/// Source → optimized VIR (no codegen), on a large-stack thread: for the JIT host, and for
/// `velt dev` to check a new version before replacing the running one.
pub fn compile(sess: &mut Session, opts: &BuildOptions) -> Result<vir::Program, BuildError> {
    on_pipeline_thread(sess, |sess| compile_to_vir(sess, opts))
}

/// [`compile`] for the dev JIT, which runs the program in this process: what differs is how it
/// reaches C variables (`velt_vir::LowerOptions::jit`).
pub fn compile_for_jit(
    sess: &mut Session,
    opts: &BuildOptions,
) -> Result<vir::Program, BuildError> {
    on_pipeline_thread(sess, |sess| looked::compile(sess, opts))
}

/// [`compile_for_jit`] with what module resolution looked at, as a stamped build notes it: the
/// inputs of a generator host the JIT runs (`velt __generate-host`), for the program's stamp.
pub fn compile_for_jit_noted(
    sess: &mut Session,
    opts: &BuildOptions,
) -> (Result<vir::Program, BuildError>, vpm::probe::Seen) {
    let mut seen = vpm::probe::Seen::default();
    let program = on_pipeline_thread(sess, |sess| {
        let (program, noted) = vpm::probe::record(|| {
            stamp::note_project(opts);
            compile_to_vir_linking(sess, opts, VirFor::Jit)
        });
        seen = noted;
        program
    });
    (program, seen)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vir_codec_tests;
