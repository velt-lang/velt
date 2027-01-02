//! The type check of a loaded program ([`sema_stage`]), checked again with the std modules it
//! demanded that could not be served in the middle of it loaded up front, and the native
//! declarations checked against their libraries.

use std::collections::BTreeSet;

use velt_loader as loader;
use velt_sema::{hir, PackagesFit};
use vpm::graph::ForUnit;

use super::packages_left_out::LeftOut;
use super::units_background::Lacks;
use super::units_lowering::lacks;
use super::units_net::Doubted;
use super::units_pay::packages;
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
    let paths = LeftOut::paths(sess, opts, &scope);
    // A generator host checks the generator itself, even when it comes from a package
    // the outer check keeps with std. Only std is prepared for the host.
    let mut left_out = sess.generator_build || noted.left_out();
    // A maker makes the unit that the command lacked, whose note it doesn't count.
    let asked = velt_sema::makes_only_packages() && super::packages_left_out::paths_out(opts);
    let mut paths_out = paths.left_out() || asked;
    // Is one that can be edited what keeps the packages from a unit?
    let mut path_unfit = false;
    loop {
        let (mut again, mut for_path) = (false, false);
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
                let may = packages::of(sess, opts).map(|p| &p.may);
                say_kept_out(opts, may, left_out);
                let names = may.map(|m| if paths_out { &m.stored } else { &m.all });
                let by_path = match paths_out || left_out {
                    true => BTreeSet::new(),
                    false => packages::by_path(sess, opts, loaded),
                };
                let packages = velt_sema::UnitPackages::of_check(names.cloned(), left_out);
                let (hir, refused) = sema_once(sess, opts, &scope, loaded);
                sess.packages_fit = packages.fit();
                path_unfit = packages.unfit().iter().any(|p| by_path.contains(p));
                let next = packages.left_out_next();
                again = next != velt_sema::UnitPackagesAgain::No && scope.units;
                for_path =
                    next == velt_sema::UnitPackagesAgain::ForTheProgram && !by_path.is_empty();
                match for_path {
                    true => paths.leave_out(),
                    false => {
                        if !again {
                            paths.after(next, paths_out || left_out);
                        }
                        noted.after(next, left_out);
                    }
                }
                if path_unfit {
                    paths.leave_out();
                }
                (hir, refused, scope.units && velt_sema::take_stubs_refused())
            }
        };
        // `units_background`'s maker asked for the unit with the packages, and has it or not.
        if velt_sema::makes_only_packages() && !unserved && (again || refused.is_empty()) {
            return Err(BuildError::Failed("only the packages' unit is made".into()));
        }
        // The packages' unit is not this program's (velt_sema `units::at`): the same load, checked
        // once more over std's unit alone, as every check of the program from here on; or first with its
        // fetched packages in the unit, where it has others there.
        if again && !unserved {
            match for_path {
                true => paths_out = true,
                false => left_out = true,
            }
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
            missed_packages(sess, opts, &scope, loaded, (&paths, paths_out, path_unfit));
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

/// Tells which fetched packages are checked with the program (`VELT_UNITS_SAY`).
fn say_kept_out(opts: &BuildOptions, may: Option<&ForUnit>, left_out: bool) {
    let (Some(graph), Some(may)) = (&opts.packages, may) else {
        return;
    };
    if left_out {
        return;
    }
    for name in graph.kept_out(&may.all) {
        velt_sema::units_say(format_args!(
            "`{name}` is checked with the program: a file of it was changed, or it depends on such a package"
        ));
    }
}

/// The check of the program that ended has the unit with its packages made, if it lacked one and found
/// nothing against them: what they are known not to fit for is told without a try. With one in it that can be
/// edited, a second check has to lack the same, but for the program's first. Where such a one can be in none (`path_unfit`, or its maker said
/// so) they are left out of the next check's, whose unit has the fetched ones.
fn missed_packages(
    sess: &Session,
    opts: &BuildOptions,
    scope: &CheckScope,
    loaded: &loader::Loaded,
    (paths, paths_out, path_unfit): (&LeftOut, bool, bool),
) {
    let missed = velt_sema::take_missed_packages();
    if sess.generator_build {
        return;
    }
    if let Some(of) = packages::large(sess, opts, loaded).filter(|_| !path_unfit) {
        super::packages_left_out::note_fit(opts, of, sess.packages_fit);
    }
    let Some(missed) = missed.filter(|_| opts.target.is_none() && !scope.jit) else {
        return;
    };
    let by_path = !paths_out && !packages::by_path(sess, opts, loaded).is_empty();
    if by_path && super::units_background::is_refused(&missed) {
        paths.leave_out();
        return;
    }
    match sess.packages_fit {
        // Its next edit takes them away, and the unit has another name then.
        PackagesFit::Known if by_path && sess.has_errors() => velt_sema::units_say(format_args!(
            "no unit is made with the program's packages yet: one of them can be edited, and there are errors"
        )),
        PackagesFit::Known
            if by_path && !super::packages_left_out::lacked_before(opts, &missed.name()) =>
        {
            velt_sema::units_say(format_args!(
                "no unit is made with the program's packages yet: one of them can be edited, and no check before this one lacked the same"
            ))
        }
        PackagesFit::Known => super::units_background::want_packages(&opts.input, missed),
        PackagesFit::Not(why) => velt_sema::units_say(format_args!(
            "no unit is made with the program's packages: one of them {why}"
        )),
        PackagesFit::Unknown => velt_sema::units_say(format_args!(
            "no unit is made with the program's packages yet: its check ended early"
        )),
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
        regex_images: sess.regex_images,
        jit: scope.jit,
        supervised: scope.jit || opts.supervised,
        std_stubs: sess.stubbed,
        check_only: scope.check_only,
        make_std_known: sess.make_std_known,
        entry_world: sess.entry_world,
        whole_panics: sess.whole_panics,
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
    sess.ends &= !super::units_pay::is_large(sess, opts, &loaded);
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
