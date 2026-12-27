//! TRIAL, not for a release: an executable from a kept state. `VELT_KEPT_EXE=<file>=<text>;…
//! velt build main.velt -o out` builds the program once and keeps its state, then for each entry
//! writes the text of the file `<text>` over `<file>`, as a save does, and brings the executable up
//! to date from the state, saying what each step took. `VELT_DEV_VERIFY=1` compares each with a
//! cold build's program.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::super::edits::{self, Snapshot};
use super::{cold_session, compare, Report};
use crate::driver::{self, BuildError, BuildOptions, Session};

fn said(what: &str, sess: &Session, from: usize, whole: Instant) {
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let steps: Vec<String> = (sess.timings[from..].iter())
        .map(|(s, d)| format!("{s} {:.1}", ms(*d)))
        .collect();
    println!(
        "kept: {what}: {:.1} ms | {}",
        ms(whole.elapsed()),
        steps.join(" | ")
    );
}

fn why(e: BuildError, sess: &Session) -> String {
    match e {
        BuildError::Diagnostics => sess.render_diagnostics(),
        BuildError::Failed(m) => m,
        BuildError::Ice(m) => format!("ICE: {}", m.lines().next().unwrap_or_default()),
    }
}

pub(crate) fn trial(opts: &BuildOptions, list: &str) -> u8 {
    match run(opts, list) {
        Ok(()) => 0,
        Err(e) => {
            println!("kept: stopped: {e}");
            1
        }
    }
}

fn run(opts: &BuildOptions, list: &str) -> Result<(), String> {
    let flags = Report {
        verbose: false,
        details: false,
    };
    let details = std::env::var_os("VELT_KEPT_DETAILS").is_some();
    let mut closures = Arc::default();
    let mut seed = velt_vir::CountedSeed::default();
    let t = Instant::now();
    let mut sess = cold_session(flags, &seed, &closures);
    sess.kept_exe = true;
    let mut code = velt_codegen_cl::KeptReady::default();
    let first = driver::compile_for_jit(&mut sess, opts).map_err(|e| why(e, &sess))?;
    driver::finish_kept(&mut sess, opts, &first, &mut code, None).map_err(|e| why(e, &sess))?;
    said("first build", &sess, 0, t);
    let mut state = State::of(&mut sess, opts, first)?;
    closures = sess.closures.take().unwrap_or_default();
    seed = sess.counted_seed.take().unwrap_or_default();
    for entry in list.split(';').filter(|e| !e.is_empty()) {
        let (file, text) = entry.split_once('=').ok_or("an entry without `=`")?;
        driver::between_saves(state.kept.as_mut(), state.lowering.as_mut());
        let text = std::fs::read_to_string(text).map_err(|e| format!("{text}: {e}"))?;
        std::fs::write(file, text).map_err(|e| format!("{file}: {e}"))?;
        let name = Path::new(entry.split_once('=').map_or("", |x| x.1));
        let name = name.file_stem().unwrap_or_default().to_string_lossy();
        // As a save: from here on somebody waits.
        let t = Instant::now();
        let mut sess = cold_session(flags, &seed, &closures);
        sess.kept_exe = true;
        sess.show_details = details;
        sess.prebuilt.clone_from(&state.prebuilt);
        sess.kept = state.kept.take();
        sess.running.clone_from(&state.interfaces);
        sess.kept_lowering = state.lowering.take();
        if let Some((program, kept)) = state.program.take() {
            sess.dev_program = Some(program);
            sess.debug_kept = Some(kept);
        }
        let taken = Arc::new(Mutex::new(None));
        let (cell, prev, base) = (taken.clone(), state.own.clone(), state.kept_own.clone());
        let input = opts.input.clone();
        let located = move |s: &Session| {
            let now = Snapshot::of_build_after(s, &input, Some(&prev));
            let found = edits::located_since(&base, Some(&prev), &now);
            if let Ok(mut cell) = cell.lock() {
                *cell = Some(now);
            }
            found
        };
        let out = driver::compile_for_jit_warm(&mut sess, opts, &state.files, located);
        let refused = sess.warm_refused.take();
        let spliced = sess.splice_refused.take();
        let program = match out {
            Ok(Some(p)) => p,
            Ok(None) => {
                println!(
                    "kept: {name}: REFUSED after {:.1} ms: {}",
                    t.elapsed().as_secs_f64() * 1000.0,
                    refused.unwrap_or_default()
                );
                // As a cold build that keeps a new state.
                let mut sess = cold_session(flags, &seed, &closures);
                sess.kept_exe = true;
                let p = driver::compile_for_jit(&mut sess, opts).map_err(|e| why(e, &sess))?;
                code = Default::default();
                driver::finish_kept(&mut sess, opts, &p, &mut code, None)
                    .map_err(|e| why(e, &sess))?;
                said(&format!("{name}: built anew"), &sess, 0, t);
                state = State::of(&mut sess, opts, p)?;
                closures = sess.closures.take().unwrap_or_default();
                seed = sess.counted_seed.take().unwrap_or_default();
                continue;
            }
            Err(e) => return Err(why(e, &sess)),
        };
        let changed = sess.dev_changed.clone().filter(|_| spliced.is_none());
        driver::finish_kept(&mut sess, opts, &program, &mut code, changed.as_deref())
            .map_err(|e| why(e, &sess))?;
        let lowered = match (&spliced, &sess.dev_changed) {
            (Some(why), _) => format!("ALL lowered: {why}"),
            (None, Some(c)) => format!("{} of {} functions lowered", c.len(), program.funcs.len()),
            (None, None) => "ALL lowered".into(),
        };
        let how = if sess.literals_only {
            ", literals only"
        } else {
            ""
        };
        let cached = sess
            .cached
            .map_or(String::new(), |(a, b, _)| format!(", {a} of {b} found"));
        said(
            &format!("{name}: warm ({lowered}{how}{cached})"),
            &sess,
            0,
            t,
        );
        if details {
            for (stage, step, d) in &sess.details {
                println!("kept:     {stage}: {step} {:.1}", d.as_secs_f64() * 1000.0);
            }
        }
        if compare::verify_enabled() {
            let mut cold = cold_session(flags, &seed, &closures);
            cold.kept_exe = true;
            cold.edit_room = Some(velt_loader::EditRoom::of(&state.files));
            cold.closures_in_place = sess.literals_only;
            // A planted fault: a changed function without one of its statements.
            let mut planted = None;
            if std::env::var_os("VELT_KEPT_FAULT").is_some() {
                let mut p = program.clone();
                let at = (changed.iter().flatten().copied()).find_map(|i| {
                    let b = p.funcs[i].blocks.iter().position(|b| !b.stmts.is_empty())?;
                    Some((i, b))
                });
                if let Some((i, b)) = at {
                    p.funcs[i].blocks[b].stmts.pop();
                    println!(
                        "kept: {name}: a statement of {} taken out",
                        p.funcs[i].symbol
                    );
                }
                planted = Some(p);
            }
            let program = planted.as_ref().unwrap_or(&program);
            match compare::verify(opts, &sess, program, &mut cold) {
                Ok(()) => println!("kept: {name}: RIGHT, the program is the cold build's"),
                Err(unlike) => println!("kept: {name}: WRONG: {}", unlike.1),
            }
        }
        state.kept = sess.kept.take();
        state.lowering = sess.kept_lowering.take();
        state.program = sess.debug_kept.take().map(|k| (program, k));
        state.interfaces = sess.interfaces.take();
        if let Some(own) = taken.lock().ok().and_then(|mut c| c.take()) {
            state.own = own;
        }
        if let Some(c) = sess.closures.take() {
            closures = c;
        }
        if let Some(s) = sess.counted_seed.take() {
            seed = s;
        }
    }
    Ok(())
}

/// What a build leaves for the next one.
struct State {
    kept: Option<velt_sema::KeptCheck>,
    kept_own: Snapshot,
    own: Snapshot,
    files: velt_common::SourceMap,
    lowering: Option<velt_vir::KeptLowering>,
    program: Option<(velt_vir::vir::Program, velt_opt::DebugKept)>,
    interfaces: Option<Arc<velt_sema::interface::Summary>>,
    prebuilt: Vec<(&'static str, driver::PrebuiltFound)>,
}

impl State {
    fn of(
        sess: &mut Session,
        opts: &BuildOptions,
        program: velt_vir::vir::Program,
    ) -> Result<State, String> {
        let own = Snapshot::of_build(sess, &opts.input);
        let kept = sess.kept.take().ok_or("no check was kept")?;
        println!("kept: {}", super::kept_report(&kept));
        Ok(State {
            kept: Some(kept),
            kept_own: own.clone(),
            own,
            files: driver::copy_files(&sess.sm),
            lowering: sess.kept_lowering.take(),
            program: sess.debug_kept.take().map(|k| (program, k)),
            interfaces: sess.interfaces.take(),
            prebuilt: std::mem::take(&mut sess.prebuilt),
        })
    }
}
