//! A program reloaded version after version, as the dev loop carries it, each compared with a
//! cold build of the same sources.

use std::collections::BTreeSet;
use std::path::Path;

use super::super::compare::comparable;
use super::super::early::{confirms, mistake, Mistake};
use super::super::warm_harness::lines;
use crate::dev::edits::{located_since, Snapshot};
use crate::driver::{self, BuildError, BuildOptions, Session};
use velt_common::give_up::Token;

/// A cold build kept, and the reloads of edits from it, each compared with a cold build.
pub(super) struct Differential {
    pub(super) dir: tempfile::TempDir,
    pub(super) opts: BuildOptions,
    pub(super) kept: Option<velt_sema::KeptCheck>,
    pub(super) base: Snapshot,
    pub(super) cold_files: velt_common::SourceMap,
    /// The kept lowering, the last version's optimized program and what its optimizer kept, as
    /// the dev loop carries them from one version to the next (`Carried`).
    pub(super) lowering: Option<velt_vir::KeptLowering>,
    pub(super) last: Option<(velt_vir::vir::Program, velt_opt::DebugKept)>,
    /// How many warm reloads were spliced into the kept lowering (the rest lowered whole).
    pub(super) spliced: usize,
    /// How many warm reloads took an edit of literals alone (`velt_sema::LiteralEdit`).
    pub(super) literals: usize,
    /// Why the last warm reload lowered the program whole, if it did.
    pub(super) whole: Option<String>,
    /// The symbols of the functions the last warm reload lowered again, when it was spliced.
    pub(super) again: Vec<String>,
    /// The running version's interfaces (`Carried::interfaces`).
    pub(super) interfaces: Option<std::sync::Arc<velt_sema::interface::Summary>>,
    /// The running version's sources (`Carried::own`): a body edited back to the kept check's
    /// text is still lowered again (`edits::located_since`).
    pub(super) last_own: Option<Snapshot>,
    /// The cold builds compared with have no room for edits (`velt_common::Room`): the program is
    /// then the one of the text as written. Otherwise they have the kept build's, as names the
    /// compiler makes (`<generator@1704>`) hold the offsets the room changes.
    pub(super) roomless: bool,
    /// The closures of the last version (`Session::closures`).
    pub(super) closures: std::sync::Arc<velt_sema::ClosureNames>,
}

/// What one reload did.
#[derive(Debug)]
pub(super) enum Reload {
    /// The warm program, which is the cold one.
    Warm,
    /// The cold front end, and why.
    Refused(String),
}

/// What became of a reload that was told to stop.
#[derive(Debug)]
pub(super) struct Stopped {
    /// It stopped.
    pub(super) stopped: bool,
    /// The points it went through.
    pub(super) points: usize,
}

pub(super) fn write(dir: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(path, text).expect("written");
    }
}

/// The source files of `dir` and of the packages in it, by their path there, the root `main.velt`
/// first.
pub(super) fn sources(dir: &Path) -> Vec<(String, String)> {
    let (mut files, mut dirs) = (vec![], vec![dir.to_path_buf()]);
    while let Some(d) = dirs.pop() {
        for p in std::fs::read_dir(d).expect("a directory") {
            let p = p.expect("an entry").path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|e| e == "velt") {
                let name = p.strip_prefix(dir).expect("in it").to_string_lossy();
                let text = std::fs::read_to_string(&p).expect("a source file");
                files.push((name.replace('\\', "/"), text));
            }
        }
    }
    files.sort_by_key(|(name, _)| (name != "main.velt", name.clone()));
    files
}

impl Differential {
    /// A cold build of `files` (relative path, text; the root `main.velt` first), kept; `None`
    /// when it fails, or keeps no check (a top-level `let` moved into `main` for a lock's callback
    /// starts the check over): every save of such a program is cold.
    pub(super) fn start(files: &[(&str, &str)]) -> Option<Differential> {
        Differential::start_at(files, "main.velt")
    }

    /// [`Self::start`] of a program whose root is `root` among `files`.
    pub(super) fn start_at(files: &[(&str, &str)], root: &str) -> Option<Differential> {
        let dir = tempfile::tempdir().expect("a temporary directory");
        write(dir.path(), files);
        // With a manifest, the program is a package, its dependencies directories beside it.
        let input = dir.path().join(root);
        let package = input.with_file_name("");
        let packages = (package.join("package.velt").is_file())
            .then(|| vpm::local::graph(&package, None).expect("the packages"));
        let opts = BuildOptions {
            packages,
            input,
            ..BuildOptions::default()
        };
        // A check in which a generator ran is not kept: the next build uses its code from the
        // cache.
        let cold_build = || {
            let mut sess = Session::new();
            sess.keep_check = true;
            sess.keep_lowering = true;
            sess.interfaces = Some(Default::default());
            sess.counted_seed = Some(velt_vir::CountedSeed::default());
            sess.closures_before = Some(Default::default());
            let built = driver::compile_for_jit(&mut sess, &opts).ok();
            if built.is_none() {
                eprintln!("{}", sess.render_diagnostics());
            }
            (sess, built)
        };
        let (mut sess, built) = cold_build();
        let mut built = built?;
        if sess.kept.is_none() {
            let again = cold_build();
            (sess, built) = (again.0, again.1?);
        }
        let Some(mut kept) = sess.kept.take() else {
            eprintln!("no check kept: {}", files[0].1.lines().next().unwrap_or(""));
            return None;
        };
        let last = sess.debug_kept.take().map(|k| (built, k));
        // What the dev loop does before it waits for a save: a reload then has a copy and the
        // passes' answers.
        driver::between_saves(Some(&mut kept), None, &Default::default());
        Some(Differential {
            base: Snapshot::of_build(&sess, &opts.input),
            cold_files: driver::copy_files(&sess.sm),
            dir,
            opts,
            kept: Some(kept),
            lowering: sess.kept_lowering.take(),
            last,
            spliced: 0,
            literals: 0,
            whole: None,
            again: vec![],
            interfaces: sess.interfaces.take(),
            last_own: None,
            closures: sess.closures.take().unwrap_or_default(),
            roomless: false,
        })
    }

    /// The warm reload of the sources as `files` now, which `stop` may stop.
    fn warm(
        &mut self,
        files: &[(&str, &str)],
        stop: Option<Token>,
    ) -> (Session, Result<Option<velt_vir::vir::Program>, BuildError>) {
        write(self.dir.path(), files);
        let mut warm = Session::new();
        warm.stop = stop;
        warm.kept = self.kept.take();
        warm.kept_lowering = self.lowering.take();
        if let Some((program, kept)) = self.last.take() {
            warm.dev_program = Some(program);
            warm.debug_kept = Some(kept);
        }
        warm.interfaces = Some(Default::default());
        warm.running = self.interfaces.clone();
        warm.counted_seed = Some(velt_vir::CountedSeed::default());
        warm.closures_before = Some(self.closures.clone());
        let (base, input) = (self.base.clone(), self.opts.input.clone());
        let last_own = self.last_own.clone();
        let edited = move |s: &Session| {
            let prev = last_own.as_ref().or(Some(&base));
            let now = Snapshot::of_build_after(s, &input, prev);
            located_since(&base, last_own.as_ref(), &now)
        };
        let out = driver::compile_for_jit_warm(&mut warm, &self.opts, &self.cold_files, edited);
        (warm, out)
    }

    /// The warm reload of `files` told to stop at its point number `at`; what is kept is then as it
    /// was, for the next one.
    pub(super) fn stopped(&mut self, files: &[(&str, &str)], at: usize) -> Stopped {
        let token = Token::after(at);
        let (mut warm, out) = self.warm(files, Some(token.clone()));
        let stopped = warm.is_stopped();
        if stopped {
            assert!(out.is_err(), "stopped, and it gave something");
            self.kept = warm.kept.take();
            self.lowering = warm.kept_lowering.take();
            self.last = warm.dev_program.take().zip(warm.debug_kept.take());
            assert!(self.kept.is_some() && self.lowering.is_some() && self.last.is_some());
        }
        Stopped {
            stopped,
            points: at - token.left(),
        }
    }

    /// The errors the warm reload of `files` says before the whole check, each with whether the cold
    /// check finds it too; what is kept stays. `None` when it is refused for something else, or not
    /// at all: start again then.
    pub(super) fn said(&mut self, files: &[(&str, &str)]) -> Option<Vec<(Mistake, bool)>> {
        let (mut warm, out) = self.warm(files, None);
        self.kept = warm.kept.take();
        self.lowering = warm.kept_lowering.take();
        self.last = warm.dev_program.take().zip(warm.debug_kept.take());
        if !matches!(out, Ok(None)) || warm.warm_errors.is_empty() {
            return None;
        }
        let mut cold = Session::new();
        let built = driver::compile_for_jit(&mut cold, &self.opts);
        let found: BTreeSet<_> = (cold.diagnostics.iter().filter(|d| d.is_error()))
            .map(|d| mistake(d, &cold.sm))
            .collect();
        assert_eq!(built.is_err(), !found.is_empty(), "{files:?}");
        let said = warm.warm_errors.iter().map(|d| mistake(d, &warm.sm));
        let found = |m: &Mistake| found.iter().any(|f| confirms(f, m));
        Some(said.map(|m| (m.clone(), found(&m))).collect())
    }

    /// The sources as `files` now (the others as they were): the warm reload from the kept
    /// check, compared with a cold build. A warm program must be the cold one, with nothing to
    /// report; a reload may refuse, but never by an internal error.
    pub(super) fn reload(&mut self, files: &[(&str, &str)]) -> Reload {
        let (mut warm, out) = self.warm(files, None);
        let out = out.unwrap_or_else(|e| panic!("{e:?}"));
        let why = warm.warm_refused.take().unwrap_or_default();
        assert!(
            !why.contains("the warm front end failed"),
            "{files:?}: {why}"
        );
        self.kept = warm.kept.take();
        assert!(
            self.kept.is_some(),
            "the kept check stays for the next reload"
        );
        let Some(program) = out else {
            // The dev loop builds this version cold and keeps a new check and lowering; a version
            // that fails to build keeps the running one's.
            let now = sources(self.dir.path());
            let now: Vec<(&str, &str)> = (now.iter())
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect();
            if let Some(next) = Differential::start(&now) {
                let roomless = self.roomless;
                *self = Differential { roomless, ..next };
            }
            return Reload::Refused(why);
        };
        let whole = warm.splice_refused.take();
        let again = warm.dev_changed.take().unwrap_or_default();
        self.again = (again.iter())
            .map(|&i| program.funcs[i].symbol.clone())
            .collect();
        self.spliced += usize::from(whole.is_none());
        self.whole = whole;
        self.literals += usize::from(warm.literals_only);
        // What the next version starts from, as `swap::reload_with` carries it.
        self.lowering = warm.kept_lowering.take();
        self.interfaces = warm.interfaces.take();
        self.last = warm.debug_kept.take().map(|k| (program.clone(), k));
        let prev = self.last_own.as_ref().or(Some(&self.base));
        self.last_own = Some(Snapshot::of_build_after(&warm, &self.opts.input, prev));
        // The reload after this one takes the copy made between saves; the first made its own.
        // Asked for by a thread with little stack, as a program's main thread may have.
        let (kept, lowering) = (self.kept.as_mut(), self.lowering.as_mut());
        std::thread::scope(|s| {
            (std::thread::Builder::new().stack_size(256 << 10))
                .spawn_scoped(s, || {
                    driver::between_saves(kept, lowering, &Default::default())
                })
                .expect("a thread")
                .join()
                .expect("no panic");
        });
        assert!((self.kept.as_ref()).is_some_and(velt_sema::KeptCheck::is_prepared));
        let mut cold = Session::new();
        // As the dev loop builds it: a lowering that is kept makes one pass less (`passes.rs`).
        cold.keep_lowering = true;
        cold.counted_seed = Some(velt_vir::CountedSeed::default());
        cold.closures_before = Some(self.closures.clone());
        cold.closures_in_place = warm.literals_only;
        self.closures = warm.closures.take().unwrap_or_default();
        if !self.roomless {
            cold.edit_room = Some(velt_loader::EditRoom::of(&self.cold_files));
        }
        let built = driver::compile_for_jit(&mut cold, &self.opts);
        let diags = cold.render_diagnostics();
        let built = built.unwrap_or_else(|e| panic!("warm, but cold fails: {e:?}\n{diags}"));
        let warm_diags = warm.render_diagnostics();
        assert_eq!(
            warm_diags, diags,
            "{files:?}: the warm diagnostics, then the cold ones"
        );
        let whole = (std::env::var_os("VELT_SPLICE_DUMP").is_some())
            .then(|| (program.to_string(), built.to_string()));
        let (warm_lines, cold_lines) = (lines(&program), lines(&built));
        let (warm, cold) = (comparable(program), comparable(built));
        if warm != cold {
            if let Some(dir) = std::env::var_os("VELT_SPLICE_DUMP") {
                let dir = std::path::PathBuf::from(dir);
                if let Some((w, c)) = &whole {
                    std::fs::write(dir.join("warm.whole.vir"), w).expect("written");
                    std::fs::write(dir.join("cold.whole.vir"), c).expect("written");
                }
                std::fs::write(dir.join("warm.vir"), &warm).expect("written");
                std::fs::write(dir.join("cold.vir"), &cold).expect("written");
            }
            let first = (warm.lines().zip(cold.lines())).find(|(w, c)| w != c);
            panic!("{files:?}: the warm program is not the cold one: {first:?}");
        }
        for (name, places) in &cold_lines {
            let now = warm_lines.get(name).unwrap_or(places);
            assert_eq!(
                now, places,
                "{files:?}: the line table of {name}, warm and cold"
            );
        }
        Reload::Warm
    }
}

/// `before` built cold, then each edit of `main.velt` (a whole new text) reloaded from it.
pub(super) fn reloads(before: &str, edits: &[String]) -> Vec<Reload> {
    let mut d = Differential::start(&[("main.velt", before)]).expect("the program builds");
    (edits.iter())
        .map(|e| d.reload(&[("main.velt", e.as_str())]))
        .collect()
}

/// `before` edited by replacing `from` with `to`, reloaded, then the edit undone.
pub(super) fn edit(before: &str, from: &str, to: &str) -> Vec<Reload> {
    assert!(before.contains(from), "{from}");
    reloads(before, &[before.replacen(from, to, 1), before.to_string()])
}

/// The first reload of `out` refused, for a reason that says `why`.
pub(super) fn refused(out: &[Reload], why: &str) {
    assert!(
        matches!(&out[0], Reload::Refused(r) if r.contains(why)),
        "{out:?}, not `{why}`"
    );
}
