//! The type check of a loaded program ([`sema_stage`]), checked again with the std modules it
//! demanded that could not be served in the middle of it loaded up front, and the native
//! declarations checked against their libraries.

use std::collections::BTreeSet;

use velt_loader as loader;
use velt_sema::hir;

use super::packages_left_out::LeftOut;
use super::units_background::Lacks;
use super::units_lowering::lacks;
use super::units_net::Doubted;
use super::{
    load_modules, prebuilt_finder, std_cache, std_summary, units_key, BuildError, BuildOptions,
    CheckScope, Session, StdLoad,
};

/// Type-check the loaded program (and the native declarations against their libraries).
///
/// A std module the check demands that can't be added in the middle of it (velt_loader's (a1)
/// rule: the TLS client and server, docs/internals/design/lazy-std.md "Loading on demand") is
/// refused there; the check is then thrown away and the program loaded again with that module up
/// front ([`CheckScope::preload`]) and checked again, once per such demand. So a module that is
/// not served in place still loads only in the programs whose live code reaches it. The same for
/// a global only generated code uses ([`Session::globals_wanted`]).
pub(super) fn sema_stage(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
    loaded: &mut loader::Loaded,
) -> Result<hir::Program, BuildError> {
    let _programs = sess.generator_build.then(velt_sema::ProgramsMiss::aside);
    let mut scope = std::borrow::Cow::Borrowed(scope);
    // The files the session had before the program's load, which a load again keeps.
    let before_load = (loaded.modules.iter()).map(|m| m.file.0).min().unwrap_or(0);
    // The errors of a check by units that a whole one has to have too.
    let mut doubted: Option<Doubted> = None;
    let noted = LeftOut::of(sess, opts, &scope);
    // A generator host checks the generator itself, even when it comes from a package
    // the outer check keeps with std. Only std is prepared for the host.
    let mut left_out = sess.generator_build || noted.left_out();
    loop {
        let mut again = false;
        let mut diags_before = sess.diagnostics.len();
        // A check by units that std's unit can't serve, from its load (no unit on disk for these
        // std sources) or from the check (`velt_sema::take_stubs_refused`: a program that shapes
        // std's unit, `get message()` on an error class): checked again whole-program, or with
        // all of std when it makes std's unit (`all_std::unserved`). What that load reported, the
        // load again reports.
        let (hir, refused, unserved) = match sess.units_unserved.take() {
            Some(n) => {
                diags_before = n;
                (None, vec![], true)
            }
            None => {
                let stored = stored(sess, opts, loaded);
                say_kept_out(opts, stored.as_ref(), left_out);
                let packages = velt_sema::UnitPackages::of_check(stored, left_out);
                let (hir, refused) = sema_once(sess, opts, &scope, loaded);
                let next = packages.left_out_next();
                again = next != velt_sema::UnitPackagesAgain::No && scope.units;
                noted.after(next, left_out);
                (hir, refused, scope.units && velt_sema::take_stubs_refused())
            }
        };
        // `units_background`'s maker asked for the unit with the packages, and has it or not.
        if velt_sema::makes_only_packages() && !unserved && (again || refused.is_empty()) {
            return Err(BuildError::Failed("only the packages' unit is made".into()));
        }
        // The packages' unit is not this program's (velt_sema `units::at`): the same load, checked
        // once more over std's unit alone, as every check of the program from here on.
        if again && !unserved {
            left_out = true;
            sess.diagnostics.truncate(diags_before);
            sess.pending_kept = None;
            sess.globals_wanted.clear();
            continue;
        }
        let globals = std::mem::take(&mut sess.globals_wanted);
        let fresh: Vec<String> = (refused.into_iter().chain(globals))
            .filter(|p| !scope.preload.contains(p))
            .collect();
        // Checked again whole for errors of a check by units, once: that scope is by no unit.
        let late = match fresh.is_empty() && !unserved {
            true => Doubted::of(sess, &scope, diags_before),
            false => None,
        };
        if fresh.is_empty() && !unserved && late.is_none() {
            if let Some(doubted) = doubted {
                doubted.settle(sess, diags_before);
            }
            if let Some(missed) = velt_sema::take_missed_packages() {
                if opts.target.is_none() && !scope.jit && !sess.generator_build {
                    super::units_background::want_packages(&opts.input, missed);
                }
            }
            if hir.is_none() {
                super::jsx_runtime::settle(sess, opts, &scope, loaded);
            }
            return finish_sema(sess, opts, hir);
        }
        let unserved = unserved || late.is_some();
        doubted = late.or(doubted);
        // What the thrown-away check reported, or kept, is not the program's; what its load
        // reported, the load below reports again.
        sess.diagnostics.truncate(diags_before);
        let load = std::mem::take(&mut sess.load_reported);
        let end = load.end.min(sess.diagnostics.len());
        sess.diagnostics.drain(load.start.min(end)..end);
        sess.pending_kept = None;
        if unserved {
            if let Some(missed) = velt_sema::take_missed_unit() {
                lacks(opts, &scope, sess.units_key, Lacks::Unit(missed));
            }
            let instead = super::all_std::unserved(&scope, opts)?;
            *scope.to_mut() = instead;
        }
        scope.to_mut().preload.extend(fresh);
        // The load again numbers its files as the first one did: what the check makes without a
        // file of its own (`Span::DUMMY`, file 0) stays in the first std module.
        sess.load_again(loaded, before_load as usize);
        *loaded = load_modules(sess, opts, &scope)?;
        super::all_std::settled(sess)?;
    }
}

/// The packages that may be in std's unit, of a program whose files are `loaded`
/// (`vpm::PackageGraph::stored`).
fn stored(
    sess: &Session,
    opts: &BuildOptions,
    loaded: &loader::Loaded,
) -> Option<BTreeSet<String>> {
    let graph = opts.packages.as_ref()?;
    if !velt_sema::units_packages_asked() {
        return None;
    }
    let files = (loaded.modules.iter())
        .filter(|m| m.package.is_some())
        .map(|m| sess.sm.get(m.file));
    let files: Vec<_> = files.map(|f| (f.path.as_path(), f.text())).collect();
    Some(graph.stored(&files))
}

/// Tells of each package that has the name of a tested one why it is checked with the program, where
/// packages may be in std's unit (`VELT_UNITS_SAY`).
fn say_kept_out(opts: &BuildOptions, stored: Option<&BTreeSet<String>>, left_out: bool) {
    let (Some(graph), Some(stored)) = (&opts.packages, stored) else {
        return;
    };
    if left_out || !velt_sema::units_packages_asked() {
        return;
    }
    for (name, why) in graph.kept_out(stored) {
        velt_sema::units_say(format_args!("`{name}` is checked with the program: {why}"));
    }
}

/// One check of [`sema_stage`]: the program, and the std modules it demanded that could not be
/// served in place.
fn sema_once(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
    loaded: &mut loader::Loaded,
) -> (Option<hir::Program>, Vec<String>) {
    let sema_opts = velt_sema::CheckOptions {
        require_main: scope.require_main,
        eager_std: scope.eager_std,
        units: scope.units,
        std_key: units_key::units_std_key(sess, scope, loaded),
        wasm32: super::wasm32(opts),
        jit: scope.jit,
        supervised: scope.jit || opts.supervised,
        std_stubs: sess.stubbed,
        check_only: scope.check_only,
        make_std_known: sess.make_std_known,
        entry_world: sess.entry_world,
        ends: sess.ends,
        library: opts.emit.library(),
    };
    let packages = opts.packages.as_ref();
    sess.no_generators |= opts.no_generators;
    // With `VELT_EAGER_STD` the executor's modules are still served on demand
    // (`StdLoad::serve`); `velt check --std` loads everything up front.
    let demands = !scope.eager_std;
    let generator_build = sess.generator_build;
    sess.later_globals = loaded.later.clone();
    let mut finder = prebuilt_finder(sess, opts, scope);
    let known = super::std_known::open(sess, scope, (&loaded.state, &loaded.modules));
    // A check by units has all of std: it asks only for what the objects define.
    let print = sess.std_file_list.known().and_then(|l| l.print.clone());
    if let (true, Some(finder), Some(print)) = (scope.units && !demands, &mut finder, print) {
        finder.of_std(&print);
    }
    let (finder, of_unit) = match scope.units && !demands {
        true => (None, finder.map(std::sync::Arc::new)),
        false => (finder, None),
    };
    sess.unit_objects = of_unit;
    let mut more = demands.then(|| {
        StdLoad::new(
            (&mut loaded.state, &loaded.modules),
            generator_build,
            (opts, scope),
            (finder.as_ref(), known.as_ref()),
        )
    });
    let hir = crate::generate::check(
        sess,
        &loaded.modules,
        loaded.root,
        sema_opts,
        packages,
        more.as_mut(),
    );
    let refused = more
        .as_mut()
        .map_or(vec![], |m| std::mem::take(&mut m.refused));
    sess.std_files = StdLoad::std_files(more, &loaded.modules);
    let of_unit = sess
        .unit_objects
        .take()
        .and_then(std::sync::Arc::into_inner);
    if let Some(finder) = finder.or(of_unit) {
        let before = sess.generator_inputs.len();
        sess.prebuilt = std_cache::prebuilt_found(finder, &mut sess.generator_inputs);
        (sess.hook_inputs).push(before..sess.generator_inputs.len());
    }
    sess.native = crate::native::check_trust(
        &loaded.modules,
        &sess.sm,
        opts.packages.as_ref(),
        &opts.target(),
        &mut sess.diagnostics,
    );
    (hir, refused)
}

/// The rest of [`sema_stage`] after the check that stands: the native declarations against their
/// libraries.
fn finish_sema(
    sess: &mut Session,
    opts: &BuildOptions,
    mut hir: Option<hir::Program>,
) -> Result<hir::Program, BuildError> {
    super::error_arguments::settle(sess, opts);
    if let Some(hir) = &mut hir {
        let std_root = loader::std_root();
        let std_files = sess.std_files.iter().copied().collect();
        sess.has_c = crate::native::has_c(hir, &std_files);
        if sess.has_c {
            crate::dev::ahead::refuse("compile or load C code").map_err(BuildError::Failed)?;
        }
        let inputs = sess.generator_inputs.len();
        sess.c_constants = crate::native::read_c_constants(
            hir,
            &sess.sm,
            opts.packages.as_ref(),
            &std_files,
            &opts.target(),
            &mut sess.generator_inputs,
            &mut sess.diagnostics,
        );
        sess.c_checked = crate::native::check_declares(
            hir,
            &sess.sm,
            std_root.as_deref().filter(|_| opts.std_c_headers),
            opts.packages.as_ref(),
            &std_files,
            &opts.target(),
            &mut sess.generator_inputs,
            &mut sess.diagnostics,
        );
        crate::native::note_checked(&mut sess.native, opts.packages.as_ref(), &sess.c_checked);
        crate::native::c_stamp_inputs(&sess.c_checked, &mut sess.generator_inputs);
        sess.c_inputs = sess.generator_inputs[inputs..].to_vec();
        c_libraries(sess, opts, hir).map_err(BuildError::Failed)?;
        std_summary::write(hir, &opts.input.display().to_string());
    }
    super::all_std::settled(sess)?;
    hir.ok_or_else(|| BuildError::Ice("sema returned no program but reported no errors".into()))
}

/// The C libraries `hir`, a checked program, calls and the sizes of their pools, for its lowering
/// and its host.
pub(super) fn c_libraries(
    sess: &mut Session,
    opts: &BuildOptions,
    hir: &hir::Program,
) -> Result<(), String> {
    sess.c_libs = crate::native::c_links(hir, &sess.sm, opts.packages.as_ref(), &opts.target());
    let sizes = (opts.packages.as_ref()).map(vpm::PackageGraph::native_threads);
    sess.native_threads = (sizes.transpose()?.unwrap_or_default().into_iter())
        .map(|(lib, n)| (lib, n as usize))
        .collect();
    Ok(())
}

/// Front end only: load + parse + sema → typed HIR (what `velt check` runs). Stops after the
/// first stage with errors. Everything but `velt check` requires `main` and has no extra roots.
pub(super) fn check_program(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> Result<hir::Program, BuildError> {
    let before = sess.diagnostics.len();
    super::load_stage(sess, opts, scope)
        .and_then(|loaded| check_loaded(sess, opts, scope, loaded, before))
}

/// The checked program of `loaded`, loaded in `scope`; `before`: how many diagnostics there were
/// before that load.
pub(super) fn check_loaded(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
    mut loaded: velt_loader::Loaded,
    before: usize,
) -> Result<hir::Program, BuildError> {
    let said = sess.diagnostics.get(before..).unwrap_or_default().to_vec();
    sess.ends &= !super::units_pay::is_large(sess, &loaded);
    let hir = sema_stage(sess, opts, scope, &mut loaded);
    // Use the final load, including any modules brought in by checking again. Only a
    // package import resolved in the graph gives a module a package name.
    sess.starter_files.clear();
    if !opts.release && !scope.check_only && opts.packages.is_some() {
        let files = loaded
            .modules
            .iter()
            .filter_map(|m| Some((m.file, m.package.clone()?)));
        sess.starter_files.extend(files);
    }
    // The kept check borrows the parsed modules: it takes them over, or nothing is kept.
    if let Some(h) = sess.pending_kept.take() {
        let input = h
            .input
            .unwrap_or_else(|| std::mem::take(&mut loaded.modules));
        // SAFETY: `input` is the vector the check was given: `loaded.modules`, alive and unchanged
        // since `sema_stage`, or `check_offered`'s copy, moved here unchanged; `h.sources` and
        // `h.loads` are the generated modules and the `StdLoads` that check was given, moved here
        // unchanged (`generate::check`, `check_offered`).
        let adopted = unsafe { h.pending.adopt(input, h.sources, h.loads) };
        sess.kept = match (&hir, adopted) {
            (Ok(hir), Ok(mut kept)) => {
                kept.load_said = said;
                kept.std_files.clone_from(&sess.std_files);
                kept.library_files = std_cache::prebuilt_library_entries();
                let later = super::warm::Later::of(std::mem::take(&mut loaded.state));
                *kept.later.borrow_mut() = Some(Box::new(later));
                kept.keep_c(hir, std::mem::take(&mut sess.c_inputs));
                Some(kept)
            }
            _ => None,
        };
    }
    if sess.ends {
        // Not the rest of the load, whose end writes std's snapshot.
        std::mem::forget(std::mem::take(&mut loaded.modules));
    }
    hir
}

/// A kept check (`velt_sema::PendingKept`) and the modules it borrows besides the parsed ones,
/// until [`check_loaded`] hands them over.
pub(crate) struct KeptHandover {
    pub pending: velt_sema::PendingKept,
    /// The modules the check was given when they are a copy of the parsed ones (generated code
    /// checked as program modules); `None`: the parsed modules themselves.
    pub input: Option<Vec<velt_sema::SourceModule>>,
    /// The generated modules given with them.
    pub sources: Vec<velt_sema::SourceModule>,
    pub loads: Option<velt_sema::StdLoads>,
}
