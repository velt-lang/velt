//! A program reloaded version after version, as the dev loop carries it, each compared with a
//! cold build of the same sources.

use std::path::Path;
use std::sync::atomic::Ordering;

use velt_vir::vir::Program;

use super::super::compare::comparable;
use super::super::warm_harness::lines;
use crate::dev::edits::{located_since, Snapshot};
use crate::driver::renewed_for_tests::{HELD, STOPPED};
use crate::driver::{self, BuildOptions, Session};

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
    /// How many more stayed within their functions (velt_sema `kept_within`).
    pub(super) within: usize,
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
    /// Each version also is what a process that is handed it asks of a build of its sources, with nothing to mend
    /// (`swap/behind.rs`).
    pub(super) handed: bool,
    /// What the running version counts.
    pub(super) seed: velt_vir::CountedSeed,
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
        Differential::start_from(files, root, Default::default())
    }

    /// [`Self::start_at`] of a version that follows one whose counted types are `seed`: they stay counted.
    fn start_from(
        files: &[(&str, &str)],
        root: &str,
        seed: velt_vir::CountedSeed,
    ) -> Option<Differential> {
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
            sess.packs_after = Some(0);
            sess.interfaces = Some(Default::default());
            sess.counted_seed = Some(seed.clone());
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
        let mut last = sess.debug_kept.take().map(|k| (built, k));
        // What the dev loop does before it waits for a save: a reload then has a copy and the
        // passes' answers, and most bodies are put away.
        driver::between_saves(Some(&mut kept), None, last.as_mut(), &Default::default());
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
            within: 0,
            whole: None,
            again: vec![],
            interfaces: sess.interfaces.take(),
            last_own: None,
            closures: sess.closures.take().unwrap_or_default(),
            seed: sess.counted_seed.take().expect("counted types"),
            roomless: false,
            handed: false,
        })
    }

    /// The sources as `files` now (the others as they were): the warm reload from the kept
    /// check, compared with a cold build. A warm program must be the cold one, with nothing to
    /// report; a reload may refuse, but never by an internal error.
    pub(super) fn reload(&mut self, files: &[(&str, &str)]) -> Reload {
        write(self.dir.path(), files);
        let mut warm = Session::new();
        warm.kept = self.kept.take();
        warm.kept_lowering = self.lowering.take();
        if let Some((program, kept)) = self.last.take() {
            warm.dev_program = Some(program);
            warm.debug_kept = Some(kept);
        }
        warm.interfaces = Some(Default::default());
        warm.running = self.interfaces.clone();
        warm.counted_seed = Some(self.seed.clone());
        warm.closures_before = Some(self.closures.clone());
        let (base, input) = (self.base.clone(), self.opts.input.clone());
        let last_own = self.last_own.clone();
        let edited = move |s: &Session| {
            let prev = last_own.as_ref().or(Some(&base));
            let now = Snapshot::of_build_after(s, &input, prev);
            located_since(&base, last_own.as_ref(), &now)
        };
        let out = driver::compile_for_jit_warm(&mut warm, &self.opts, &self.cold_files, edited);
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
            if let Some(next) = Differential::start_from(&now, "main.velt", self.seed.clone()) {
                let (roomless, handed) = (self.roomless, self.handed);
                *self = Differential {
                    roomless,
                    handed,
                    ..next
                };
            }
            return Reload::Refused(why);
        };
        let whole = warm.splice_refused.take();
        let again = warm.dev_changed.take().unwrap_or_default();
        self.again = (again.functions.iter())
            .map(|&i| program.funcs[i].symbol.clone())
            .collect();
        self.spliced += usize::from(whole.is_none());
        self.whole = whole;
        self.literals += usize::from(warm.literals_only);
        let asked = (self.kept.as_ref()).and_then(|k| k.not_within_its_functions());
        self.within += usize::from(!warm.literals_only && asked.is_none());
        // What the next version starts from, as `swap::reload_with` carries it.
        self.lowering = warm.kept_lowering.take();
        self.interfaces = warm.interfaces.take();
        self.last = warm.debug_kept.take().map(|k| (program.clone(), k));
        let prev = self.last_own.as_ref().or(Some(&self.base));
        self.last_own = Some(Snapshot::of_build_after(&warm, &self.opts.input, prev));
        // The reload after this one takes the copy made between saves; the first made its own.
        // Asked for by a thread with little stack, as a program's main thread may have.
        let (kept, lowering) = (self.kept.as_mut(), self.lowering.as_mut());
        let last = self.last.as_mut();
        std::thread::scope(|s| {
            (std::thread::Builder::new().stack_size(256 << 10))
                .spawn_scoped(s, || {
                    driver::between_saves(kept, lowering, last, &Default::default())
                })
                .expect("a thread")
                .join()
                .expect("no panic");
        });
        assert!((self.kept.as_ref()).is_some_and(velt_sema::KeptCheck::is_prepared));
        self.seed = warm.counted_seed.take().expect("counted types");
        let closures = warm.closures.take().unwrap_or_default();
        let closures = std::mem::replace(&mut self.closures, closures);
        let room = (!self.roomless).then(|| velt_loader::EditRoom::of(&self.cold_files));
        let build = |seed: velt_vir::CountedSeed| {
            let mut cold = Session::new();
            // As the dev loop builds it: a lowering that is kept makes one pass less (`passes.rs`).
            cold.keep_lowering = true;
            cold.packs_after = Some(0);
            cold.counted_seed = Some(seed);
            cold.closures_before = Some(closures.clone());
            cold.closures_in_place = warm.literals_only;
            // What the running version's functions may assume of their arguments holds for the next one.
            cold.dev_params = warm.dev_params.clone();
            cold.edit_room = room.clone();
            let built = driver::compile_for_jit(&mut cold, &self.opts);
            (cold, built)
        };
        // From what the running version counts, as the check behind one that was handed over is.
        let (mut cold, built) = build(self.seed.clone());
        let diags = cold.render_diagnostics();
        let built = built.unwrap_or_else(|e| panic!("warm, but cold fails: {e:?}\n{diags}"));
        let built = built.whole().into_owned();
        let warm_diags = warm.render_diagnostics();
        assert_eq!(
            warm_diags, diags,
            "{files:?}: the warm diagnostics, then the cold ones"
        );
        assert!(
            program.funcs.iter().any(|f| f.is_packed()),
            "most bodies were put away"
        );
        if self.handed {
            let sources = cold.counted_seed.take().expect("counted types");
            let counted = self.seed.clone().beyond(&sources);
            assert!(counted.is_ok(), "{files:?}: {counted:?}");
            let whole = |p: &Program| velt_codegen_cl::Whole::of(p);
            let unlike = whole(&program).unlike(&whole(&built));
            assert!(unlike.is_empty(), "{files:?}: {unlike:?}");
        }
        let program = program.whole().into_owned();
        let whole = (std::env::var_os("VELT_SPLICE_DUMP").is_some())
            .then(|| (program.to_string(), built.to_string()));
        let (warm_lines, mut cold_lines) = (lines(&program), lines(&built));
        let (warm, cold) = comparable(program.clone(), built);
        // That build may count a type for the seed alone, which the warm program doesn't: then the warm one is
        // what a build without the seed makes, and its values are laid out as the seed it hands on says. (Of that
        // seed's other parts nothing is compared: what is borrowed inside counted objects, the names called or written
        // through an `any`, the slots, the `await` steps, whether a collection runs code. It may keep more of these.)
        let without_seed = (warm != cold).then(|| {
            let (mut nothing, built) = build(Default::default());
            let built = built.expect("built with the seed").whole().into_owned();
            let places = lines(&built);
            let (warm, built) = comparable(program, built);
            let counted = nothing.counted_seed.take().expect("counted types");
            let same = self.seed.knows_all_of(&counted)
                && self.seed.representation_change(&counted).is_none()
                && counted.representation_change(&self.seed).is_none();
            (same && built == warm).then_some(places)
        });
        if let Some(Some(places)) = without_seed {
            cold_lines = places;
        } else if warm != cold {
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

impl Differential {
    /// Makes the kept check again of the version at hand, as the dev loop does behind the program
    /// (`Carried::renew`): `Err`, why it stays as it was, and `None` where one that waits ended it.
    pub(super) fn renew(&mut self, waiting: &velt_sema::Waiting) -> Option<Result<(), String>> {
        let mut sess = Session::new();
        sess.keep_check = true;
        sess.interfaces = Some(Default::default());
        sess.closures_before = Some(self.closures.clone());
        let kept = self.kept.as_ref().expect("a kept check");
        let files = driver::files_with_later(kept, &self.cold_files);
        let lowering = self.lowering.as_ref().expect("a kept lowering");
        let mut leaving = driver::Leaving::default();
        let same = |s: &Session| match (&s.interfaces, &self.interfaces) {
            (Some(is), Some(was)) if was.changes(is).iter().any(|c| !c.is_undeclared()) => {
                Err(format!("its interfaces are others: {:?}", was.changes(is)))
            }
            _ => Ok(()),
        };
        // (What these say is the process's.)
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let saved = waiting.load(Ordering::Relaxed);
        HELD.store(saved, Ordering::Relaxed);
        let with = (waiting, &mut leaving);
        let done = driver::check_again(sess, &self.opts, lowering, &files, with, same);
        // The save may be taken before the check has looked: that ends all the same, and doesn't go on to its end
        // while the next one waits for it.
        waiting.store(false, Ordering::Relaxed);
        HELD.store(false, Ordering::Relaxed);
        leaving.wait();
        assert!(!saved || STOPPED.load(Ordering::Relaxed), "it went on");
        let mut sess = match done? {
            Ok(sess) => sess,
            Err(why) => return Some(Err(why)),
        };
        self.kept = sess.kept.take();
        self.base = Snapshot::of_build(&sess, &self.opts.input);
        self.cold_files = driver::copy_files(&sess.sm);
        driver::between_saves(self.kept.as_mut(), None, None, waiting);
        Some(Ok(()))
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
