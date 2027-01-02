//! `velt cache warm`: compile std into the build cache before a first build needs it (#1612).
//!
//! Debug builds link std's functions as objects optimized by LLVM where the build cache has them
//! (`std_cache::serve`): without them a program runs std's hot loops up to three
//! times slower. So the warm-up programs (`<prefix>/share/velt/warm/`, those its `programs.txt`
//! lists; in a checkout, the files that list names) are the benchmarks of std's hot code: seconds of
//! work, which every install does in the background, at the lowest priority and on half of the cores.
//! Each is built in debug, as an executable (what `velt build`, `velt run` and `velt test` build: an
//! object alone compiles some code differently), with `VELT_STD_OBJECT_FILL`: one object serves every
//! CPU.
//!
//! The rest of a debug program's functions is compiled by Cranelift, each kept in the cache under its
//! lowered code (`driver::one_go`). So after those come the programs of `users/` ([`users`]), a server, a
//! client and one with regular expressions, built as any program is, for this machine's CPU (what `velt run`
//! and `velt test` build for) and for the target's default CPU (what `velt build` builds for): a program
//! that does what they do finds std's functions compiled. They use std alone: no package is part of a
//! toolchain.
//!
//! Before all of them comes the object of every prebuilt hook module a debug build
//! links (`std_cache::prebuilt`), which an installed velt has already.
//!
//! With `--all` (minutes, for CI and for measuring) it also builds the programs of `all.txt`, which
//! together reach most of std and its common generic instances, and the prebuilt hook modules' objects
//! of `--release --cpu native` and of each WebAssembly target (`WASM_HOOK_TARGETS`). Nothing is built
//! in release, whose builds link no function kept so (`std_cache::Use::Carried`).
//!
//! A marker per
//! toolchain (`<cache>/warm/<key>`) makes later runs return at once, also after a run where some
//! programs failed but not all (the marker names them: they would only fail again); the toolchain installers
//! start `velt cache warm --background` after installing a version, except in CI (`$CI` set),
//! whose cache goes with the runner, and when `$VELT_CACHE_WARM` is `off`.
//!
//! It first makes std's unit on disk for the std it finds (velt_sema `units`, #2943), in the build
//! cache or `VELT_UNITS_DISK`, where the toolchain's own (`lib/std-unit`) doesn't serve: checks and
//! debug builds start from it (`units_lowering::load`). A build that finds none is a whole-program
//! build instead, and starts making it in the background (`driver::units_background`).
//! `VELT_UNITS=off` makes none. Made whether or not the build cache is warm: an edit of std needs a
//! unit of its own.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use velt_build_cache::Warmed;

/// The CPUs the programs of `users/` are built for: this machine's, then the target's default.
const CPUS: [Option<&str>; 2] = [Some("native"), None];

/// Without clang nothing is compiled by LLVM.
fn has_clang() -> bool {
    velt_codegen_llvm::find_clang().is_some()
}

/// The marker of this warm-up in the build cache at `root`, and the one of all there is.
fn marker(root: &Path, all: bool) -> (PathBuf, PathBuf) {
    let marker = |kind| velt_build_cache::warm_marker(root, &toolchain_key(), kind);
    let whole = marker(Warmed::All);
    let marker = match has_clang() {
        _ if all => whole.clone(),
        true => marker(Warmed::Objects),
        false => marker(Warmed::Code),
    };
    (marker, whole)
}

/// The lock of the warm-up that leaves `marker`, until it is dropped: one per toolchain at a time.
/// `None` where another one has it, which does the work.
fn take_lock(root: &Path, marker: &Path) -> Result<Option<std::fs::File>, String> {
    std::fs::create_dir_all(marker.parent().unwrap_or(root))
        .map_err(|e| format!("cannot create `{}`: {e}", root.display()))?;
    let lock = std::fs::File::create(marker.with_extension("lock"))
        .map_err(|e| format!("cannot create a lock in `{}`: {e}", root.display()))?;
    Ok(lock.try_lock().is_ok().then_some(lock))
}

/// `velt cache warm [--all] [--background]`.
pub fn warm_command(background: bool, all: bool) -> Result<(), String> {
    if background && !wanted_in_background() {
        return Ok(());
    }
    // One in the background has its lock before it writes anything: a warm-up beside it, on all the cores,
    // would else overtake it and say that the cache is warm while this one still writes there.
    let early = match crate::build_cache::root() {
        Some(root) if !background && crate::build_cache::in_background() => {
            take_lock(&root, &marker(&root, all && has_clang()).0)
                .ok()
                .flatten()
        }
        _ => None,
    };
    if !background {
        // Without it checks are whole-program, as before: no reason to warm nothing else.
        if let Err(e) = make_std_unit() {
            eprintln!("velt: {e}");
        }
    }
    let Some(root) = crate::build_cache::root() else {
        eprintln!("velt: the build cache is off ($VELT_BUILD_CACHE): nothing to warm");
        return Ok(());
    };
    // Also with a warm cache: std's unit may be gone, or be another std's, which only the
    // warm-up itself looks at. It ends at once when nothing is missing.
    if background {
        start_in_background(all)?;
        // Said here: nobody reads what the one in the background says.
        return warm_dir().map(drop).ok_or_else(no_programs);
    }
    make_std_known();
    let Some(dir) = warm_dir() else {
        return Err(no_programs());
    };
    let clang = has_clang();
    let all = all && clang;
    let (marker, whole) = marker(&root, all);
    if marker.is_file() || whole.is_file() {
        eprintln!("velt: the build cache is warm for this velt already");
        return Ok(());
    }
    let lock = match early {
        Some(lock) => Some(lock),
        None => take_lock(&root, &marker)?,
    };
    let Some(_lock) = lock else {
        eprintln!("velt: the build cache is being warmed by another velt");
        return Ok(());
    };
    let programs = programs(&dir, all);
    // The objects are thrown away: what counts is what codegen stored in the cache.
    let (out, held) = velt_build_cache::hold_warm_out(&root)
        .map_err(|e| format!("cannot create a directory in `{}`: {e}", root.display()))?;
    let started = std::time::Instant::now();
    let mut failed = vec![];
    // The cache didn't take what a program compiled: a full disk, most likely.
    let mut lost = false;
    let mut hooks_failed = vec![];
    let users = users(&dir);
    if clang {
        // First, so that the programs are compiled as later builds compile them, linking those
        // objects (without the modules' code, and with the hooks objects call out to exported). An
        // installed velt has them already (`std_cache::shipped`).
        hooks_failed.extend(prebuilt_hooks(HooksOf::Debug));
    }
    // Debug builds only: a release build links none of the functions one would store.
    // The objects are the default CPU's for every build. Those of `users/` come after them: they link those
    // objects, as a user's program does, and code that calls one is other code than code whose
    // callee is in the program.
    let hot = programs.iter().map(|p| (p, None)).collect();
    let kept = (CPUS.iter())
        .flat_map(|&cpu| users.iter().map(move |p| (p, cpu)))
        .collect();
    for (builds, how) in [(hot, Builds::Objects), (kept, Builds::AsUsers)] {
        let builds: Vec<(&PathBuf, Option<&str>)> = builds;
        let done = side_by_side(builds.len(), at_once(), |n| {
            let (program, cpu) = builds[n];
            compile(program, cpu, how, &out.join(n.to_string()))
        });
        for ((program, _), done) in builds.iter().zip(done) {
            let name = program.display().to_string();
            lost |= done == Done::NotStored;
            if done == Done::Failed && !failed.contains(&name) {
                failed.push(name);
            }
        }
    }
    if all {
        hooks_failed.extend(prebuilt_hooks(HooksOf::Others));
    }
    drop(held);
    let _ = std::fs::remove_dir_all(&out);
    if lost {
        return Err(format!(
            "some of what was compiled {} (is the disk full?); the next `velt cache warm` makes it",
            crate::driver::NOT_STORED
        ));
    }
    eprintln!(
        "velt: warmed the build cache with {} programs in {:.1}s",
        programs.len() + users.len(),
        started.elapsed().as_secs_f64()
    );
    // The marker is written when some program compiled: one that no longer compiles warms
    // nothing, but the others did their part, and a run again would only fail on it again, after
    // building every other program once more (each background warm-up, each install). When none
    // did, what failed is likely this machine (no linker, no runtime), and a later run retries.
    if failed.len() < programs.len() + users.len() {
        std::fs::write(&marker, marker_text(&failed))
            .map_err(|e| format!("cannot write `{}`: {e}", marker.display()))?;
    }
    failures(&failed, &hooks_failed).map_or(Ok(()), Err)
}

/// `velt cache hooks --out <dir> [--target <triple>]`: write the object and manifest of every
/// prebuilt hook module into `<out>/<target>`, `out` being a toolchain's `lib/hooks`
/// (`std_cache::shipped`), compiled for `target` (default: the host) and its default CPU. For
/// packaging a release: any module whose object cannot be made is an error, so a release never
/// ships without one unnoticed.
pub fn hooks_command(out: &Path, target: Option<&str>) -> Result<(), String> {
    let target = match target {
        Some(t) => t.to_string(),
        None => crate::driver::BuildOptions::default().target(),
    };
    let made = crate::driver::prebuilt_ship(out, &target);
    let failed: Vec<String> = (made.iter())
        .filter_map(|(module, r)| Some(format!("{module}: {}", r.as_ref().err()?)))
        .collect();
    if !failed.is_empty() {
        return Err(format!(
            "some prebuilt hook modules did not compile: {}",
            failed.join("; ")
        ));
    }
    eprintln!(
        "velt: wrote {} prebuilt hook modules to {}",
        made.len(),
        out.join(&target).display()
    );
    Ok(())
}

/// `velt cache std-snapshot --out <dir>`: the snapshot of every std file this `velt` finds, for
/// its version, in `<dir>/std.snapshot` (velt_loader `std_snapshot.rs`), and what a check knows of
/// std's functions without their bodies, in `<dir>/std.known` (`driver::std_known`).
pub fn std_snapshot_command(out: &Path) -> Result<(), String> {
    let std_root = velt_loader::std_root().ok_or("no std root")?;
    let version = crate::build_cache::version_identity();
    let n = velt_loader::write_shipped_std_snapshot(&std_root, version, out)?;
    eprintln!(
        "velt: wrote the snapshot of {n} std files to {}",
        out.join("std.snapshot").display()
    );
    let (path, size) = crate::driver::std_known::ship(out)?;
    eprintln!(
        "velt: wrote what std's functions throw to {} ({} KB)",
        path.display(),
        size / 1024
    );
    Ok(())
}

/// `velt cache std-unit --out <dir>`: std checked as a unit of its own, for this `velt`'s version and
/// its std, in `<dir>`, a toolchain's `lib/std-unit` (`driver::units_key`).
pub fn std_unit_command(out: &Path) -> Result<(), String> {
    let env = crate::driver::units_key::ship(out).map_err(|e| format!("{}: {e}", out.display()))?;
    std_unit(out, true, Some(env))?;
    eprintln!("velt: wrote std's unit to {}", out.display());
    Ok(())
}

/// `velt cache std-functions --out <dir>`: compile std's `@noInline` functions, as the programs a toolchain
/// carries for warming up use them, into `<dir>/<target>.bin`, a toolchain's `lib/std-functions`
/// (`std_cache::carried`). For packaging a release: a program or a function that fails is an error.
pub fn std_functions_command(out: &Path) -> Result<(), String> {
    let dir = warm_dir().ok_or_else(no_programs)?;
    let mut all = programs(&dir, true);
    all.extend(users(&dir));
    let work = out.join(format!("making-{}", std::process::id()));
    let (objects, built) = (work.join("objects"), work.join("built"));
    let said = |e: std::io::Error| format!("{}: {e}", work.display());
    std::fs::create_dir_all(&objects).map_err(said)?;
    std::fs::create_dir_all(&built).map_err(said)?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this velt: {e}"))?;
    let failed = side_by_side(all.len(), at_once(), |n| {
        let made = Command::new(&exe)
            .args(["build", "--release"])
            .arg(&all[n])
            .arg("-o")
            .arg((built.join(n.to_string())).with_extension(std::env::consts::EXE_EXTENSION))
            .env("VELT_BUILD_STAMP", "off")
            .env(crate::driver::COLLECT_FUNCTIONS, &objects)
            .env_remove(super::cpu::CPU_VAR)
            .stdin(Stdio::null())
            .output();
        let name = all[n].display();
        let said = match &made {
            Ok(made) => String::from_utf8_lossy(&made.stderr).into_owned(),
            Err(e) => e.to_string(),
        };
        let lacks = said.contains(crate::driver::NOT_COLLECTED);
        (lacks || !made.is_ok_and(|m| m.status.success())).then(|| format!("{name}: {said}"))
    });
    let failed: Vec<String> = failed.into_iter().flatten().collect();
    let target = crate::driver::BuildOptions::default().target();
    let packed = match failed.is_empty() {
        true => crate::driver::pack_functions(&objects, out, &target).map_err(said),
        false => Err(format!(
            "some of std's functions did not compile: {}",
            failed.join("; ")
        )),
    };
    let _ = std::fs::remove_dir_all(&work);
    let (count, size) = packed?;
    eprintln!(
        "velt: wrote {count} of std's functions ({} KB) to {}",
        size / 1024,
        out.display()
    );
    Ok(())
}

/// What a warm-up that had failures says: the programs that did not compile, then the prebuilt
/// hook modules; `None` without either.
fn failures(programs: &[String], hooks: &[String]) -> Option<String> {
    let mut said = vec![];
    if !programs.is_empty() {
        said.push(format!(
            "some warm-up programs did not compile: {}",
            programs.join(", ")
        ));
    }
    if !hooks.is_empty() {
        said.push(format!(
            "some prebuilt hook modules did not compile: {}",
            hooks.join("; ")
        ));
    }
    (!said.is_empty()).then(|| said.join("\n"))
}

/// The WebAssembly targets whose prebuilt objects `velt cache warm` stores too: what builds for
/// one link (velt_common `std_hooks/prebuilt.rs` `for_target`), among them the executor in
/// Velt's (`EXECUTOR`), each one object for debug and release builds alike (the target's default
/// CPU).
const WASM_HOOK_TARGETS: &[&str] = &["wasm32-wasip1", "wasm32-unknown-unknown"];

/// Whose prebuilt hook module objects [`prebuilt_hooks`] stores.
#[derive(Clone, Copy)]
enum HooksOf {
    /// What every build links but those of [`HooksOf::Others`]: the default CPU's, also a debug
    /// build's with `--cpu native` and a release build's without `--cpu`.
    Debug,
    /// What a release build with `--cpu native` links, and builds for [`WASM_HOOK_TARGETS`].
    Others,
}

/// Compile and store the object of every prebuilt hook module the cache lacks
/// (`std_cache::prebuilt`) for the builds `of` names: a warm-up program reaches only some of the
/// modules. The modules that failed, with why.
///
/// In this process: an internal error there is one failure, not the end of the warm-up before its
/// marker (every later warm-up would build everything again).
fn prebuilt_hooks(of: HooksOf) -> Vec<String> {
    let default = crate::driver::BuildOptions::default;
    let builds = match of {
        HooksOf::Debug => vec![("default CPU", default())],
        HooksOf::Others => {
            let native = crate::driver::BuildOptions {
                release: true,
                cpu: Some("native".into()),
                ..default()
            };
            let wasm = WASM_HOOK_TARGETS.iter().map(|&target| {
                let target_of = crate::driver::BuildOptions {
                    target: Some(target.to_string()),
                    ..default()
                };
                (target, target_of)
            });
            std::iter::once(("native", native)).chain(wasm).collect()
        }
    };
    let warm = || {
        let mut failed = vec![];
        for (name, opts) in &builds {
            for (module, stored) in crate::driver::prebuilt_warm(opts) {
                if let Err(why) = stored {
                    failed.push(format!("{module} ({name}): {why}"));
                }
            }
        }
        failed
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(warm))
        .unwrap_or_else(|_| vec!["the prebuilt hook modules: an internal error".into()])
}

/// What the marker holds: this velt's version line, then the warm-up programs that failed.
fn marker_text(failed: &[String]) -> String {
    let mut text = crate::commands::version::version_line();
    for f in failed {
        text.push_str(&format!("\nfailed: {f}"));
    }
    text
}

/// Whether the installers' background warm-up should run: not in CI (`$CI`), whose cache is
/// thrown away with the runner, nor when `$VELT_CACHE_WARM` is `off`.
pub(crate) fn wanted_in_background() -> bool {
    let set = |name: &str| std::env::var(name).is_ok_and(|v| !v.is_empty());
    let off = std::env::var("VELT_CACHE_WARM").is_ok_and(|v| crate::build_cache::is_off(&v));
    !set("CI") && !off
}

/// What became of a build ([`compile`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Done {
    Compiled,
    Failed,
    /// The cache didn't take all it compiled, or can't have: the disk is full ([`has_room`]).
    NotStored,
}

/// How many programs are built side by side: a build is on one core for half of its time.
fn at_once() -> usize {
    (velt_vir::parallel::jobs() / 2).clamp(1, 4)
}

/// `work` of each number below `count`, `at_once` of them at a time: what each gave, in order.
fn side_by_side<R: Send>(count: usize, at_once: usize, work: impl Fn(usize) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let one = || {
        let mut done = vec![];
        loop {
            let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n >= count {
                return done;
            }
            done.push((n, work(n)));
        }
    };
    let mut all: Vec<(usize, R)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..at_once.min(count)).map(|_| scope.spawn(one)).collect();
        let done = threads
            .into_iter()
            .map(|t| t.join().expect("ICE: a warm-up's build panicked"));
        done.flatten().collect()
    });
    all.sort_by_key(|(n, _)| *n);
    all.into_iter().map(|(_, r)| r).collect()
}

/// What a warm-up program is built for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Builds {
    /// The objects of std's hot functions.
    Objects,
    /// The functions a build of a user's program keeps.
    AsUsers,
}

/// Build `program` as a debug executable `out` (its own, as builds of one wait for each other) for `cpu` by a child `velt build`, so one program that fails stops nothing else. The build stamp is off: an unchanged
/// stamp would skip codegen.
fn compile(program: &Path, cpu: Option<&str>, how: Builds, out: &Path) -> Done {
    let Ok(exe) = std::env::current_exe() else {
        return Done::Failed;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("build")
        .arg(program)
        .arg("-o")
        .arg(out.with_extension(std::env::consts::EXE_EXTENSION))
        .env("VELT_BUILD_STAMP", "off")
        .env_remove(super::cpu::CPU_VAR)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    if how == Builds::Objects {
        cmd.env("VELT_STD_OBJECT_FILL", "1");
    }
    if let Some(cpu) = cpu {
        // As `velt run` and `velt test` build: their code has no variables for a debugger.
        cmd.args(["--cpu", cpu]).env("VELT_DEBUG_VARS", "off");
    }
    let done = match cmd.output() {
        Ok(o) if String::from_utf8_lossy(&o.stderr).contains(crate::driver::NOT_STORED) => {
            Done::NotStored
        }
        Ok(o) if o.status.success() => Done::Compiled,
        _ => Done::Failed,
    };
    // Without room a program fails that is right, and one that builds may have kept nothing.
    match has_room(&out.with_extension("room")) {
        true => done,
        false => Done::NotStored,
    }
}

/// Whether as much as a program's build writes fits on the disk of `file`, which is written for it and
/// removed.
fn has_room(file: &Path) -> bool {
    const ROOM: usize = 8 << 20;
    let fits = std::fs::write(file, vec![1; ROOM]).is_ok();
    let _ = std::fs::remove_file(file);
    fits
}

/// Make std's unit on disk ([`std_unit`]) where builds and checks look for it: in
/// `VELT_UNITS_DISK`, or in the build cache. Not with `VELT_UNITS=off`, and in the build cache
/// not for `VELT_UNITS=1` or `2`, which look only in `VELT_UNITS_DISK`.
fn make_std_unit() -> Result<(), String> {
    use crate::driver::all_std;
    let disk = std::env::var_os("VELT_UNITS_DISK").filter(|d| !d.is_empty());
    if all_std::off() || disk.is_none() && all_std::by_units() {
        return Ok(());
    }
    let Some(dir) = all_std::units_dir() else {
        return Ok(());
    };
    if disk.is_none() {
        if let Some(root) = crate::build_cache::root() {
            let cache = crate::build_cache::with_limit(&root, u64::MAX);
            let _ = cache.own_dir_for_write("std-unit");
        }
    }
    // The toolchain's own serves as well, unless it is damaged or std was edited.
    if crate::driver::units_key::carried() && std_unit(&dir, false, None).is_ok() {
        return Ok(());
    }
    // One started in the background may be at work on it: then it is there soon.
    let _lock = crate::driver::units_background::lock(&dir);
    std_unit(&dir, true, None)?;
    if disk.is_none() {
        crate::driver::units_dir::keep_newest(&dir);
    }
    Ok(())
}

/// The directory, in the units' directory `disk` and of this run's own, of `main.velt`: a program
/// whose check makes std's unit, as it asks nothing of std.
pub(crate) fn unit_program(disk: &Path) -> Result<PathBuf, String> {
    let dir = disk.join(format!("warm-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create `{}`: {e}", dir.display()))?;
    let program = dir.join("main.velt");
    std::fs::write(&program, "console.log(\"units\");\n")
        .map_err(|e| format!("cannot write `{}`: {e}", program.display()))?;
    Ok(dir)
}

/// Make std's unit in `disk`: a check by units of a
/// program that shapes nothing of std's unit (`units::disk::shaped_by_program`), allowed to make
/// it (`VELT_UNITS_MAKE`) where `make`. A unit there already serves the check, which then makes
/// nothing, as the toolchain's does a check that may not. `env`: set for the check besides.
fn std_unit(disk: &Path, make: bool, env: Option<(&str, &str)>) -> Result<(), String> {
    let dir = unit_program(disk)?;
    let program = dir.join("main.velt");
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this velt: {e}"))?;
    let started = std::time::Instant::now();
    let made = Command::new(exe)
        .arg("check")
        .arg(&program)
        .envs(env)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", if make { "1" } else { "0" })
        .env("VELT_UNITS_SAY", "1")
        .stdin(Stdio::null())
        .output();
    let _ = std::fs::remove_dir_all(&dir);
    // Another std's unit may be there too: the check says whether this one's is.
    let kept = made.is_ok_and(|out| {
        let said = String::from_utf8_lossy(&out.stderr);
        out.status.success()
            && ["loaded from disk", "written to disk"]
                .iter()
                .any(|how| said.contains(&format!("std's unit {how}")))
    });
    match kept {
        true => {
            eprintln!(
                "velt: std's unit is on disk ({:.1}s)",
                started.elapsed().as_secs_f64()
            );
            Ok(())
        }
        false => Err("std's unit could not be made or written".into()),
    }
}

/// Make what checks know of std's functions without their bodies, unless it is there for std as it
/// is now (`driver::std_known`): an edit of std needs it made again, whether or not the cache is
/// warm. Without it checks are slower, so a std that can't be checked only says so.
fn make_std_known() {
    let started = std::time::Instant::now();
    match crate::driver::std_known::warm() {
        Ok(true) => eprintln!(
            "velt: std's functions are known ({:.1}s)",
            started.elapsed().as_secs_f64()
        ),
        Ok(false) => {}
        Err(why) => eprintln!("velt: checks will look at std's functions themselves: {why}"),
    }
}

/// Run `velt cache warm` detached, at low priority and on half of the cores, and return.
fn start_in_background(all: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this velt: {e}"))?;
    let mut cmd = background_command(&exe, all, std::env::var_os("VELT_JOBS").as_deref());
    if let Some(root) = crate::build_cache::root().filter(|r| r.is_dir()) {
        work_in(&mut cmd, &root);
    }
    spawn_detached(&mut cmd).map_err(|e| format!("cannot start `velt cache warm`: {e}"))?;
    eprintln!("velt: warming the build cache in the background");
    Ok(())
}

/// `velt cache warm`, or `--all` of it, by `exe`, `VELT_JOBS` being `jobs` here: how many threads a compile works
/// on, those that run clang included.
fn background_command(exe: &Path, all: bool, jobs: Option<&std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(exe);
    cmd.args(["cache", "warm"])
        .args(all.then_some("--all"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    half_the_cores(&mut cmd, jobs);
    cmd
}

/// `cmd` works in the background on half of the cores, unless `VELT_JOBS`, `jobs` here, says how many.
pub(crate) fn half_the_cores(cmd: &mut Command, jobs: Option<&std::ffi::OsStr>) {
    if jobs.is_none() {
        cmd.env("VELT_JOBS", background_jobs(cores()).to_string());
    }
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// How many of `cores` a warm-up in the background works on: half, so a build beside it has the
/// other half also where the priority counts for little (one memory, one disk, cores that slow
/// down together).
fn background_jobs(cores: usize) -> usize {
    (cores / 2).max(1)
}

/// `cmd`, which goes on after this command, works in `dir` and not in its user's directory, which
/// Windows would keep from being removed until then: what the environment says of places relative
/// to here is made absolute.
pub(crate) fn work_in(cmd: &mut Command, dir: &Path) {
    for var in ["VELT_STD", "VELT_BUILD_CACHE", "VELT_HOME", "VELT_SHARE"] {
        let Some(value) = std::env::var_os(var).filter(|v| !v.is_empty()) else {
            continue;
        };
        if !crate::build_cache::is_off(&value.to_string_lossy()) {
            cmd.env(var, vpm::relpath::absolute(Path::new(&value)));
        }
    }
    cmd.current_dir(vpm::relpath::absolute(dir));
}

/// `VELT_UNDER_LOAD`: the tests that say so run beside more work than the machine has cores for, and
/// what gets only the time others leave would never end there.
fn lowest_priority() -> bool {
    std::env::var_os("VELT_UNDER_LOAD").is_none_or(|v| v.is_empty())
}

/// Starts `cmd` to work on after this process and the command that ran it ended.
#[cfg(not(windows))]
pub(crate) fn spawn_detached(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    cmd.env(crate::build_cache::IN_BACKGROUND, "1");
    detach(cmd);
    cmd.spawn()
}

/// Starts `cmd` to work on after this process and the command that ran it ended. It must leave the
/// job of this process: `velt.exe` and the launcher run it in one that ends all in it when they end
/// (packages/vpm `exec_win32.velt`), a moment after `cmd` started. That job lets out who asks; one of
/// somebody else's may let nothing out, and then `cmd` works on for as long as that lasts.
#[cfg(windows)]
pub(crate) fn spawn_detached(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    cmd.env(crate::build_cache::IN_BACKGROUND, "1");
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;
    let flags = detach();
    cmd.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB);
    cmd.spawn().or_else(|_| {
        cmd.creation_flags(flags);
        cmd.spawn()
    })
}

/// Its own process group (a Ctrl-C in the installer's terminal does not stop it), at the lowest
/// priority ([`lowest_priority`]), inherited by the builds it starts.
#[cfg(unix)]
fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    if !lowest_priority() {
        return;
    }
    // SAFETY: `setpriority` is async-signal-safe and touches no memory of the parent.
    unsafe {
        cmd.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 19);
            Ok(())
        });
    }
}

/// On Windows a child takes every handle that can be inherited, not only the three it is given: of
/// velt's own output, a pipe that somebody reads to its end, which would come only with the end of
/// the detached process. So those of this process can't be inherited from here on; a child that is
/// given them (`Stdio::inherit`) gets copies that can. Returns what to create it with.
#[cfg(windows)]
fn detach() -> u32 {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, IDLE_PRIORITY_CLASS,
    };
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: both take any value: a process without such a handle gets a null or invalid one,
        // which `SetHandleInformation` refuses.
        unsafe { SetHandleInformation(GetStdHandle(which), HANDLE_FLAG_INHERIT, 0) };
    }
    let priority = match lowest_priority() {
        true => IDLE_PRIORITY_CLASS,
        false => 0,
    };
    CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | priority
}

#[cfg(not(any(unix, windows)))]
fn detach(_: &mut Command) {}

/// Who compiled the cache's entries: this velt's version line and its executable (a rebuilt
/// development velt is another toolchain).
fn toolchain_key() -> velt_build_cache::Key {
    crate::build_cache::compiler_identity()
}

/// The warm-up programs: those [`LIST`] in `dir` lists, in its order (one path per line, relative to
/// `dir`; `#` starts a comment line), then the other `.velt` files of `dir` by name. Those
/// [`ALL_LIST`] lists come last with `all`, and else not.
fn programs(dir: &Path, all: bool) -> Vec<PathBuf> {
    let listed = |list: &str| -> Vec<PathBuf> {
        let list = std::fs::read_to_string(dir.join(list)).unwrap_or_default();
        (list.lines().map(str::trim))
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| dir.join(l))
            .collect()
    };
    let (mut programs, more) = (listed(LIST), listed(ALL_LIST));
    let mut others: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "velt"))
        .filter(|p| !programs.contains(p) && !more.contains(p))
        .collect();
    others.sort();
    programs.extend(others);
    if all {
        programs.extend(more);
    }
    programs
}

/// Those of [`users`] this velt has: what they count of std, other programs do too.
pub(crate) fn user_programs() -> Vec<PathBuf> {
    warm_dir().map_or(vec![], |dir| users(&dir))
}

/// The programs built as a user's ([`Builds::AsUsers`]): those of `users/` beside the list.
fn users(dir: &Path) -> Vec<PathBuf> {
    let mut programs: Vec<PathBuf> = (std::fs::read_dir(dir.join("users")).into_iter())
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "velt"))
        .collect();
    programs.sort();
    programs
}

/// The list of warm-up programs, in a checkout with their paths there (packaging writes one of
/// the files it copied).
const LIST: &str = "programs.txt";

/// The list of those only `--all` builds too.
const ALL_LIST: &str = "all.txt";

/// `$VELT_SHARE/warm`; else `share/velt/warm` beside the std this velt uses
/// (`velt_loader::std_root`: `<prefix>/std` installed, the checkout's `std/` in one, wherever
/// its target directory is), so the programs and the std they exercise come from one place.
fn warm_dir() -> Option<PathBuf> {
    if let Some(share) = std::env::var_os("VELT_SHARE").filter(|s| !s.is_empty()) {
        return Some(Path::new(&share).join("warm")).filter(|d| d.is_dir());
    }
    warm_dir_of_std(&velt_loader::std_root()?)
}

/// The error of a warm-up without [`warm_dir`]: std's unit is there, which alone looks warm, and
/// builds go on compiling what the cache should have.
fn no_programs() -> String {
    let set = std::env::var_os("VELT_SHARE").filter(|s| !s.is_empty());
    let missing = match set {
        Some(share) => format!(
            "`{}` ($VELT_SHARE)",
            Path::new(&share).join("warm").display()
        ),
        None => "`share/velt/warm` beside the `std` this velt uses".to_string(),
    };
    format!(
        "the build cache is not warm: no warm-up programs, {missing} is missing. Builds will compile \
         the functions of std it would have. Set VELT_SHARE to a \
         `share/velt` that has `warm/`: a checkout's, or an installed velt's"
    )
}

fn warm_dir_of_std(std: &Path) -> Option<PathBuf> {
    let warm = std.parent()?.join("share").join("velt").join("warm");
    warm.is_dir().then_some(warm)
}

#[cfg(test)]
#[path = "warm_tests.rs"]
mod tests;
