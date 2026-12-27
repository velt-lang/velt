//! Source generators (docs/internals/design/source-generators.md): the driver's rounds.
//!
//! Sema checks the program; when it reaches instances of generated functions without code, it
//! returns their requests and the type model instead of a program ([`velt_sema::Checked`]). The
//! driver then builds the generators the requests name into one host program ([`host`]), runs
//! it in a child process, appends the code it writes to the declaring modules, and checks again,
//! until nothing is missing.
//!
//! The first check is offered the modules the program's last build generated ([`cache`]): when
//! the program still needs exactly what they hold for the same types, that check is the only one.
//! An offer that does not cover the program (an instance missing or stale, an error that may come
//! from it) is dropped, and the program is checked again from scratch, so a stale offer is never
//! reported.

mod cache;
pub(crate) mod editor;
mod host;
mod process;
mod run;
mod shipped;
mod state;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use velt_common::{Diagnostic, Diagnostics, FileId, Span};
use velt_sema::generated::{needs_rewrite, GenBatch, GenInput, GenInstance, GenModule};
use velt_sema::{hir, CheckOptions, Checked, SourceModule};
use velt_syntax::ast::ItemKind;

use crate::driver::{KeptHandover, Served, Session, StdLoad};

use state::{copy_module, without_ast, Rounds};

pub use host::host_main;
pub(crate) use process::stop_all;
pub(crate) use shipped::ship as ship_host;

/// The internal command a JIT host runs as (`velt __generate-host <virtual root path>`).
pub const HOST_COMMAND: &str = "__generate-host";

/// At most this many rounds of checking and generating.
const MAX_ROUNDS: u32 = 8;

/// Where generated modules live in the source map (no file is written).
pub(crate) const GENERATED_DIR: &str = "<generated>";

/// Check `modules`, running generators until every instance of a generated function has code.
/// Returns the program, or `None` with the errors in `sess`.
pub(crate) fn check(
    sess: &mut Session,
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    packages: Option<&vpm::PackageGraph>,
    mut more: Option<&mut StdLoad>,
) -> Option<hir::Program> {
    // The std modules sema demands, kept for every check below.
    let kept = velt_sema::StdLoads::default();
    let more = (&mut more, &kept);
    if sess.no_generators {
        let program = check_without_generators(sess, modules, root, opts, (more.0, more.1));
        hand_late_refusals(more.0, &kept);
        return program;
    }
    let declares = modules.iter().any(declares_generated);
    sess.declares_generated |= modules.iter().any(|m| !m.is_std && declares_generated(m));
    // Absolute: the offer is the program's, not that of whichever program has the same path
    // relative to its working directory.
    let root_path = (modules.get(root)).map(|m| vpm::relpath::absolute(&sess.sm.get(m.file).path));
    let offer_key = (declares.then_some(root_path).flatten()).and_then(|p| {
        let whole = more.0.as_ref().is_some_and(|m| m.whole_package());
        let packages = opts.units && velt_sema::units_with_packages();
        let (main, std) = (opts.require_main, opts.eager_std);
        cache::offer_key(&p, [main, std, whole, opts.check_only, packages])
    });
    if let Some(offer) = offer_key.as_ref().and_then(cache::load_offer) {
        let mark = sess.diagnostics.len();
        let files = offer.generator_files.clone();
        let offered = check_offered(sess, modules, root, opts, offer, (more.0, more.1));
        hand_late_refusals(more.0, &kept);
        match offered {
            Offered::Program(p) => {
                sess.generator_inputs.extend(files);
                if let Some(h) = &mut sess.pending_kept {
                    h.loads = Some(kept);
                }
                return Some(*p);
            }
            Offered::Refused => return None,
            Offered::Dropped => {}
        }
        sess.pending_kept = None;
        // Not covered: forget what checking with it reported, and start from scratch.
        sess.diagnostics.truncate(mark);
        if !sess.globals_wanted.is_empty() {
            return None;
        }
    }
    let mut st = Rounds::default();
    let program = rounds(
        sess,
        modules,
        root,
        (opts, packages),
        &mut st,
        (more.0, more.1),
    );
    hand_late_refusals(more.0, &kept);
    if let Some(pending) = st.pending.take() {
        sess.pending_kept = Some(KeptHandover {
            loads: Some(kept),
            ..pending
        });
    }
    let program = program?;
    if let Some(key) = offer_key.filter(|_| !st.offer.instances.is_empty()) {
        cache::store_offer(&key, &st.offer);
    }
    sess.generator_inputs
        .extend(std::mem::take(&mut st.offer.generator_files));
    Some(program)
}

/// The modules the check refused after they were served (velt_sema `StdLoads::take_late_refused`)
/// join the demands the loader refused, which the driver loads up front for the check again
/// (`driver/sema_stage.rs`).
fn hand_late_refusals(more: &mut Option<&mut StdLoad>, kept: &velt_sema::StdLoads) {
    let late = kept.take_late_refused();
    if let Some(load) = more.as_mut() {
        for path in late {
            if !load.refused.contains(&path) {
                load.refused.push(path);
            }
        }
    }
}

/// `--no-generators` (docs/internals/design/source-generators.md "Diagnostics"): one check, with
/// no generated code offered or generated; each instance that needs code is an error naming the
/// generator that would write it.
fn check_without_generators(
    sess: &mut Session,
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    (more, kept): MoreStd,
) -> Option<hir::Program> {
    let t = Instant::now();
    let has_more = more.is_some();
    let of_unit = sess.unit_objects.clone();
    let finder = (more.as_ref().and_then(|m| m.prebuilt)).or(of_unit.as_deref());
    let known = more.as_ref().and_then(|m| m.known);
    let linked = |hook: usize| finder.is_some_and(|f| f.linked(hook));
    let prebuilt = finder.map(|_| &linked as &velt_sema::PrebuiltFn);
    let entry = |name: &str| finder.and_then(|f| f.entry(name));
    let entries = finder.map(|_| &entry as &velt_sema::EntryFn);
    let facts = || finder.map_or_else(Vec::new, |f| f.entry_facts());
    let entry_facts = finder.map(|_| &facts as &(dyn Fn() -> Vec<String> + Sync));
    let shared = std::sync::Mutex::new((&mut *sess, more));
    let serve = |demanded: &[String]| {
        let mut guard = shared.lock().ok()?;
        let (sess, more) = &mut *guard;
        Some(more.as_mut()?.serve(sess, demanded))
    };
    let same = |module: &str| {
        let guard = shared.lock().ok();
        guard.is_some_and(|mut g| g.1.as_mut().is_some_and(|m| m.is_same(module)))
    };
    let loads = (has_more || of_unit.is_some()).then_some(velt_sema::Loads {
        run: &serve,
        kept,
        prebuilt,
        entries,
        serves: has_more,
        entry_facts,
        known,
        same: Some(&same),
    });
    crate::driver::check_starts();
    let (out, diags) =
        velt_sema::check_generating(modules, root, opts, &GenInput::default(), &[], None, loads);
    let (sess, _) = shared.into_inner().ok()?;
    sess.record_time("sema", t.elapsed());
    sess.diagnostics.extend(diags);
    let demand = match out {
        Some(Checked::Program(p)) => return Some(*p),
        Some(Checked::Demand(d)) => d,
        Some(Checked::Again | Checked::Refused) | None => return None,
    };
    for r in &demand.requests {
        let f = &demand.functions[r.function];
        let instance = run::instance_display(&demand, &f.function, &r.type_args);
        let msg = format!(
            "`{instance}` needs code from the generator `{}`, and `--no-generators` runs none",
            f.generator
        );
        let d = Diagnostic::error(msg, r.at).with_note(format!(
            "`{}` is declared `generated` in `{}`",
            f.function, f.module
        ));
        sess.diagnostics.push(d);
    }
    None
}

/// What the check with an earlier build's generated code gave ([`check_offered`]).
enum Offered {
    Program(Box<hir::Program>),
    /// The program has errors that no generated code changes ([`Checked::Refused`]): they are in
    /// the session. A mistake in a program costs one check, as the program without it does.
    Refused,
    /// The code doesn't cover the program, or an error may come from it: the program is checked
    /// from scratch.
    Dropped,
}

/// One check of `modules` with the offered generated modules appended: the program when they
/// cover it without errors.
fn check_offered(
    sess: &mut Session,
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    offer: cache::Offer,
    (more, kept): MoreStd,
) -> Offered {
    let mut sources: Vec<SourceModule> = vec![];
    let mut input = GenInput::default();
    for f in offer.files {
        let file = sess.sm.add(
            PathBuf::from(&f.path).with_extension("velt"),
            f.text.clone(),
        );
        let (ast, errors) = velt_syntax::parse_file(file, &f.text);
        if !errors.is_empty() || crate::native::first_unsafe_code(&ast).is_some() {
            return Offered::Dropped;
        }
        let declaring = Declaring::of(modules, &[]);
        let Some(module) = generated_module(declaring, &f.module, &f.path, file, ast) else {
            return Offered::Dropped;
        };
        want_globals(sess, declaring, &f.module, (&f.text, &module.ast));
        sources.push(module);
        input.files.push(file);
        input.modules.push(GenModule {
            path: f.path,
            declaring: f.module,
            access: f.access,
        });
    }
    if !sess.globals_wanted.is_empty() {
        return Offered::Dropped;
    }
    input.instances = offer.instances;
    // Generated code a check would rewrite (`needs_rewrite`) is checked as a program module.
    let rewritten: Option<Vec<SourceModule>> = (sources.iter().any(|m| needs_rewrite(&m.ast)))
        .then(|| modules.iter().chain(&sources).map(copy_module).collect());
    let (all, given) = match &rewritten {
        Some(r) => (&r[..], &[][..]),
        None => (modules, &sources[..]),
    };
    let t = Instant::now();
    let has_more = more.is_some();
    let of_unit = sess.unit_objects.clone();
    let finder = (more.as_ref().and_then(|m| m.prebuilt)).or(of_unit.as_deref());
    let known = more.as_ref().and_then(|m| m.known);
    let linked = |hook: usize| finder.is_some_and(|f| f.linked(hook));
    let prebuilt = finder.map(|_| &linked as &velt_sema::PrebuiltFn);
    let entry = |name: &str| finder.and_then(|f| f.entry(name));
    let entries = finder.map(|_| &entry as &velt_sema::EntryFn);
    let facts = || finder.map_or_else(Vec::new, |f| f.entry_facts());
    let entry_facts = finder.map(|_| &facts as &(dyn Fn() -> Vec<String> + Sync));
    let shared = std::sync::Mutex::new((&mut *sess, more));
    let serve = |demanded: &[String]| {
        let mut guard = shared.lock().ok()?;
        let (sess, more) = &mut *guard;
        Some(more.as_mut()?.serve(sess, demanded))
    };
    let same = |module: &str| {
        let guard = shared.lock().ok();
        guard.is_some_and(|mut g| g.1.as_mut().is_some_and(|m| m.is_same(module)))
    };
    let loads = (has_more || of_unit.is_some()).then_some(velt_sema::Loads {
        run: &serve,
        kept,
        prebuilt,
        entries,
        serves: has_more,
        entry_facts,
        known,
        same: Some(&same),
    });
    let keep = shared.lock().is_ok_and(|s| s.0.keep_check);
    crate::driver::check_starts();
    let ((out, diags), pending) = match keep {
        true => velt_sema::check_generating_kept(all, root, opts, &input, given, None, loads),
        false => (
            velt_sema::check_generating(all, root, opts, &input, given, None, loads),
            None,
        ),
    };
    let Ok((sess, _)) = shared.into_inner() else {
        return Offered::Dropped;
    };
    sess.record_time("sema", t.elapsed());
    match out {
        Some(Checked::Program(p)) if !diags.iter().any(Diagnostic::is_error) => {
            sess.diagnostics.extend(diags);
            // The kept check borrows what the check was given: its copy of the modules, or the
            // generated modules given apart from the parsed ones (the driver's std loads are
            // added by the caller).
            sess.pending_kept = pending.map(|pending| {
                let sources = if rewritten.is_some() { vec![] } else { sources };
                KeptHandover {
                    pending,
                    input: rewritten,
                    sources,
                    loads: None,
                }
            });
            Offered::Program(p)
        }
        // Rewritten generated code is a module of the program: what its bodies' check finds, or
        // doesn't, may be of code nothing asks for any more.
        Some(Checked::Refused) if rewritten.is_none() => {
            sess.diagnostics.extend(diags);
            Offered::Refused
        }
        _ => Offered::Dropped,
    }
}

/// The driver's loader for what sema demands, and the modules it served so far.
type MoreStd<'a, 'b, 'c> = (&'a mut Option<&'b mut StdLoad<'c>>, &'a velt_sema::StdLoads);

fn rounds(
    sess: &mut Session,
    modules: &[SourceModule],
    root: usize,
    (opts, packages): (CheckOptions, Option<&vpm::PackageGraph>),
    st: &mut Rounds,
    (more, kept): MoreStd,
) -> Option<hir::Program> {
    let has_more = more.is_some();
    let of_unit = sess.unit_objects.clone();
    let finder = (more.as_ref().and_then(|m| m.prebuilt)).or(of_unit.as_deref());
    let known = more.as_ref().and_then(|m| m.known);
    let linked = |hook: usize| finder.is_some_and(|f| f.linked(hook));
    let prebuilt = finder.map(|_| &linked as &velt_sema::PrebuiltFn);
    let entry = |name: &str| finder.and_then(|f| f.entry(name));
    let entries = finder.map(|_| &entry as &velt_sema::EntryFn);
    let facts = || finder.map_or_else(Vec::new, |f| f.entry_facts());
    let entry_facts = finder.map(|_| &facts as &(dyn Fn() -> Vec<String> + Sync));
    let keep = sess.keep_check;
    let mut owned: Option<Vec<SourceModule>> = None;
    for round in 1..=MAX_ROUNDS + 1 {
        let current = owned.as_deref().unwrap_or(modules);
        let t = Instant::now();
        let input = st.input.clone();
        st.parse_again();
        // The check asks for the code it misses and adds it to itself (one check in all, as a
        // program without generators has), unless that code needs a check of its own.
        let shared = std::sync::Mutex::new((&mut *sess, &mut *st, Duration::ZERO, &mut *more));
        let generate = |demand: &velt_sema::generated::Demand| {
            let mut guard = shared.lock().ok()?;
            let (sess, st, spent, more) = &mut *guard;
            let t = Instant::now();
            let declaring = Declaring::of(current, served(more));
            let batch = generate_now(sess, st, declaring, demand, packages);
            *spent += t.elapsed();
            batch
        };
        let sources = std::mem::take(&mut shared.lock().ok()?.1.sources);
        let serve = |demanded: &[String]| {
            let mut guard = shared.lock().ok()?;
            let (sess, _, _, more) = &mut *guard;
            Some(more.as_mut()?.serve(sess, demanded))
        };
        let same = |module: &str| {
            let guard = shared.lock().ok();
            guard.is_some_and(|mut g| g.3.as_mut().is_some_and(|m| m.is_same(module)))
        };
        let loads = (has_more || of_unit.is_some()).then_some(velt_sema::Loads {
            run: &serve,
            kept,
            prebuilt,
            entries,
            serves: has_more,
            entry_facts,
            known,
            same: Some(&same),
        });
        let (gen, srcs) = (&input, &sources[..]);
        crate::driver::check_starts();
        let ((out, diags), pending) = if keep {
            velt_sema::check_generating_kept(current, root, opts, gen, srcs, Some(&generate), loads)
        } else {
            let checked =
                velt_sema::check_generating(current, root, opts, gen, srcs, Some(&generate), loads);
            (checked, None)
        };
        let (_, st, spent, _) = shared.into_inner().ok()?;
        let mut blamed = vec![];
        let diags = blame_generators(&sess.sm, diags, &st.files, &mut blamed);
        sess.diagnostics.extend(diags);
        sess.generator_reports.extend(blamed);
        let sema = t.elapsed().saturating_sub(spent);
        sess.record_time(if round == 1 { "sema" } else { "sema (again)" }, sema);
        if !spent.is_zero() {
            sess.record_time("generate", spent);
        }
        let demand = match out {
            Some(Checked::Program(p)) => {
                // It borrows what this round was given, moved here as it is.
                st.pending = pending.map(|pending| KeptHandover {
                    pending,
                    input: owned,
                    sources,
                    loads: None,
                });
                return Some(*p);
            }
            Some(Checked::Demand(d)) => Some(d),
            Some(Checked::Again) => None,
            Some(Checked::Refused) | None => return None,
        };
        // What this round generated, after what it was given, for the next one.
        st.sources = sources;
        let demand = match demand {
            Some(d) => d,
            None => {
                if let Some(next) = with_generated(current, st) {
                    owned = Some(next);
                }
                continue;
            }
        };
        if round > MAX_ROUNDS {
            for r in &demand.requests {
                let f = &demand.functions[r.function];
                let msg = format!(
                    "`{}` still needs generated code after {MAX_ROUNDS} rounds of generating",
                    f.function
                );
                report(sess, Diagnostic::error(msg, r.at));
            }
            return None;
        }
        let t = Instant::now();
        let declaring = Declaring::of(current, served(more));
        let generated = generate_now(sess, st, declaring, &demand, packages);
        sess.record_time("generate", t.elapsed());
        generated?;
        if let Some(next) = with_generated(current, st) {
            owned = Some(next);
        }
    }
    None
}

/// The modules the check loaded on demand so far.
fn served<'a>(more: &'a Option<&mut StdLoad>) -> &'a [Served] {
    more.as_ref().map_or(&[], |m| &m.served)
}

/// The modules a generated function may be declared in: the program's, and the std modules the
/// check loaded on demand (`StdLoad`), which the program's load does not hold. Each by what
/// generating needs of it.
#[derive(Clone, Copy)]
pub(super) struct Declaring<'a> {
    modules: &'a [SourceModule],
    served: &'a [Served],
}

impl<'a> Declaring<'a> {
    fn of(modules: &'a [SourceModule], served: &'a [Served]) -> Self {
        Declaring { modules, served }
    }

    /// The file and the imports of the module at `path`.
    pub(super) fn find(self, path: &str) -> Option<(FileId, &'a [(String, String)])> {
        let loaded =
            (self.modules.iter().find(|m| m.path == path)).map(|m| (m.file, &m.imports[..]));
        loaded.or_else(|| {
            let m = self.served.iter().find(|m| m.path == path)?;
            Some((m.file, &m.imports[..]))
        })
    }
}

/// `current` with the generated modules of `st` that a check rewrites (`needs_rewrite`), which
/// are checked as program modules, not in it yet.
/// `None` when there are none.
fn with_generated(current: &[SourceModule], st: &Rounds) -> Option<Vec<SourceModule>> {
    let new: Vec<&SourceModule> = (st.rewritten.iter())
        .filter(|m| !current.iter().any(|n| n.path == m.path))
        .collect();
    if new.is_empty() {
        return None;
    }
    let mut next: Vec<SourceModule> = current.iter().map(copy_module).collect();
    next.extend(new.into_iter().map(copy_module));
    Some(next)
}

/// Run the generators for `demand` and take in what they wrote: the generated modules, parsed,
/// recorded in `st` (for the next check, errors in them and the next build's offer) and
/// returned. `None` with the errors in `sess`.
fn generate_now(
    sess: &mut Session,
    st: &mut Rounds,
    current: Declaring,
    demand: &velt_sema::generated::Demand,
    packages: Option<&vpm::PackageGraph>,
) -> Option<GenBatch> {
    st.batches += 1;
    let batch_no = st.batches;
    let mut generated = run::run(sess, current, demand, batch_no, packages)?;
    let mut out = GenBatch::default();
    for g in generated.modules {
        let path = module_path(&g.declaring, batch_no);
        let file_path = PathBuf::from(&path).with_extension("velt");
        emit(&file_path, &g.text);
        let file = sess.sm.add(file_path.clone(), g.text.clone());
        let described = (generated.described.iter())
            .filter(|d| d.module == g.declaring)
            .cloned()
            .collect();
        st.files.push((file, described));
        let at = demand.requests.first().map_or(Span::DUMMY, |r| r.at);
        let (ast, errors) = velt_syntax::parse_file(file, &g.text);
        if !errors.is_empty() {
            let mut d = Diagnostic::error(
                "the code a generator wrote does not parse (a bug in the generator)",
                at,
            );
            for e in &errors {
                d = d.with_note(e.message.clone());
            }
            report(sess, d);
            for e in errors {
                report(sess, e);
            }
            return None;
        }
        if let Some(i) = ast
            .items
            .iter()
            .find(|i| matches!(i.kind, ItemKind::Import(_)))
        {
            let d = Diagnostic::error("generated code cannot import (a bug in the generator)", at)
                .with_note(format!(
                    "it sees what `{}` imports and declares; an import at {}:{}",
                    g.declaring,
                    file_path_of(&sess.sm, file),
                    sess.sm.line_col(file, i.span.lo).0
                ));
            report(sess, d);
            return None;
        }
        if let Some(span) = crate::native::first_unsafe_code(&ast) {
            let d = Diagnostic::error("generated code cannot contain `unsafe` code", at).with_note(
                format!(
                    "`unsafe` code stays in files an audit can read (`velt check` lists them), never in what a generator writes; here at {}:{}",
                    file_path_of(&sess.sm, file),
                    sess.sm.line_col(file, span.lo).0
                ),
            );
            report(sess, d);
            return None;
        }
        let Some(gm) = generated_module(current, &g.declaring, &path, file, ast) else {
            continue;
        };
        want_globals(sess, current, &g.declaring, (&g.text, &gm.ast));
        let module = GenModule {
            path: path.clone(),
            declaring: g.declaring.clone(),
            access: g.access.clone(),
        };
        match needs_rewrite(&gm.ast) {
            true => st.rewritten.push(copy_module(&gm)),
            false => st.unparsed.push(without_ast(&gm)),
        }
        out.sources.push(gm);
        out.input.files.push(file);
        out.input.modules.push(module);
        st.offer.files.push(cache::OfferFile {
            module: g.declaring,
            path,
            text: g.text,
            access: g.access,
        });
    }
    if !sess.globals_wanted.is_empty() {
        return None;
    }
    for inst in &mut generated.instances {
        inst.body_module = module_path(&inst.module, batch_no);
    }
    st.offer
        .instances
        .extend(generated.instances.iter().cloned());
    for f in generated.generator_files {
        if !st.offer.generator_files.contains(&f) {
            st.offer.generator_files.push(f);
        }
    }
    out.input.instances = generated.instances;
    st.input.extend(out.input.clone());
    Some(out)
}

/// The path of the module generated for declaring module `declaring` in round `round` (its file
/// in the source map adds `.velt`): `<generated>/<module>/<round>`, which no import can name.
fn module_path(declaring: &str, round: u32) -> String {
    format!("{GENERATED_DIR}/{declaring}/{round}")
}

/// A generated module of the program: not std, with the imports of the module it was generated
/// for (whose scope it is checked in); `None` when that module is not in the program.
fn generated_module(
    modules: Declaring,
    declaring: &str,
    path: &str,
    file: FileId,
    ast: velt_syntax::ast::Module,
) -> Option<SourceModule> {
    let (_, imports) = modules.find(declaring)?;
    Some(SourceModule {
        path: path.to_string(),
        is_std: false,
        file,
        ast: ast.into(),
        imports: imports.to_vec().into(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
        // The program's, as for a std generator's module (`is_std: false`): lowering builds what a
        // generated module defines, so its definitions are live roots (velt_sema `live_roots`),
        // which a dependency package's are not.
        package: None,
        worker_class: Default::default(),
        extra: false,
    })
}

fn file_path_of(sm: &velt_common::SourceMap, file: FileId) -> String {
    sm.get(file).path.display().to_string()
}

/// Note the globals (velt_loader `globals`) not loaded that the code `text`, generated for module
/// `declaring` of `modules` and parsed as `ast`, uses: this check ends, and the program is loaded
/// again with them (`sema_stage`). What std's generators write uses what their std module imports.
fn want_globals(
    sess: &mut Session,
    modules: Declaring,
    declaring: &str,
    (text, ast): (&str, &velt_syntax::ast::Module),
) {
    if !declaring.starts_with(velt_common::std_modules::CANONICAL_PREFIX) {
        let own = modules.modules.iter().find(|m| m.path == declaring);
        let used = (sess.later_globals).used_by(text, ast, own.map(|m| &*m.ast));
        sess.globals_wanted.extend(used);
    }
}

/// Whether module `m` declares a generated function.
fn declares_generated(m: &SourceModule) -> bool {
    m.ast.items.iter().any(
        |i| matches!(&i.kind, velt_syntax::ast::ItemKind::Function(f) if f.sig.generator.is_some()),
    )
}

/// With [`EMIT_ENV`] set to a directory, generated modules are written there too, to read them
/// (the design's `--emit-generated`, until the CLI has it).
const EMIT_ENV: &str = "VELT_EMIT_GENERATED";

fn emit(path: &Path, text: &str) {
    let Some(dir) = std::env::var_os(EMIT_ENV) else {
        return;
    };
    let Ok(rel) = path.strip_prefix(GENERATED_DIR) else {
        return;
    };
    let out = PathBuf::from(dir).join(rel);
    if let Some(parent) = out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(out, text);
}

/// What one round generated: a module per declaring module, and the instances in them.
struct Generated {
    modules: Vec<GeneratedText>,
    instances: Vec<GenInstance>,
    described: Vec<Described>,
    /// What the host's build read (build-stamp entries).
    generator_files: Vec<String>,
}

/// The code generated for one declaring module in a round.
struct GeneratedText {
    declaring: String,
    text: String,
    /// The qualified names of the declared types its requests reach ([`GenModule::access`]).
    access: Vec<String>,
}

/// One instance in a generated file: where its code is, `fn<types>` by `<generator>`, and the
/// call that needed it.
#[derive(Clone)]
struct Described {
    module: String,
    range: (u32, u32),
    what: String,
    at: Span,
}

/// Report `d`, an error of a generator or of its run (also kept in
/// [`Session::generator_reports`], for the editor).
pub(super) fn report(sess: &mut Session, d: Diagnostic) {
    sess.generator_reports.push(d.clone());
    sess.diagnostics.push(d);
}

/// An error located in generated code is a bug in the generator: it is reported at the call
/// that needed the code, with the error in the generated file as a note (and in `blamed`).
fn blame_generators(
    sm: &velt_common::SourceMap,
    diags: Diagnostics,
    files: &[(FileId, Vec<Described>)],
    blamed: &mut Diagnostics,
) -> Diagnostics {
    diags
        .into_iter()
        .map(|d| {
            let Some(span) = d.labels.first().map(|l| l.span) else {
                return d;
            };
            let Some((_, described)) = files.iter().find(|(f, _)| *f == span.file) else {
                return d;
            };
            let Some(Described { what, at, .. }) = (described.iter())
                .find(|x| x.range.0 <= span.lo && span.lo < x.range.1)
                .or(described.first())
            else {
                return d;
            };
            if !d.is_error() {
                return d;
            }
            let (line, col) = sm.line_col(span.file, span.lo);
            let path = sm.get(span.file).path.display().to_string();
            let line_text = sm
                .get(span.file)
                .text()
                .lines()
                .nth(line.saturating_sub(1))
                .unwrap_or("");
            let mut out = Diagnostic::error(
                format!("the code generated for {what} does not compile (a bug in the generator)"),
                *at,
            )
            .with_note(format!("{path}:{line}:{col}: {}", d.message))
            .with_note(format!("    {}", line_text.trim()));
            for n in d.notes {
                out = out.with_note(n);
            }
            blamed.push(out.clone());
            out
        })
        .collect()
}

/// Generators that need generated code to be built: a host's own build that reaches a generated
/// function is a cycle (std's generators use none). Builds of hosts in other threads of this
/// process (parallel builds) are not. A JIT host (a child process) inherits the depth.
mod guard {
    use std::process::Command;

    const DEPTH_ENV: &str = "VELT_GENERATE_DEPTH";
    const MAX_DEPTH: usize = 4;

    fn depth_from_env() -> usize {
        std::env::var(DEPTH_ENV)
            .ok()
            .and_then(|d| d.parse().ok())
            .unwrap_or(0)
    }

    /// Whether running a host now is a cycle: `nested` (this build is a host's own) or too deep.
    pub fn building(nested: bool) -> bool {
        nested || depth_from_env() >= MAX_DEPTH
    }

    /// Give a JIT host process the depth of its build.
    pub fn pass_depth(cmd: &mut Command) {
        cmd.env(DEPTH_ENV, (depth_from_env() + 1).to_string());
    }
}
