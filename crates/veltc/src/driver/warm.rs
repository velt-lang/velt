//! `velt dev`'s warm front end (docs/internals/design/dev-warm-front-end.md step 3): a reload of
//! an edit of function bodies alone, checked from the running version's kept check.

use std::path::{Path, PathBuf};

use std::collections::HashMap as FxHashMap;
use std::time::Instant;

use velt_sema::hir;
use velt_vir::vir;

use super::{
    load_stage, lower_checked, on_pipeline_thread, BuildError, BuildOptions, CheckScope, Session,
    VirFor,
};

/// The name of a "function" a change detection gives for a file whose code is what it was, where comments or
/// blank lines between its definitions changed: only its lines are others.
pub const PLACES: &str = "";

/// What a reload's change detection gives (`compile_for_jit_warm`'s `edited`): each edited
/// function with its file ([`PLACES`] too), or why the edit needs the cold front end.
type Located<'a> = dyn Fn(&Session) -> Result<Vec<(PathBuf, String)>, String> + 'a;

/// A `velt dev` reload of an edit of function bodies alone (`edited`, named as sema names them),
/// from the running version's kept check (`sess.kept`, which stays there) and the source files of
/// the build that made it (`cold_files`) (dev-warm-front-end.md step 3): the program loaded and
/// parsed again, its sema from `kept` (`KeptCheck::reload`), then lowered as usual. `Ok(None)`
/// when the edit needs the cold front end; `sess.warm_refused` says why.
pub fn compile_for_jit_warm(
    sess: &mut Session,
    opts: &BuildOptions,
    cold_files: &velt_common::SourceMap,
    edited: impl Fn(&Session) -> Result<Vec<(PathBuf, String)>, String> + Send,
) -> Result<Option<vir::Program>, BuildError> {
    let Some(kept) = sess.kept.take() else {
        sess.warm_refused = Some("no kept check".into());
        return Ok(None);
    };
    // The kept check moves to the pipeline thread and back (it is not `Sync`). A panic in the
    // warm path (an internal error) takes the cold front end instead, without the kept check,
    // which the panic may have left half-changed: the cold build keeps a new one.
    let (out, kept) = on_pipeline_thread(sess, move |s| {
        let run = std::panic::AssertUnwindSafe(|| warm_inner(s, opts, &kept, cold_files, edited));
        match std::panic::catch_unwind(run) {
            // A body the kept check's unit left out, read by the reload: a released compiler goes on
            // with an empty one, and the program is built cold.
            Ok(_) if velt_sema::left_out_read() => {
                s.warm_refused = Some("a function's body that std's unit left out was read".into());
                Ok((Ok(None), None))
            }
            Ok(out) => Ok((out, Some(kept))),
            Err(panic) => {
                velt_common::ice::take();
                let why = (panic.downcast_ref::<String>().map(String::as_str))
                    .or_else(|| panic.downcast_ref::<&str>().copied())
                    .unwrap_or("a panic");
                s.warm_refused = Some(format!("the warm front end failed: {why}"));
                Ok((Ok(None), None))
            }
        }
    })?;
    sess.kept = kept;
    out
}

fn warm_inner(
    sess: &mut Session,
    opts: &BuildOptions,
    kept: &velt_sema::KeptCheck,
    cold_files: &velt_common::SourceMap,
    edited: impl Fn(&Session) -> Result<Vec<(PathBuf, String)>, String>,
) -> Result<Option<vir::Program>, BuildError> {
    {
        let scope = CheckScope {
            preload: vec![],
            require_main: true,
            extra_roots: vec![],
            eager_std: false,
            units: false,
            prebuilt: false,
            jit: true,
            std_stubs: false,
            whole: None,
            check_only: false,
            modules_read: false,
        };
        let sema_opts = velt_sema::CheckOptions {
            require_main: scope.require_main,
            eager_std: scope.eager_std,
            units: scope.units,
            std_key: None,
            wasm32: super::wasm32(opts),
            jit: scope.jit,
            std_stubs: false,
            check_only: false,
            make_std_known: false,
            entry_world: false,
            ends: false,
        };
        if !crate::native::c_inputs_hold(kept.c_inputs()) {
            sess.warm_refused = Some("a C header changed".into());
            return Ok(None);
        }
        if let Some(file) = super::std_cache::library_file_changed(&kept.library_files) {
            let file = file.display();
            sess.warm_refused = Some(format!("{file}, in std's prebuilt hook library, changed"));
            return Ok(None);
        }
        if super::std_cache::library_waits() && is_small(kept, cold_files) {
            sess.warm_refused = Some("std's prebuilt hook library is there now".into());
            return Ok(None);
        }
        let t = Instant::now();
        // The finished program is the last version's where its lowering is kept to splice into.
        let literals =
            sess.kept_lowering.is_some() && sess.dev_program.is_some() && sess.debug_kept.is_some();
        let said = sess.diagnostics.len();
        let how = (sema_opts, &scope);
        let mut found = reparsed(sess, opts, kept, cold_files, &edited, how, literals);
        if let Fast::Literals(edit, files) = &found {
            let program = (sess.kept_lowering.as_mut())
                .ok_or_else(|| "no lowering kept".to_string())
                .and_then(|l| l.edited(|p| edit.apply(p)));
            let why = match program {
                Ok(program) => {
                    sess.record("sema (warm)", t);
                    sess.literals_only = true;
                    // No interface changed with the literals.
                    if sess.interfaces.is_some() && sess.running.is_some() {
                        sess.interfaces = sess.running.clone();
                    }
                    return lower_warm(sess, opts, kept, *program, (files.clone(), None));
                }
                Err(why) => why,
            };
            // The finished program holds a literal otherwise: made again.
            sess.diagnostics.truncate(said);
            found = reparsed(sess, opts, kept, cold_files, &edited, how, false);
            kept.not_as_literals(why);
        }
        match found {
            Fast::Checked(checked, edited_files, edited) => {
                sess.record("sema (warm)", t);
                return lower_warm(sess, opts, kept, *checked, (edited_files, Some(edited)));
            }
            Fast::Literals(..) => {
                return Err(BuildError::Ice("literals not asked for".into()));
            }
            Fast::Refused(why) => {
                sess.warm_refused = Some(why);
                return Ok(None);
            }
            // Loaded again below, from a session without the files read here.
            Fast::Load => {
                sess.sm = velt_common::SourceMap::new();
                sess.edit_room = Some(velt_loader::EditRoom::of(cold_files));
            }
        }
        let loaded = load_stage(sess, opts, &scope)?;
        // The modules the cold check loaded after the program's load (the std modules it
        // demanded, the generated ones) are the kept check's: their files go into this session
        // as they were, under the same ids, which the kept check's spans name.
        let (paths, files) = (kept.module_paths(), kept.module_files());
        let same_modules = loaded.modules.len() <= paths.len()
            && (loaded.modules.iter().zip(paths.iter().zip(&files)))
                .all(|(m, (p, (f, _)))| m.path == *p && m.file == *f);
        let loaded_files = sess.sm.files().count();
        let same_files = loaded_files <= cold_files.files().count()
            && (sess.sm.files().zip(cold_files.files())).all(|((_, a), (_, b))| a.path == b.path);
        if !same_modules || !same_files {
            sess.warm_refused = Some("the program loads other modules".into());
            return Ok(None);
        }
        for (_, f) in cold_files.files().skip(loaded_files) {
            sess.sm.add_file(f);
        }
        sess.std_files.clone_from(&kept.std_files);
        let t = Instant::now();
        // The edited functions, each named by its module's path.
        let edited = match edited(sess) {
            Ok(files) => files,
            Err(why) => {
                sess.warm_refused = Some(why);
                return Ok(None);
            }
        };
        // An edit names its file as the build does (`dev/edits.rs`).
        let module_of: FxHashMap<&Path, &velt_sema::SourceModule> = (loaded.modules.iter())
            .map(|m| (sess.sm.get(m.file).path.as_path(), m))
            .collect();
        let mut named = vec![];
        let mut edited_files = vec![];
        for (file, name) in edited {
            let Some(m) = module_of.get(file.as_path()) else {
                sess.warm_refused = Some(format!("{} is not a module", file.display()));
                return Ok(None);
            };
            // (None: only the lines of the file are others.)
            if name != PLACES {
                named.push((m.path.clone(), name));
            }
            if !edited_files.contains(&m.file) {
                edited_files.push(m.file);
            }
        }
        let edited = named;
        let again: Vec<_> = (loaded.modules.iter().enumerate())
            .filter(|(_, m)| edited_files.contains(&m.file))
            .map(|(i, m)| (i, &*m.ast))
            .collect();
        if !crate::native::trust_holds(&again, &loaded.modules, &sess.sm, opts.packages.as_ref()) {
            sess.warm_refused = Some(UNSAFE_CODE.into());
            return Ok(None);
        }
        let checked = match kept.reload(&loaded.modules, loaded.root, &edited, sema_opts) {
            Ok((p, diags)) => {
                // What the cold front end would report: the warnings of the code the edit left
                // alone, printed again on every reload.
                sess.diagnostics.extend(diags);
                super::error_arguments::settle(sess, opts);
                *p
            }
            Err(why) => {
                sess.warm_refused = Some(why);
                return Ok(None);
            }
        };
        sess.record("sema (warm)", t);
        lower_warm(sess, opts, kept, checked, (edited_files, Some(edited)))
    }
}

/// Gives the closures of `checked` the numbers they had in the version before
/// (`Session::closures_before`), once.
pub(super) fn number_closures(sess: &mut Session, checked: &mut hir::Program) {
    if sess.closures.is_some() {
        return;
    }
    if let Some(before) = &sess.closures_before {
        let t = Instant::now();
        sess.closures = Some(
            before
                .renumber(checked, &sess.sm, sess.closures_in_place)
                .into(),
        );
        sess.record("closures", t);
    }
}

/// Gives `checked`, what `kept` made of the save, the numbers of the version whose lowering is kept, which goes by
/// them.
fn align_numbers(
    sess: &mut Session,
    kept: &velt_sema::KeptCheck,
    checked: &mut hir::Program,
    files: &[velt_common::FileId],
) {
    let Some(before) = &sess.kept_lowering else {
        return;
    };
    let t = Instant::now();
    let done = kept.align((before.hir(), before.types()), checked, files);
    // Without them its numbers say nothing of the version before.
    if let Ok(velt_sema::Aligned {
        apart: Some(why), ..
    })
    | Err(why) = &done
    {
        sess.splice_refused = Some(why.clone());
        sess.kept_lowering = None;
    }
    sess.aligned = Some(done);
    sess.record("numbers", t);
}

/// The interface summary of `checked`, where the session asks for one and has none yet.
pub(super) fn summarize(sess: &mut Session, checked: &hir::Program) {
    if (sess.interfaces.as_ref()).is_some_and(|s| **s == Default::default()) {
        let t = Instant::now();
        let same = (sess.kept_lowering.as_ref()).and_then(|k| k.same_interfaces(checked));
        let of = || velt_sema::interface::Summary::of(checked).into();
        sess.interfaces = Some(same.unwrap_or_else(of));
        sess.record("interfaces", t);
    }
}

/// Does the warm check of an edit of the bodies `edited` (module and name) differ from the running
/// version in more than those functions: a fact of the whole program, or the interface of another
/// function? Then the save is checked cold (`sess.warm_refused`). An edit seldom does that, and the
/// warm check, whose passes read what the bodies' checks left them, seldom is wrong; where it was,
/// such a fact had changed.
fn other_interfaces(
    sess: &mut Session,
    checked: &hir::Program,
    edited: &[(String, String)],
) -> bool {
    summarize(sess, checked);
    let (Some(running), Some(now)) = (&sess.running, &sess.interfaces) else {
        return false;
    };
    let edited: Vec<&str> = edited.iter().map(|(_, name)| name.as_str()).collect();
    let mut left = running.changes(now);
    // (Std's code that this version is the first to reach was checked with it, and lowering asks for itself
    // what it was told isn't there.)
    left.retain(|c| !c.is_in(&edited) && !c.is_undeclared());
    let Some(first) = left.first() else {
        return false;
    };
    sess.warm_refused = Some(format!("the edit changes {first}"));
    true
}

/// Lowers the program `checked` of a warm reload that edited the bodies `edited` of `files` (`None`:
/// their literals alone) into the kept lowering, which then holds the version `kept` compares the
/// next save with.
fn lower_warm(
    sess: &mut Session,
    opts: &BuildOptions,
    kept: &velt_sema::KeptCheck,
    mut checked: hir::Program,
    (files, edited): (Vec<velt_common::FileId>, Option<Vec<(String, String)>>),
) -> Result<Option<vir::Program>, BuildError> {
    match (&edited, &sess.closures_before) {
        // The last version's program, whose closures have their numbers.
        (None, Some(before)) => {
            let Some(names) = before.with_literals(&checked, &sess.sm, &files) else {
                sess.warm_refused = Some("closures that differ in a literal changed places".into());
                sess.kept_lowering = None;
                return Ok(None);
            };
            sess.closures = Some(names.into());
        }
        _ => {
            number_closures(sess, &mut checked);
            if edited.is_some() {
                align_numbers(sess, kept, &mut checked, &files);
            }
        }
    }
    if edited.is_some_and(|edited| other_interfaces(sess, &checked, &edited)) {
        return Ok(None);
    }
    if let Err(why) = super::sema_stage::c_libraries(sess, opts, &checked) {
        sess.warm_refused = Some(why);
        return Ok(None);
    }
    sess.splice_files = Some(files);
    sess.keep_lowering = true;
    let lowered = lower_checked(sess, opts, VirFor::Jit, checked, None);
    let lowered = warm_lowered(sess, lowered)?;
    if lowered.is_some() {
        kept.taken();
    }
    Ok(lowered)
}

/// The warm path's lowering, or the cold front end when it failed: an internal error there (a
/// VIR verification failure, say) is the warm path's, and the save is built cold instead, which
/// reports the program's own errors if it has any. What the warm path kept goes with it.
fn warm_lowered(
    sess: &mut Session,
    lowered: Result<vir::Program, BuildError>,
) -> Result<Option<vir::Program>, BuildError> {
    let why = match lowered {
        Ok(program) => return Ok(Some(program)),
        Err(BuildError::Ice(message)) => message,
        Err(BuildError::Failed(message)) => message,
        Err(BuildError::Diagnostics) => sess.render_diagnostics(),
    };
    // The first line: an internal error's message is followed by the whole program.
    let first = why.lines().next().unwrap_or_default();
    sess.warm_refused = Some(format!("lowering failed on the warm path: {first}"));
    sess.kept_lowering = None;
    sess.dev_program = None;
    sess.debug_kept = None;
    Ok(None)
}

/// Is the program's own code (std's files left out) so little that a cold check is quick? One is made
/// of an edit that could be checked warm, once, for what only a cold check looks for
/// (`std_cache/prebuilt_jit.rs` "Warm reloads").
fn is_small(kept: &velt_sema::KeptCheck, files: &velt_common::SourceMap) -> bool {
    const SMALL: usize = 100_000;
    let own = files.files().filter(|(id, _)| !kept.std_files.contains(id));
    own.map(|(_, f)| f.text().len()).sum::<usize>() < SMALL
}

/// A copy of a build's source files, under the same ids (`compile_for_jit_warm`'s `cold_files`).
pub fn copy_files(sm: &velt_common::SourceMap) -> velt_common::SourceMap {
    let mut copy = velt_common::SourceMap::new();
    for (_, f) in sm.files() {
        copy.add_file(f);
    }
    copy
}

/// What a whole lowering of `velt dev` does with the counted types kept for its starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DevStart {
    /// It isn't one: nothing.
    #[default]
    Not,
    /// The first version of a start: it begins with those the last one left, and leaves its own.
    First,
    /// A version of the running program, which begins with those of the version before: it leaves its
    /// own, as a restart is a start too.
    Next,
}

/// What a lowering for `velt dev` ([`lower_kept`]) leaves to the optimizer.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum DevOpt {
    /// The whole program, for the debug pipeline to optimize and keep
    /// (`velt_opt::optimize_debug_kept`, `Session::debug_kept`).
    Whole,
    /// Nothing: the last version's program with the spliced functions optimized, and what of it is new.
    Done(velt_vir::Changed),
}

/// What a reload leaves for after its answer, when nobody waits: the copy of the kept check for the
/// next one, the checked programs it is done with to drop, and the compiled program's bodies to put
/// away (`velt_vir::vir::Packed`). On a thread with the compiler's
/// stack: copying and dropping go down a program's expressions as deep as they nest.
pub fn between_saves(
    kept: Option<&mut velt_sema::KeptCheck>,
    lowering: Option<&mut velt_vir::KeptLowering>,
    program: Option<&mut (vir::Program, velt_opt::DebugKept)>,
    waiting: &velt_sema::Waiting,
) {
    let work = || {
        if let Some(lowering) = lowering {
            lowering.settle();
        }
        if let Some(kept) = kept {
            kept.prepare(waiting);
        }
        if let Some((program, kept)) = program {
            kept.pack(program, waiting);
        }
        // What the reload and the making of these freed: the process keeps running.
        if !waiting.load(std::sync::atomic::Ordering::Relaxed) {
            super::memory::give_back();
        }
    };
    // Without a thread the next reload does it.
    let _ = std::thread::scope(|s| {
        (std::thread::Builder::new().name("velt-between-saves".into()))
            .stack_size(super::pipeline::PIPELINE_STACK_BYTES)
            .spawn_scoped(s, work)
            .map(|t| t.join())
    });
}

/// Lowering for `velt dev` (dev-warm-front-end.md step 3 "E"): a warm reload's program into the
/// kept lowering (`Session::splice_files`), applied to the last version's optimized program
/// (`Session::dev_program`), whose changed functions alone are optimized; or a program lowered
/// and kept (`Session::keep_lowering`, seeded builds only), which then holds it. `None`: lower
/// as usual, `hir` left in place.
pub(super) fn lower_kept(
    sess: &mut Session,
    hir: &mut Option<Box<hir::Program>>,
    lower_opts: &velt_vir::LowerOptions,
    seeded: bool,
) -> Result<Option<(vir::Program, DevOpt)>, Vec<velt_common::Diagnostic>> {
    let ready = sess.dev_program.is_some() && sess.debug_kept.is_some();
    if let Some((files, kept)) = (sess.splice_files.take()).zip(sess.kept_lowering.take()) {
        if let Some(program) = hir.take_if(|_| ready) {
            match kept.splice(program, sess.interfaces.clone(), &files, lower_opts) {
                Ok((delta, kept)) => match apply(sess, delta) {
                    Ok((p, changed)) => {
                        sess.counted_seed = Some(kept.seed().clone());
                        sess.kept_lowering = Some(kept);
                        return Ok(Some((p, DevOpt::Done(changed))));
                    }
                    // The spliced program lowered whole instead.
                    Err(why) => {
                        sess.splice_refused = Some(why);
                        *hir = Some(kept.into_hir());
                    }
                },
                Err((why, program)) => {
                    sess.splice_refused = Some(why);
                    *hir = Some(program);
                }
            }
        } else if !ready {
            let why = "the save before failed, and the program's code was not kept";
            sess.splice_refused = Some(why.into());
        }
    }
    sess.dev_program = None;
    sess.debug_kept = None;
    if !sess.keep_lowering || !seeded {
        return Ok(None);
    }
    let Some(program) = hir.take() else {
        return Ok(None);
    };
    let lower_opts = velt_vir::LowerOptions {
        packs_after: Some(sess.packs_after.unwrap_or(PACKS_AFTER)),
        ..*lower_opts
    };
    let (p, seed, kept) = velt_vir::KeptLowering::lower(program, &lower_opts)?;
    sess.counted_seed = Some(seed);
    sess.kept_lowering = Some(kept.with_interfaces(sess.interfaces.clone()));
    Ok(Some((p, DevOpt::Whole)))
}

/// The functions of a program for `velt dev` whose bodies stay as they are built, before the others'
/// are put away: a small program is spared the work.
const PACKS_AFTER: usize = 256;

/// `delta` applied to the last version's program, its changed functions optimized
/// (`velt_opt::optimize_debug_delta`); why not when the optimizer refuses.
fn apply(
    sess: &mut Session,
    delta: velt_vir::Delta,
) -> Result<(vir::Program, velt_vir::Changed), String> {
    let (Some(mut program), Some(mut kept)) = (sess.dev_program.take(), sess.debug_kept.take())
    else {
        return Err("no program kept".into());
    };
    let changed = delta.apply(&mut program)?;
    let t = Instant::now();
    let mut passes = velt_opt::PassTimings::new();
    velt_opt::optimize_debug_delta(
        &mut program,
        &mut kept,
        &changed,
        &mut passes,
        &mut sess.dev_params,
    )?;
    sess.record("optimize", t);
    sess.record_details("optimize", passes.entries());
    sess.debug_kept = Some(kept);
    Ok((program, changed))
}

/// The debug pipeline over a program lowered and kept for `velt dev`, keeping what it learns
/// (`Session::debug_kept`). A velt with debug assertions checks what the passes made here, where an
/// error is theirs; every other leaves that to the session that takes the program
/// (`DevSession::load_timed` and `reload_timed` check all of it).
pub(super) fn optimize_kept(
    sess: &mut Session,
    program: &mut vir::Program,
) -> Result<(), BuildError> {
    let t = Instant::now();
    let mut passes = velt_opt::PassTimings::new();
    let kept = velt_opt::optimize_debug_kept(
        program,
        &mut passes,
        &mut sess.dev_params,
        velt_codegen_cl::reader,
    );
    let (kept, read) = kept.map_err(|errs| super::verify_stage::wrong(&errs))?;
    (sess.debug_kept, sess.dev_read) = (Some(kept), read);
    let verify_start = Instant::now();
    let verified = match cfg!(debug_assertions) {
        true => velt_vir::verify(program),
        false => Ok(()),
    };
    let mut steps = passes.entries().to_vec();
    steps.push(("verify", verify_start.elapsed()));
    sess.record("optimize", t);
    sess.record_details("optimize", &steps);
    verified.map_err(|errs| {
        BuildError::Ice(format!(
            "VIR verification failed after optimization:\n  {}",
            errs.join("\n  ")
        ))
    })
}

/// What a reload goes on loading std's modules with (`KeptCheck::later`): the first check's load, and the
/// files of the modules that reloads were the first to need, after those of the first check.
pub(super) struct Later {
    state: velt_loader::LoadState,
    files: velt_common::SourceMap,
}

impl Later {
    pub(super) fn of(state: velt_loader::LoadState) -> Later {
        Later {
            state,
            files: velt_common::SourceMap::new(),
        }
    }
}

/// The edit breaks a rule of unsafe code (`native::check_trust`): the cold front end reports it.
const UNSAFE_CODE: &str = "the edit has unsafe code that needs a look";

/// What [`reparsed`] made of a reload.
enum Fast {
    /// The program checked, the files of its edited functions, and those by module and name.
    Checked(
        Box<hir::Program>,
        Vec<velt_common::FileId>,
        Vec<(String, String)>,
    ),
    /// An edit of literals alone, and the files it is in.
    Literals(velt_sema::LiteralEdit, Vec<velt_common::FileId>),
    /// Not a reload the kept check takes: why.
    Refused(String),
    /// The program is to be loaded again (a file this way cannot parse as the load would).
    Load,
}

/// The globals the modules of files `edited`, parsed again, are the first of the program to name.
fn globals_used(
    sess: &Session,
    state: &velt_loader::LoadState,
    modules: &[velt_sema::SourceModule],
    edited: &[(velt_common::FileId, &velt_syntax::ast::Module)],
) -> Vec<String> {
    let texts: Vec<_> = (edited.iter())
        .map(|&(id, ast)| (sess.sm.get(id).text(), ast))
        .collect();
    state.globals_used(modules, &texts, &sess.sm)
}

/// A warm reload without loading the program again: the kept build's files (`cold_files`), the
/// program's own read again, those whose text changed parsed again (`velt_loader::reparse`)
/// into the modules the kept check was given (`KeptCheck::reload_reparsed`). `literals`: an edit
/// of literals alone gives what it changes.
fn reparsed(
    sess: &mut Session,
    opts: &BuildOptions,
    kept: &velt_sema::KeptCheck,
    cold_files: &velt_common::SourceMap,
    edited: &Located<'_>,
    (sema_opts, scope): (velt_sema::CheckOptions, &CheckScope),
    literals: bool,
) -> Fast {
    let (paths, files) = (kept.module_paths(), kept.module_files());
    let Some(root) = paths.iter().position(|p| *p == "main") else {
        return Fast::Load;
    };
    // The module of each file of the program's own (not std's, not generated).
    let mut module_of: FxHashMap<velt_common::FileId, usize> = FxHashMap::new();
    for (i, (file, std)) in files.iter().enumerate() {
        let generated = paths[i].starts_with("<generated>");
        if !*std && !generated && kept.parsed_module(i).is_some() {
            module_of.insert(*file, i);
        }
    }
    let mut sm = velt_common::SourceMap::new();
    let room = velt_loader::EditRoom::of(cold_files);
    let mut changed = vec![];
    for (id, f) in cold_files.files() {
        // Only the program's own modules are read again; the others are kept as they were.
        if !module_of.contains_key(&id) {
            sm.add_file(f);
            continue;
        }
        let Ok(now) = std::fs::read_to_string(&f.path) else {
            return Fast::Load;
        };
        if f.is_written(&now) {
            sm.add_file(f);
            continue;
        }
        changed.push(id);
        // A body that outgrew its room moves what follows it, which the kept check refuses.
        room.add(&mut sm, &f.path, now);
    }
    // Those that reloads before this one loaded stand after the first check's, as they did then.
    let mut kept_later = kept.later.borrow_mut();
    let mut later = kept_later.as_mut().and_then(|l| l.downcast_mut::<Later>());
    sess.std_files.clone_from(&kept.std_files);
    for (_, f) in later.iter().flat_map(|l| l.files.files()) {
        sess.std_files.push(sm.add_file(f));
    }
    sess.sm = sm;
    let located = match edited(sess) {
        Ok(found) => found,
        Err(why) => return Fast::Refused(why),
    };
    // An edit names its file as the build does (`dev/edits.rs`).
    let by_path: FxHashMap<&Path, velt_common::FileId> = (module_of.keys())
        .map(|&id| (sess.sm.get(id).path.as_path(), id))
        .collect();
    let mut named = vec![];
    let mut edited_files = vec![];
    for (file, name) in located {
        let found = by_path.get(file.as_path());
        let Some((id, &m)) = found.and_then(|&id| Some((id, module_of.get(&id)?))) else {
            return Fast::Load;
        };
        // (None: only the lines of the file are others.)
        if name != PLACES {
            named.push((paths[m].to_string(), name));
        }
        if !edited_files.contains(&id) {
            edited_files.push(id);
        }
    }
    let mut replaced = vec![];
    let written = changed.clone();
    // The load's warnings, those of the files parsed again as they are now.
    let mut said = kept.load_said.clone();
    for id in changed {
        let Some(&m) = module_of.get(&id) else {
            return Fast::Load;
        };
        let path = sess.sm.get(id).path.clone();
        let main = paths[m] == "main";
        // The file's previous text parses this way to the module the load made of it.
        let before = velt_loader::reparse(&path, id, cold_files.get(id).text(), main);
        let before = before.map(|(ast, _)| ast);
        let loaded = kept.parsed_module(m).map(|m| &m.ast);
        if before.is_none() || format!("{before:?}") != format!("{:?}", loaded) {
            return Fast::Load;
        }
        let Some((ast, now)) = velt_loader::reparse(&path, id, sess.sm.get(id).text(), main) else {
            return Fast::Load;
        };
        let file = |d: &velt_common::Diagnostic| d.labels.first().map(|l| l.span.file);
        said.retain(|d| file(d) != Some(id));
        let at = (said.iter().position(|d| file(d) > Some(id))).unwrap_or(said.len());
        said.splice(at..at, now);
        replaced.push((m, ast));
    }
    let again: Vec<_> = replaced.iter().map(|(m, ast)| (*m, ast)).collect();
    let Some(modules) = kept.parsed_modules() else {
        return Fast::Load;
    };
    if !crate::native::trust_holds(&again, modules, &sess.sm, opts.packages.as_ref()) {
        return Fast::Refused(UNSAFE_CODE.into());
    }
    let globals = match &later {
        Some(later) => {
            let texts: Vec<_> = (again.iter()).map(|&(m, ast)| (files[m].0, ast)).collect();
            globals_used(sess, &later.state, modules, &texts)
        }
        None => vec![],
    };
    let had = sess.sm.files().count();
    let own = super::std_cache::prebuilt_library_files(&kept.library_files);
    let out = {
        let shared = later.as_mut().map(|l| {
            let base = (&mut l.state, modules);
            let more = super::StdLoad::new(base, false, (opts, scope), (None, None));
            std::sync::Mutex::new((&mut *sess, more))
        });
        let serve = |demanded: &[String]| {
            let mut guard = shared.as_ref()?.lock().ok()?;
            let (sess, more) = &mut *guard;
            let batch = more.serve(sess, demanded);
            // The library `velt dev` runs has the module, and its state, already.
            let runs = |m: &velt_sema::SourceModule| own.contains(&sess.sm.get(m.file).path);
            Some(match batch.modules.iter().any(runs) {
                true => velt_sema::StdBatch {
                    refused: demanded.to_vec(),
                    ..Default::default()
                },
                false => batch,
            })
        };
        let load = (shared.is_some()).then_some(velt_sema::Late {
            run: &serve,
            globals: &globals,
        });
        kept.reload_reparsed(replaced, root, &named, (sema_opts, load), literals)
    };
    // The kept check has them from here on, whatever came of this reload.
    let new: Vec<_> = sess.sm.files().skip(had).collect();
    if let Some(later) = later {
        let more = !new.is_empty();
        for (id, f) in new {
            later.files.add_file(f);
            sess.std_files.push(id);
        }
        // One of them may bring a conditional global with it, which the code was checked without.
        let parsed = |id: &velt_common::FileId| {
            let (file, main) = (
                sess.sm.get(*id),
                module_of.get(id).map(|&m| paths[m] == "main"),
            );
            let parsed = velt_loader::reparse(&file.path, *id, file.text(), main?);
            Some((*id, parsed?.0))
        };
        let again: Vec<_> = match more {
            true => written.iter().filter_map(parsed).collect(),
            false => vec![],
        };
        let again: Vec<_> = again.iter().map(|(id, ast)| (*id, ast)).collect();
        if more && globals_used(sess, &later.state, modules, &again) != globals {
            drop(kept_later);
            return reparsed(
                sess,
                opts,
                kept,
                cold_files,
                edited,
                (sema_opts, scope),
                literals,
            );
        }
    }
    match out {
        Ok(velt_sema::Reloaded::Literals(edit, diags)) => {
            sess.diagnostics.extend(said);
            sess.diagnostics.extend(diags);
            super::error_arguments::settle(sess, opts);
            Fast::Literals(edit, edited_files)
        }
        Ok(velt_sema::Reloaded::Program(checked, diags)) => {
            // The warnings of the load and of the code the edit left alone, as the cold front end
            // reports them.
            sess.diagnostics.extend(said);
            sess.diagnostics.extend(diags);
            super::error_arguments::settle(sess, opts);
            Fast::Checked(checked, edited_files, named)
        }
        Err(why) => Fast::Refused(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An internal error on the warm path (a VIR verification failure) is the warm path's: the
    /// save is built cold, and the reason given is its first line, not the program it dumps.
    #[test]
    fn an_internal_error_on_the_warm_path_builds_cold() {
        let mut sess = Session::new();
        let failed = Err(BuildError::Ice(
            "VIR verification failed: fn#2 _V3run bb1\nfn#0 …\nfn#1 …".into(),
        ));
        assert!(matches!(warm_lowered(&mut sess, failed), Ok(None)));
        let why = sess.warm_refused.take().unwrap_or_default();
        assert!(why.contains("VIR verification failed"), "{why}");
        assert!(!why.contains('\n'), "{why}");
    }
}
