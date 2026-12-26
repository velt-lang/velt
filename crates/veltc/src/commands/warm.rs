//! `velt cache warm`: compile std into the build cache before a first build needs it (#1612).
//!
//! The warm-up programs (`<prefix>/share/velt/warm/*.velt`; in a checkout, the std goldens that
//! `share/velt/warm/programs.txt` lists) together reach most of std and its common generic
//! instances. Each is built in debug, as an executable (what `velt build`, `velt run` and `velt
//! test` build: an object alone compiles some code differently), for this machine's CPU (what `velt run` and `velt test` build for) and for the
//! target's default CPU (what `velt build` builds for). The build cache then holds std's
//! functions, so a project's first build compiles little more than its own code; with clang, as
//! objects optimized by LLVM (`VELT_STD_OBJECT_FILL`, `std_cache::serve`), so its debug builds
//! run them too; and then each again in release, for the same two CPUs, which stores the objects
//! of the std functions marked `@noInline` that release builds link (`std_cache::no_inline`).
//! With clang it then compiles the object of every prebuilt hook module (`std_cache::prebuilt`),
//! and those WebAssembly builds link for each WebAssembly target (`WASM_HOOK_TARGETS`),
//! the cache lacks, whether a warm-up program calls its hooks or not.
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

/// The CPUs to warm for: this machine's, then the target's default.
const CPUS: [Option<&str>; 2] = [Some("native"), None];

/// `velt cache warm [--background]`.
pub fn warm_command(background: bool) -> Result<(), String> {
    if background && !wanted_in_background() {
        return Ok(());
    }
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
        return start_in_background();
    }
    make_std_known();
    let Some(dir) = warm_dir() else {
        return Err("no warm-up programs: this velt has no share/velt/warm/".into());
    };
    let clang = velt_codegen_llvm::find_clang().is_some();
    let marker = velt_build_cache::warm_marker(&root, &toolchain_key(), clang);
    if marker.is_file() {
        eprintln!("velt: the build cache is warm for this velt already");
        return Ok(());
    }
    std::fs::create_dir_all(marker.parent().unwrap_or(&root))
        .map_err(|e| format!("cannot create `{}`: {e}", root.display()))?;
    // One warm-up per toolchain at a time: another one running does the work.
    let lock = std::fs::File::create(marker.with_extension("lock"))
        .map_err(|e| format!("cannot create a lock in `{}`: {e}", root.display()))?;
    if lock.try_lock().is_err() {
        eprintln!("velt: the build cache is being warmed by another velt");
        return Ok(());
    }
    let programs = programs(&dir);
    // The objects are thrown away: what counts is what codegen stored in the cache.
    let out = velt_build_cache::warm_out(&root);
    std::fs::create_dir_all(&out).map_err(|e| format!("cannot create `{}`: {e}", out.display()))?;
    let started = std::time::Instant::now();
    // Every prebuilt hook module, whether a warm-up program calls one of its hooks or not; first,
    // so that the programs are compiled as later builds compile them, linking those objects
    // (without the modules' code, and with the hooks objects call out to exported).
    // In this process: an internal error there is one failure, not the end of the warm-up
    // before its marker (every later warm-up would build everything again).
    let hooks_failed = match clang {
        true => std::panic::catch_unwind(prebuilt_hooks)
            .unwrap_or_else(|_| vec!["the prebuilt hook modules: an internal error".into()]),
        false => vec![],
    };
    let mut failed = vec![];
    // Release builds need clang, without which a release build stores nothing.
    let modes: &[bool] = if clang { &[false, true] } else { &[false] };
    for &release in modes {
        for cpu in CPUS {
            for program in &programs {
                let name = program.display().to_string();
                if !compile(program, cpu, release, &out) && !failed.contains(&name) {
                    failed.push(name);
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&out);
    eprintln!(
        "velt: warmed the build cache with {} programs in {:.1}s",
        programs.len(),
        started.elapsed().as_secs_f64()
    );
    // The marker is written when some program compiled: one that no longer compiles warms
    // nothing, but the others did their part, and a run again would only fail on it again, after
    // building every other program once more (each background warm-up, each install). When none
    // did, what failed is likely this machine (no linker, no runtime), and a later run retries.
    if failed.len() < programs.len() {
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

/// The CPUs (and modes) whose prebuilt hook module objects `velt cache warm` stores: what a
/// release build with `--cpu native` links, and what every other build links (a debug build's
/// object is the default CPU's, which a release build without `--cpu` links too).
const HOOK_BUILDS: [(bool, Option<&str>); 2] = [(true, Some("native")), (false, None)];

/// The WebAssembly targets whose prebuilt objects `velt cache warm` stores too: what builds for
/// one link (velt_common `std_hooks/prebuilt.rs` `for_target`), among them the executor in
/// Velt's (`EXECUTOR`), each one object for debug and release builds alike (the target's default
/// CPU).
const WASM_HOOK_TARGETS: &[&str] = &["wasm32-wasip1", "wasm32-unknown-unknown"];

/// Compile and store the object of every prebuilt hook module the cache lacks
/// (`std_cache::prebuilt`), for each of [`HOOK_BUILDS`], and for each of [`WASM_HOOK_TARGETS`]
/// the objects WebAssembly builds link: a warm-up program reaches only some of them. The modules
/// that failed, with why.
fn prebuilt_hooks() -> Vec<String> {
    let mut failed = vec![];
    for target in WASM_HOOK_TARGETS {
        let opts = crate::driver::BuildOptions {
            target: Some(target.to_string()),
            ..crate::driver::BuildOptions::default()
        };
        for (module, stored) in crate::driver::prebuilt_warm(&opts) {
            if let Err(why) = stored {
                failed.push(format!("{module} ({target}): {why}"));
            }
        }
    }
    for (release, cpu) in HOOK_BUILDS {
        let opts = crate::driver::BuildOptions {
            release,
            cpu: cpu.map(str::to_string),
            ..crate::driver::BuildOptions::default()
        };
        for (module, stored) in crate::driver::prebuilt_warm(&opts) {
            if let Err(why) = stored {
                failed.push(format!(
                    "{module} ({}): {why}",
                    cpu.unwrap_or("default CPU")
                ));
            }
        }
    }
    failed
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

/// Build `program` as an executable in `out` for `cpu`, in release or debug, by a child `velt
/// build`, so one program that fails stops nothing else. The build stamp is off: an unchanged
/// stamp would skip codegen.
fn compile(program: &Path, cpu: Option<&str>, release: bool, out: &Path) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("build")
        .arg(program)
        .arg("-o")
        .arg(out.join(if cfg!(windows) { "warm.exe" } else { "warm" }))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_STD_OBJECT_FILL", "1")
        .env_remove(super::cpu::CPU_VAR)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(cpu) = cpu {
        cmd.args(["--cpu", cpu]);
    }
    if release {
        cmd.arg("--release").env_remove("VELT_STD_OBJECT");
    }
    cmd.status().is_ok_and(|s| s.success())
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

/// Run `velt cache warm` detached, at low priority, and return.
fn start_in_background() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this velt: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.args(["cache", "warm"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(root) = crate::build_cache::root().filter(|r| r.is_dir()) {
        work_in(&mut cmd, &root);
    }
    detach(&mut cmd);
    cmd.spawn()
        .map_err(|e| format!("cannot start `velt cache warm`: {e}"))?;
    eprintln!("velt: warming the build cache in the background");
    Ok(())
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

/// Its own process group (a Ctrl-C in the installer's terminal does not stop it), at the lowest
/// priority ([`lowest_priority`]), inherited by the builds it starts.
#[cfg(unix)]
pub(crate) fn detach(cmd: &mut Command) {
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
/// given them (`Stdio::inherit`) gets copies that can.
#[cfg(windows)]
pub(crate) fn detach(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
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
    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | priority);
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn detach(_: &mut Command) {}

/// Who compiled the cache's entries: this velt's version line and its executable (a rebuilt
/// development velt is another toolchain).
fn toolchain_key() -> velt_build_cache::Key {
    crate::build_cache::compiler_identity()
}

/// The warm-up programs: the `.velt` files of `dir` by name, then those `programs.txt` there lists
/// (one path per line, relative to `dir`; `#` starts a comment line).
fn programs(dir: &Path) -> Vec<PathBuf> {
    let mut programs: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "velt"))
        .collect();
    programs.sort();
    let list = std::fs::read_to_string(dir.join(LIST)).unwrap_or_default();
    programs.extend(
        list.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| dir.join(l)),
    );
    programs
}

/// The list of warm-up programs in a checkout.
const LIST: &str = "programs.txt";

/// `$VELT_SHARE/warm`; else `share/velt/warm` beside the std this velt uses
/// (`velt_loader::std_root`: `<prefix>/std` installed, the checkout's `std/` in one, wherever
/// its target directory is), so the programs and the std they exercise come from one place.
fn warm_dir() -> Option<PathBuf> {
    if let Some(share) = std::env::var_os("VELT_SHARE").filter(|s| !s.is_empty()) {
        return Some(Path::new(&share).join("warm")).filter(|d| d.is_dir());
    }
    warm_dir_of_std(&velt_loader::std_root()?)
}

fn warm_dir_of_std(std: &Path) -> Option<PathBuf> {
    let warm = std.parent()?.join("share").join("velt").join("warm");
    warm.is_dir().then_some(warm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_installed_and_checkout_programs() {
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("prefix");
        let warm = prefix.join("share/velt/warm");
        std::fs::create_dir_all(&warm).unwrap();
        std::fs::create_dir_all(prefix.join("std")).unwrap();
        assert_eq!(warm_dir_of_std(&prefix.join("std")), Some(warm));

        // A checkout: beside its std, whatever directory the executable is in.
        let repo = tmp.path().join("repo");
        let warm = repo.join("share/velt/warm");
        std::fs::create_dir_all(&warm).unwrap();
        assert_eq!(warm_dir_of_std(&repo.join("std")), Some(warm.clone()));
        assert_eq!(warm_dir_of_std(&tmp.path().join("other/std")), None);
        std::fs::write(warm.join("b.velt"), "").unwrap();
        std::fs::write(warm.join("a.velt"), "").unwrap();
        std::fs::write(warm.join("notes.md"), "").unwrap();
        std::fs::write(warm.join(LIST), "# goldens\n\n../g/c.velt\n").unwrap();
        assert_eq!(
            programs(&warm),
            [
                warm.join("a.velt"),
                warm.join("b.velt"),
                warm.join("../g/c.velt")
            ]
        );
    }

    /// A failed program does not hide a failed prebuilt hook module.
    #[test]
    fn every_kind_of_failure_is_said() {
        let (p, h) = (["a.velt".to_string()], ["m (native): why".to_string()]);
        assert_eq!(failures(&[], &[]), None);
        let both = failures(&p, &h).unwrap_or_default();
        assert!(
            both.contains("a.velt") && both.contains("m (native): why"),
            "{both}"
        );
        assert!(failures(&[], &h).is_some_and(|s| s.contains("hook modules")));
        assert!(failures(&p, &[]).is_some_and(|s| s.contains("programs")));
    }

    #[test]
    fn a_warm_up_without_clang_does_not_count_for_one_with_it() {
        let key = velt_build_cache::Key([1; 32]);
        let marker = |objects| velt_build_cache::warm_marker(Path::new("cache"), &key, objects);
        assert_ne!(marker(true), marker(false));
    }

    /// The checkout's list names programs that exist (a golden renamed or removed would make
    /// every warm-up, and packaging, fail).
    #[test]
    fn the_listed_programs_exist() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../share/velt/warm");
        let programs = programs(&dir);
        assert!(programs.len() >= 10, "{programs:?}");
        for p in programs {
            assert!(p.is_file(), "{} is listed but missing", p.display());
        }
    }
}
