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
use vpm::graph::{CBundle, GraphPackage};
use vpm::native::c_build::{leave_cores, Stop};
use vpm::PackageGraph;

/// A package's libraries being built, by their bundle's directory: how long it took, or why it failed.
type Handle = JoinHandle<Result<Duration, String>>;
type Build = (PathBuf, Stop, Handle);

static BUILDS: Mutex<Vec<Build>> = Mutex::new(Vec::new());
/// How long those that were waited for took, since it was asked last ([`took`]).
static TOOK: Mutex<Option<Duration>> = Mutex::new(None);

/// The builds begun for a program that is being checked. Dropped, they are ended.
pub(crate) struct Ahead(Stop);

/// A bundle builds all its libraries together. A crate can run build scripts of its
/// own, which stopping the compiler's child would not stop. Wait for the check.
fn can_begin(graph: &PackageGraph, package: &GraphPackage) -> bool {
    graph.allows_native(package)
        && !package
            .c_libraries
            .values()
            .any(|lib| lib.crate_dir.is_some())
}

impl Ahead {
    /// Begins the builds of the C libraries that `modules` declare functions or variables of, for `target`.
    pub(crate) fn start(
        graph: Option<&PackageGraph>,
        (sm, modules): (&SourceMap, &[SourceModule]),
        target: &str,
    ) -> Ahead {
        let stop = Stop::default();
        let Some(graph) = graph else {
            return Ahead(stop);
        };
        let mut begun: Vec<&Path> = vec![];
        let calls = (modules.iter()).filter(|m| !m.is_std && libraries(m).next().is_some());
        for module in calls {
            let Some(package) = graph.package_of(&sm.get(module.file).path) else {
                continue;
            };
            let Some(CBundle::FromSource(out)) = &package.c_bundle else {
                continue;
            };
            let built = |name: &str| {
                package
                    .c_libraries
                    .get(name)
                    .is_some_and(|l| l.is_built_for(target))
            };
            if begun.contains(&out.as_path()) || !libraries(module).any(built) {
                continue;
            }
            if !can_begin(graph, package) {
                started(out, &stop, None);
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
                    super::c_sources::build_beside(&package, &target, &ends)?;
                    Ok(since.elapsed())
                });
            started(out, &stop, build.ok());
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

/// The last build of this package may never have been asked for (a refused save, for
/// example). Its error says nothing about this build, even if a thread couldn't start.
fn started(out: &Path, stop: &Stop, build: Option<Handle>) {
    let mut builds = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    builds.retain(|(of, ..)| of != out);
    if let Some(build) = build {
        builds.push((out.to_owned(), stop.clone(), build));
    }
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

#[test]
fn only_an_allowed_package_with_no_crate_can_begin() {
    use vpm::manifest::CLibraryConfig;
    let mut graph = PackageGraph::default();
    let root = Path::new("program");
    let package = graph.add("tiny", Path::new("tiny"), Default::default());
    package.c_libraries.insert(
        "tiny".into(),
        CLibraryConfig {
            sources: vec!["native/tiny.c".into()],
            ..Default::default()
        },
    );
    let mut package = package.clone();
    graph.set_allow_native(root, &[]);
    assert!(!can_begin(&graph, &package));
    graph.set_allow_native(root, &["tiny".to_owned()]);
    assert!(can_begin(&graph, &package));
    package.c_libraries.insert(
        "other".into(),
        CLibraryConfig {
            crate_dir: Some("native/other".into()),
            ..Default::default()
        },
    );
    assert!(!can_begin(&graph, &package));
}

#[test]
fn an_error_belongs_to_the_build_that_found_it() {
    let out = Path::new("an-unasked-for-bundle");
    let stop = Stop::default();
    let fail = |why: &'static str| Some(std::thread::spawn(move || Err(why.to_owned())));
    started(out, &stop, fail("old"));
    started(out, &stop, fail("new"));
    assert_eq!(finish(out), Err("new".to_owned()));
    assert_eq!(finish(out), Ok(()));
    started(out, &stop, fail("old"));
    started(out, &stop, None);
    assert_eq!(finish(out), Ok(()));
}

#[test]
fn a_package_that_gained_a_crate_waits_without_stopping_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("package.velt"),
        r#"import type { Package } from "velt/package";
export const pkg: Package = {
    name: "tiny", version: "0.1.0",
    native: { c: { tiny: { crate: "native/tiny", headers: ["native/tiny.h"] } } },
};"#,
    )
    .unwrap();
    let mut graph = PackageGraph::default();
    let package = graph.add("tiny", root, Default::default());
    let out = root.join("target/bundle");
    package.c_bundle = Some(CBundle::FromSource(out.clone()));
    let package = package.clone();
    let stop = Stop::default();
    let ends = stop.clone();
    let job = std::thread::spawn(move || {
        super::c_sources::build_beside(&package, "x86_64-unknown-linux-gnu", &ends)?;
        Ok(Duration::ZERO)
    });
    started(&out, &stop, Some(job));
    assert_eq!(finish(&out), Ok(()));
    assert!(!stop.is_stopped());
    assert!(!out.with_extension("lock").exists());
}
