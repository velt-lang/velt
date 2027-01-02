//! `velt cache warm-packages`: compile what programs use of the packages somebody installed into the
//! build cache, before the first build of a program that uses them (#7066).
//!
//! `velt install`, `add` and `update` start it in the background (packages/velt-cli), and so does a
//! build that found no unit with its packages, after making that (`driver::units_background`). For
//! each package the one here depends on whose contents are fixed (vpm `PackageGraph::stored`), whoever wrote it, the compiler makes
//! up a program that names what the package exports (`driver::package_program`) and builds it in debug, for the
//! target's default CPU (`velt build`) and for this machine's (`velt run`, `velt test`). Its build leaves
//! - the unit of std with the package (velt_sema `units`), which programs that load the same modules of
//!   packages begin their check from,
//! - each function it compiles (`driver::one_go`),
//! - what it counts, for the first lowering of a program that uses the package
//!   (`driver::last_counted`).
//!
//! **It runs nothing of a package**: no generator (`BuildOptions::no_generators`), no native build; one with
//! native code is left out. The program made up is never run either.
//!
//! **No command waits for it, nor is slower for it.** It works detached, at the lowest priority and on half of
//! the cores, and steps aside for each build and check somebody waits for ([`alone`]); one at
//! a time for a build cache, by a lock that the system takes back however it ends, and who doesn't get it
//! ends at once. Not in CI nor with `VELT_CACHE_WARM=off` ([`super::warm::wanted_in_background`]), nor on a machine
//! without the memory or on its battery, as for units.
//!
//! **It only reads what is installed.** In the background nothing is installed or fetched, and no file of the
//! project written ([`Project::open`]): where a package is gone or another since the install, nothing is made.
//!
//! **Once.** A marker (`velt_build_cache::package_marker`) says that it was done or that it failed, by this
//! compiler for the contents of the package, of what it depends on, and of std. Nobody
//! hears of a failure but who runs the command himself or asks with `VELT_UNITS_SAY`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command as Child, ExitCode, Stdio};
use std::time::{Duration, Instant};

use velt_build_cache::Key;
use velt_sema::RefusedPackages;
use vpm::graph::{GraphPackage, PackageGraph};

use super::project::Project;
use super::warm;
use crate::cli::{BuildArgs, Command};
use crate::driver::{self, package_program, BuildOptions, Session};

/// One package to compile, of the project at `project`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageArgs {
    project: PathBuf,
    package: String,
    /// Where the program goes, and what it is built as.
    dir: PathBuf,
    what: What,
}

/// What a velt that [`build`] starts makes of a package's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// The unit of std with the package.
    Unit,
    /// The functions its simplest users call and what those count, for the target's default CPU.
    Plain,
    /// All its functions and what they count, for the same.
    All,
    /// The same two for this machine's CPU.
    NativePlain,
    NativeAll,
}

impl What {
    /// In this order, for a build a few seconds after the install: what `velt build` finds of the functions and
    /// begins to lower from is there after about a second, and the unit, which has all of std checked again,
    /// four seconds later. The functions are the same over std's unit alone.
    const ALL: [What; 5] = [
        What::Plain,
        What::Unit,
        What::All,
        What::NativePlain,
        What::NativeAll,
    ];

    fn name(self) -> &'static str {
        match self {
            What::Unit => "unit",
            What::Plain => "plain",
            What::All => "all",
            What::NativePlain => "native-plain",
            What::NativeAll => "native-all",
        }
    }

    fn is_plain(self) -> bool {
        matches!(self, What::Plain | What::NativePlain)
    }
}

/// The arguments after `warm-packages`.
pub fn parse_all(rest: &[String]) -> Result<Command, String> {
    let (mut background, mut dir) = (false, None);
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        match (arg.as_str(), rest.as_slice().first()) {
            ("--background", _) => background = true,
            ("--dir", Some(_)) => dir = rest.next().map(PathBuf::from),
            _ => {
                return Err("usage: `velt cache warm-packages [--background] [--dir <dir>]`".into())
            }
        }
    }
    Ok(Command::WarmPackages { background, dir })
}

/// The arguments after `warm-package`, which [`build`] makes.
pub fn parse_one(rest: &[String]) -> Result<PackageArgs, String> {
    let [project, package, dir, what] = rest else {
        return Err("usage: `velt cache warm-package <project> <package> <dir> <what>`".into());
    };
    let what = What::ALL.into_iter().find(|w| w.name() == what);
    Ok(PackageArgs {
        project: project.into(),
        package: package.clone(),
        dir: dir.into(),
        what: what.ok_or("`velt cache warm-package` makes no such thing")?,
    })
}

/// Is each step to be told of (`VELT_UNITS_SAY`)?
fn asked_to_say() -> bool {
    std::env::var_os("VELT_UNITS_SAY").is_some()
}

/// Said on the standard error, which goes nowhere in the background.
fn say(text: std::fmt::Arguments) {
    eprintln!("velt: {text}");
}

/// `velt cache warm-packages [--background] [--dir <dir>]`.
pub fn warm_packages_command(background: bool, dir: Option<&Path>) -> Result<(), String> {
    let here = std::env::current_dir().map_err(|e| format!("no current directory: {e}"))?;
    let dir = dir.map_or(here.clone(), |d| here.join(d));
    let Some(root) = crate::build_cache::root() else {
        return Ok(());
    };
    if background {
        // An install started it: its user asked for nothing of this.
        if let (Err(why), true) = (start(&dir), asked_to_say()) {
            say(format_args!("packages are not compiled ahead: {why}"));
        }
        return Ok(());
    }
    match Working::begin(&root)? {
        Some(working) => working.of(&dir),
        None => {
            say(format_args!("another velt compiles packages ahead"));
            Ok(())
        }
    }
}

/// The one process that compiles packages into the build cache at `root`.
pub(crate) struct Working {
    root: PathBuf,
    _lock: std::fs::File,
}

impl Working {
    /// `None` where another one does.
    fn begin(root: &Path) -> Result<Option<Working>, String> {
        let lock = velt_build_cache::packages_lock(root)
            .map_err(|e| format!("cannot write in `{}`: {e}", root.display()))?;
        Ok(lock.try_lock().is_ok().then(|| Working {
            root: root.to_path_buf(),
            _lock: lock,
        }))
    }

    /// Compiles the packages of the project around `dir`.
    fn of(&self, dir: &Path) -> Result<(), String> {
        let (out, held) = velt_build_cache::hold_warm_out(&self.root)
            .map_err(|e| format!("cannot write in `{}`: {e}", self.root.display()))?;
        let done = (projects(dir).iter()).try_for_each(|p| of_project(&self.root, p, &out));
        drop(held);
        let _ = std::fs::remove_dir_all(&out);
        done
    }
}

/// The background process a build started makes a unit with the packages of its program by `unit`, and then
/// what else there is to make of them: that build may be the first to meet one. Whoever looks for one at work sees it from
/// the start.
pub(crate) fn after<R>(program: &Path, unit: impl FnOnce() -> R) -> R {
    let root = crate::build_cache::root();
    let working = root.and_then(|root| Working::begin(&root).ok().flatten());
    let made = unit();
    let dir = program.parent().unwrap_or(Path::new("."));
    if let Some(Err(why)) = working.map(|w| w.of(dir)) {
        say(format_args!("packages are not compiled ahead: {why}"));
    }
    made
}

/// Starts this velt again for the packages of `dir`, detached.
fn start(dir: &Path) -> Result<(), String> {
    driver::units_background::may_start()?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this velt: {e}"))?;
    let mut cmd = Child::new(exe);
    cmd.args(["cache", "warm-packages", "--dir"])
        .arg(vpm::relpath::absolute(dir))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    warm::half_the_cores(&mut cmd, std::env::var_os("VELT_JOBS").as_deref());
    if let Some(root) = crate::build_cache::root().filter(|r| r.is_dir()) {
        warm::work_in(&mut cmd, &root);
    }
    let started = warm::spawn_detached(&mut cmd);
    started
        .map(drop)
        .map_err(|e| format!("cannot start it: {e}"))
}

/// The package around `dir`, or all members of the workspace where none is nearer.
fn projects(dir: &Path) -> Vec<PathBuf> {
    if let Some(root) = vpm::manifest::find_package_root(dir) {
        return vec![root];
    }
    let workspace = vpm::workspace::Workspace::find(dir).ok().flatten();
    let members = workspace.iter().flat_map(|ws| &ws.members);
    members.map(|m| m.dir.clone()).collect()
}

/// Compiles the packages the one at `project` depends on that aren't in the cache.
fn of_project(root: &Path, project: &Path, out: &Path) -> Result<(), String> {
    let target = BuildOptions::default().target();
    let opened = match Project::find(project, true, &target) {
        Ok(Some(opened)) => opened,
        Ok(None) => return Ok(()),
        // The workspace's next member may be installed.
        Err(why) if crate::build_cache::in_background() => {
            say(format_args!("{why}"));
            return Ok(());
        }
        Err(why) => return Err(why),
    };
    let graph = &opened.graph;
    let fixed = fixed(graph);
    let Some(own) = graph.packages().first() else {
        return Ok(());
    };
    for (name, at) in &own.dependencies {
        if !fixed.contains(name) {
            continue;
        }
        let Some(all) = with_dependencies(graph, at) else {
            continue;
        };
        if all.iter().any(|&i| graph.packages()[i].has_native_code) {
            say(format_args!(
                "`{name}` is not compiled ahead: it has native code"
            ));
            continue;
        }
        let Some(key) = key_of(graph, &all, own) else {
            continue;
        };
        let marker = velt_build_cache::package_marker(root, &key);
        // The cache may have let go since what a marker says is there.
        let failed = |t: String| t.starts_with(FAILED);
        let marked = std::fs::read_to_string(&marker);
        if marked.is_ok_and(|t| failed(t) || driver::has_starter(name)) {
            say(format_args!("`{name}` is compiled already"));
            continue;
        }
        let dir = out.join(key.hex());
        let done = build(project, name, &dir);
        let _ = std::fs::remove_dir_all(&dir);
        let said = match &done {
            Ok(without) if without.is_empty() => "done".to_string(),
            Ok(without) => format!(
                "done but for {}, which don't compile so",
                without.join(", ")
            ),
            Err(Failure { why, .. }) => format!("{FAILED}{why}"),
        };
        say(format_args!("compiling `{name}` ahead: {said}"));
        // One that was removed or changed meanwhile failed for that.
        if done.is_err_and(|f| f.passes || key_of(graph, &all, own) != Some(key)) {
            continue;
        }
        std::fs::write(&marker, format!("{said}\n{name}\n"))
            .map_err(|e| format!("cannot write `{}`: {e}", marker.display()))?;
    }
    if let Some(units) = driver::all_std::units_dir().filter(|d| driver::units_dir::is_own(d)) {
        driver::units_dir::keep_newest(&units);
    }
    Ok(())
}

/// How a marker begins of a package that nothing could be made of.
const FAILED: &str = "failed: ";

/// Why nothing was made of a package.
struct Failure {
    why: String,
    /// It says nothing of the package: the disk is full, the machine busy or switched off. It is tried again.
    passes: bool,
}

impl Failure {
    fn passing(why: impl Into<String>) -> Failure {
        Failure {
            why: why.into(),
            passes: true,
        }
    }

    fn of_package(why: impl Into<String>) -> Failure {
        Failure {
            why: why.into(),
            passes: false,
        }
    }
}

/// The packages whose contents are fixed: those that may be in std's unit, and what was fetched and depends on
/// nothing else. With `VELT_UNITS_PACKAGES=all` every one (tests).
fn fixed(graph: &PackageGraph) -> BTreeSet<String> {
    let every = std::env::var_os("VELT_UNITS_PACKAGES").is_some_and(|v| v == "all");
    let mut fixed = graph.stored();
    let packages = graph.packages();
    let fetched = |p: &GraphPackage| {
        let all = with_dependencies(graph, &p.root);
        all.is_some_and(|all| all.iter().all(|&i| packages[i].fetched))
    };
    let more = packages.iter().filter(|p| every || fetched(p));
    fixed.extend(more.map(|p| p.name.clone()));
    fixed
}

/// Where in `graph` the package at `root` and all it depends on are; `None` when one isn't there.
fn with_dependencies(graph: &PackageGraph, root: &Path) -> Option<Vec<usize>> {
    let mut all: BTreeSet<usize> = BTreeSet::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(root) = open.pop() {
        let i = graph.packages().iter().position(|p| p.root == root)?;
        if all.insert(i) {
            open.extend(graph.packages()[i].dependencies.values().cloned());
        }
    }
    Some(all.into_iter().collect())
}

/// The key of what is compiled of the packages `all`: this compiler, std, their files and what the
/// program's own package, `own`, defines in them.
fn key_of(graph: &PackageGraph, all: &[usize], own: &GraphPackage) -> Option<Key> {
    let mut key = velt_build_cache::KeyHasher::new();
    key.part(crate::build_cache::compiler_identity().hex().as_bytes());
    key.part(velt_loader::std_root()?.as_os_str().as_encoded_bytes());
    key.part(format!("{:?}", own.define).as_bytes());
    let mut contents: BTreeMap<&str, String> = BTreeMap::new();
    for &i in all {
        let package = &graph.packages()[i];
        let files = vpm::package_files::of(&package.root)?;
        contents.insert(&package.name, vpm::package_files::of_all(&files));
    }
    for (name, sum) in contents {
        key.part(name.as_bytes());
        key.part(sum.as_bytes());
    }
    Some(key.finish())
}

/// Makes all there is to make of the program of `package` in `dir`, by a velt of its own each: a package
/// that can't be in a unit still has its functions compiled. A function whose call has an error is left out
/// ([`WITHOUT`]): those, for whoever asks.
fn build(project: &Path, package: &str, dir: &Path) -> Result<Vec<String>, Failure> {
    let no = |e: std::io::Error| Failure::passing(format!("cannot begin: {e}"));
    let exe = std::env::current_exe().map_err(no)?;
    std::fs::create_dir_all(dir).map_err(no)?;
    let units = driver::all_std::units_dir();
    let mut left_out = without(dir);
    for what in What::ALL {
        if what == What::Unit && (driver::all_std::off() || dir.join(NO_UNIT).exists()) {
            continue;
        }
        // Each round leaves out what the last one refused.
        for round in 0.. {
            let (success, said) = step(&exe, what, (project, package, dir), units.as_deref())?;
            if let Some(lost) = said.lines().find(|l| l.contains(driver::NOT_STORED)) {
                return Err(Failure::passing(lost));
            }
            let now = without(dir);
            let refused = now.len() > left_out.len();
            left_out = now;
            if success || what == What::Unit {
                break;
            }
            if !refused || round == MOST_ROUNDS {
                let first = said.lines().find(|l| l.contains("error"));
                let why = first.unwrap_or("the build failed").trim();
                return Err(Failure::of_package(why));
            }
        }
    }
    Ok(left_out)
}

/// A package whose functions are refused so many times one after the other is left alone.
const MOST_ROUNDS: usize = 4;

/// Makes one piece, [`alone`]. `units`: where units are kept.
fn step(
    exe: &Path,
    what: What,
    (project, package, dir): (&Path, &str, &Path),
    units: Option<&Path>,
) -> Result<(bool, String), Failure> {
    let mut cmd = Child::new(exe);
    cmd.args(["cache", "warm-package"])
        .args([project.as_os_str(), package.as_ref(), dir.as_os_str()])
        .arg(what.name())
        .env("VELT_BUILD_STAMP", "off")
        // Also of `velt cache warm-packages` itself, which would step aside for its own.
        .env(crate::build_cache::IN_BACKGROUND, "1")
        // What it counts is to be its own, not an older start's too.
        .env(driver::COUNTED_START, "off")
        .env_remove("VELT_UNITS_MAKE")
        .env_remove(super::cpu::CPU_VAR)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    // What a process that makes a unit was started with (`driver::units_background`).
    if std::env::var_os("VELT_UNITS").is_some_and(|v| v == "2") {
        cmd.env_remove("VELT_UNITS");
    }
    let mut lock = None;
    if std::env::var_os("VELT_UNITS_PACKAGES").is_none_or(|v| v.is_empty()) {
        cmd.env("VELT_UNITS_PACKAGES", "1");
    }
    if let (What::Unit, Some(units)) = (what, units) {
        // Nobody makes a unit beside it.
        lock = driver::units_background::lock(units);
        cmd.env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", units)
            .env("VELT_UNITS_MAKE", "1");
    }
    let ended = alone(&mut cmd, dir);
    drop(lock);
    let (success, said) = ended?;
    if asked_to_say() {
        eprint!("{said}");
    }
    Ok((success, said))
}

/// Runs `cmd` to its end while nobody compiles anything he waits for: it is ended when somebody does, and
/// begun again once he is done. What it had put in the cache by then stays, whole. Did it succeed, and what
/// did it say?
fn alone(cmd: &mut Child, dir: &Path) -> Result<(bool, String), Failure> {
    /// How soon it is ended.
    const LOOKS: Duration = Duration::from_millis(10);
    /// Somebody who works on and on has it another time.
    const MOST_TIMES: usize = 50;
    const MOST_WAIT: Duration = Duration::from_secs(10 * 60);
    let root = crate::build_cache::root();
    let root = root.ok_or_else(|| Failure::passing("the build cache is off"))?;
    let said = dir.join("said.txt");
    for _ in 0..MOST_TIMES {
        let waits = Instant::now();
        while velt_build_cache::is_at_work(&root) {
            if waits.elapsed() > MOST_WAIT {
                return Err(Failure::passing(BUSY));
            }
            std::thread::sleep(LOOKS * 5);
        }
        let no = |e: std::io::Error| Failure::passing(format!("cannot start it: {e}"));
        cmd.stderr(std::fs::File::create(&said).map_err(no)?);
        let mut child = cmd.spawn().map_err(no)?;
        let ended = loop {
            if let Some(status) = child.try_wait().map_err(no)? {
                break Some(status);
            }
            if velt_build_cache::is_at_work(&root) {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(LOOKS);
        };
        if let Some(status) = ended {
            // Killed, by a system short of memory or going down, or too slow a machine, or the package is gone.
            if status.code().is_none_or(|c| c == i32::from(NOT_NOW)) {
                return Err(Failure::passing(format!("it ended early ({status})")));
            }
            let said = std::fs::read(&said).unwrap_or_default();
            return Ok((
                status.success(),
                String::from_utf8_lossy(&said).into_owned(),
            ));
        }
    }
    Err(Failure::passing(BUSY))
}

/// The file beside the programs that says the package can be in no unit, which the first of them found: none is
/// tried.
const NO_UNIT: &str = "no-unit.txt";

/// Why nothing was made for now: other commands compile all the time.
const BUSY: &str = "the machine is busy with other builds";

/// The file beside the programs with the functions left out of them, one a line.
const WITHOUT: &str = "without.txt";

fn without(dir: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join(WITHOUT)).unwrap_or_default();
    text.lines().map(str::to_string).collect()
}

/// Notes the functions of the program `main` whose calls `sess` has errors for: each is on a line of its
/// own. `false` when an error is of none.
fn leave_out(sess: &Session, dir: &Path, main: &Path) -> bool {
    let mut left_out = without(dir);
    let before = left_out.len();
    let errors = sess.diagnostics.iter().filter(|d| d.is_error());
    for span in errors.filter_map(|d| d.labels.first()).map(|l| l.span) {
        let file = sess.sm.get(span.file);
        let at = file.text().get(..span.lo as usize);
        let Some(at) = at.filter(|_| file.path == main) else {
            continue;
        };
        let line = file.text().lines().nth(at.matches('\n').count());
        let name = line.and_then(package_program::function_of);
        if let Some(name) = name.filter(|n| !left_out.iter().any(|l| l == n)) {
            left_out.push(name.to_string());
        }
    }
    let text = left_out.join("\n");
    left_out.len() > before && std::fs::write(dir.join(WITHOUT), text).is_ok()
}

/// The exit code of one that reached its time limit, or whose project isn't installed any more: that says
/// nothing of the package.
const NOT_NOW: u8 = 75;

/// `velt cache warm-package`: makes the program of one package up and builds it.
pub fn warm_package_command(args: &PackageArgs) -> ExitCode {
    std::thread::spawn(|| {
        std::thread::sleep(driver::units_background::TIME_LIMIT);
        eprintln!("error: it takes more than five minutes");
        std::process::exit(i32::from(NOT_NOW));
    });
    let project = match Project::find(&args.project, true, &BuildOptions::default().target()) {
        Ok(Some(project)) => project,
        found => {
            eprintln!(
                "error: {}",
                found.err().unwrap_or("no package is there".into())
            );
            return ExitCode::from(NOT_NOW);
        }
    };
    let mut sess = Session::new();
    match one(args, project, &mut sess) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            super::build::report(&sess, false);
            eprintln!("error: {why}");
            ExitCode::from(1)
        }
    }
}

fn one(args: &PackageArgs, project: Project, sess: &mut Session) -> Result<(), String> {
    let mut graph = project.graph;
    let at = graph
        .packages()
        .first()
        .and_then(|p| p.dependencies.get(&args.package));
    let at = at.ok_or("the package doesn't depend on it")?.clone();
    // The program is of no package: it imports the one, and the project's stays the first, whose
    // `define`s are the build's.
    graph.add("", &args.dir, BTreeMap::from([(args.package.clone(), at)]));
    let plain = args.what.is_plain();
    // Each has a place of its own, by which the next build of it knows it.
    let main = args.dir.join(if plain { "plain.velt" } else { "all.velt" });
    let roots = package_program::of_entry(&graph, &main, &args.package)?;
    if roots.left_out > 0 {
        say(format_args!(
            "`{}` exports more functions than are compiled ahead ({}): {} are left out",
            args.package,
            package_program::MOST_ROOTS,
            roots.left_out
        ));
    }
    let text = package_program::text(&args.package, &roots, plain, &without(&args.dir))
        .ok_or("it exports no function")?;
    std::fs::write(&main, text).map_err(|e| format!("cannot write `{}`: {e}", main.display()))?;
    let build = BuildArgs {
        input: Some(main.clone()),
        output: Some(args.dir.join("out")),
        cpu: matches!(args.what, What::NativePlain | What::NativeAll).then(|| "native".to_string()),
        no_generators: true,
        ..BuildArgs::default()
    };
    let mut opts = super::build::build_options(&build)?;
    opts.packages = Some(graph);
    // As `velt build` has them, and `velt run` hasn't.
    opts.debug_vars = matches!(args.what, What::Plain | What::All);
    velt_sema::program_is_made_up();
    if args.what == What::Unit {
        velt_sema::make_only_with_packages();
        let scope = driver::all_std::for_units(driver::CheckScope::default(), &opts);
        let scope = scope.map_err(|_| "std's files can't be read")?;
        let _ = driver::check_with(sess, &opts, &scope);
        return match velt_sema::have_packages_unit() {
            true => Ok(()),
            false => Err(match velt_sema::refused_packages() {
                Some(RefusedPackages::ForThem(why) | RefusedPackages::ForTheProgram(why)) => why,
                None => "no unit was made".into(),
            }),
        };
    }
    let built = driver::build(sess, &opts);
    if let velt_sema::PackagesFit::Not(why) = sess.packages_fit {
        let _ = std::fs::write(args.dir.join(NO_UNIT), why);
    }
    built.map_err(|e| match e {
        driver::BuildError::Diagnostics => {
            leave_out(sess, &args.dir, &main);
            "it has errors".to_string()
        }
        driver::BuildError::Failed(why) | driver::BuildError::Ice(why) => why,
    })?;
    let start = match plain {
        true => driver::Start::Plain,
        false => driver::Start::All,
    };
    let mut programs = warm::user_programs();
    programs.push(main);
    driver::leave_starter(&args.package, start, &programs);
    Ok(())
}
