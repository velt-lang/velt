//! C libraries built beside the check: which ones a program calls shows as soon as its files are loaded,
//! and what they are built from is no part of the check. So they are begun then, and whoever needs one
//! ([`super::c_sources`]) waits for what is left of it. A program that has errors needs none: what still
//! runs is ended ([`Ahead`]).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use velt_common::SourceMap;
use velt_sema::SourceModule;
use velt_syntax::ast::ItemKind;
use vpm::graph::CBundle;
use vpm::native::c_build::{leave_cores, Stop};
use vpm::PackageGraph;

/// A package's libraries being built, by their bundle's directory: how long it took, or why it failed.
type Build = (PathBuf, Stop, JoinHandle<Result<Duration, String>>);

static BUILDS: Mutex<Vec<Build>> = Mutex::new(Vec::new());
/// How long those that were waited for took, since it was asked last ([`took`]).
static TOOK: Mutex<Option<Duration>> = Mutex::new(None);

/// The builds begun for a program that is being checked. Dropped, they are ended.
pub(crate) struct Ahead(Stop);

impl Ahead {
    /// Begins the builds of the C libraries that `modules` declare functions or variables of, for `target`.
    pub(crate) fn start(
        graph: Option<&PackageGraph>,
        (sm, modules): (&SourceMap, &[SourceModule]),
        target: &str,
    ) -> Ahead {
        let stop = Stop::default();
        let mut begun: Vec<&Path> = vec![];
        let calls = (modules.iter()).filter(|m| !m.is_std && libraries(m).next().is_some());
        for module in calls {
            let Some(package) = graph.and_then(|g| g.package_of(&sm.get(module.file).path)) else {
                continue;
            };
            let Some(CBundle::FromSource(out)) = &package.c_bundle else {
                continue;
            };
            let built = |name: &str| package.c_libraries.get(name).is_some_and(|l| l.is_built());
            if begun.contains(&out.as_path()) || !libraries(module).any(built) {
                continue;
            }
            // This thread, which goes on with the program.
            leave_cores(1);
            begun.push(out);
            let (package, target, ends) = (package.clone(), target.to_string(), stop.clone());
            let build = std::thread::Builder::new()
                .name("velt-c-sources".into())
                .spawn(move || {
                    let since = Instant::now();
                    super::c_sources::bundle_of(&package, &target, &ends)?;
                    Ok(since.elapsed())
                });
            if let Ok(build) = build {
                let mut builds = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
                builds.push((out.clone(), stop.clone(), build));
            }
        }
        Ahead(stop)
    }

    /// The program is checked: its libraries are built to their end.
    pub(crate) fn keep(mut self) {
        self.0 = Stop::default();
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// The C libraries whose functions and variables `module` declares.
fn libraries(module: &SourceModule) -> impl Iterator<Item = &str> {
    let named = module.ast.items.iter().filter_map(|item| match &item.kind {
        ItemKind::ExternFn(f) => f.c.as_ref(),
        ItemKind::Var(v) => v.c_global.as_ref(),
        _ => None,
    });
    named.map(|c| c.library.as_str())
}

/// Waits for the build of the bundle in `out` that was begun ahead, if one was. `Err`: why it failed, which
/// is told where the library is needed.
pub(super) fn finish(out: &Path) -> Result<(), String> {
    let build = {
        let mut builds = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
        let at = builds.iter().position(|(of, ..)| of == out);
        at.map(|at| builds.remove(at))
    };
    let Some((_, stop, build)) = build else {
        return Ok(());
    };
    match build.join() {
        Ok(Ok(took)) => {
            let mut longest = TOOK.lock().unwrap_or_else(|e| e.into_inner());
            *longest = Some(longest.map_or(took, |l| l.max(took)));
            Ok(())
        }
        // One that was ended says nothing of the sources, nor does a crash.
        Ok(Err(why)) if !stop.is_stopped() => Err(why),
        _ => Ok(()),
    }
}

/// How long the build ran that took longest of those waited for since this was asked last, if one was
/// begun ahead.
pub(crate) fn took() -> Option<Duration> {
    TOOK.lock().unwrap_or_else(|e| e.into_inner()).take()
}
