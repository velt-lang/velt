//! `velt build` and `velt run`: single files or (without a file argument) the current package.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use velt_common::target::System;

use crate::backend::Backend;
use crate::cli::{BuildArgs, Emit};
use crate::driver::{self, Artifact, BuildError, BuildOptions, OutputPaths, Session};

use super::discarded_output::Discarded;
use super::project::Project;

/// Node's `process.argv[1]`: the script `velt run` / `velt test` / `velt dev` runs, passed in
/// this environment variable, which std reads (std/process/args_read.velt) and hides from the
/// program's own reads of its environment and from its child processes.
pub(crate) const SCRIPT_VAR: &str = "VELT_SCRIPT";

/// The arguments of a program velt runs in its own process (`velt dev`, the generator host),
/// whose OS arguments are velt's: [`argv_env`]'s text, read and hidden like [`SCRIPT_VAR`].
pub(crate) const ARGV_VAR: &str = "VELT_ARGV";

/// `args` (program path first) as [`ARGV_VAR`]'s text: each argument's length in UTF-8 bytes,
/// `:`, the argument (`5:hello3:a b`).
pub(crate) fn argv_env(args: &[String]) -> String {
    let mut out = String::new();
    for a in args {
        out.push_str(&a.len().to_string());
        out.push(':');
        out.push_str(a);
    }
    out
}

/// `velt build`.
pub fn build_command(args: &BuildArgs) -> ExitCode {
    if args.js {
        return super::js::build_command(args);
    }
    if args.json {
        return build_json(args);
    }
    match build(args) {
        Ok(Artifact::Vir(text) | Artifact::Llvm(text)) => {
            match print_text(&mut std::io::stdout().lock(), &text) {
                // Whoever reads it has seen enough (`| head`).
                Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
                    crate::style::error(&format!("cannot write the output: {e}"));
                    ExitCode::from(1)
                }
                _ => ExitCode::SUCCESS,
            }
        }
        Ok(_) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

/// `text` with a line end after it.
fn print_text(out: &mut impl Write, text: &str) -> std::io::Result<()> {
    out.write_all(text.as_bytes())?;
    if !text.ends_with('\n') {
        out.write_all(b"\n")?;
    }
    out.flush()
}

/// `velt run`: build, then run with inherited stdio and exit with the program's exit code.
pub fn run_command(args: &BuildArgs, prog_args: &[std::ffi::OsString]) -> ExitCode {
    if let Some(target) = args.target.as_deref() {
        if let Err(msg) = runnable_here(target) {
            crate::style::error(&msg);
            return ExitCode::from(1);
        }
    }
    let (exe, script, target) = match build_with_input(args, false, true) {
        Ok((Artifact::Executable(p), input, target)) => (
            vpm::relpath::absolute(&p),
            vpm::relpath::absolute(&input),
            target,
        ),
        // `VELT_VIR_KEY=1`: the key of what would run (`driver::vir_key`), and nothing runs.
        Ok((Artifact::Vir(key), ..)) => {
            print!("{key}");
            return ExitCode::SUCCESS;
        }
        Ok((other, ..)) => unreachable!("ICE: run built {other:?}"),
        Err(code) => return code,
    };
    let command = match super::wasm::is_wasm(&target) {
        true => super::wasm::runner(&target, &exe, prog_args),
        false => {
            let mut cmd = std::process::Command::new(&exe);
            cmd.args(prog_args);
            cmd.env(SCRIPT_VAR, &script);
            Ok(cmd)
        }
    };
    let mut command = match command {
        // The key's variables are the build's (`driver::vir_key`), not the program's: a program
        // that runs `velt` must not write this build's key.
        Ok(mut c) => {
            for var in [
                "VELT_VIR_KEY",
                "VELT_VIR_KEY_OUT",
                "VELT_VIR_KEY_SALT",
                "VELT_VIR_KEY_PASSED",
            ] {
                c.env_remove(var);
            }
            c
        }
        Err(msg) => {
            crate::style::error(&msg);
            return ExitCode::from(1);
        }
    };
    // The build is done, and the program may run for long.
    crate::driver::units_background::start_wanted();
    match crate::link::start(&exe, || command.status()) {
        // `process::exit` keeps the full code (Windows codes like 0xC0000005 exceed u8).
        Ok(st) => std::process::exit(exit_code(st)),
        Err(e) => {
            crate::style::error(&format!("cannot run `{}`: {e}", exe.display()));
            ExitCode::from(1)
        }
    }
}

/// Whether `velt run --target <target>` can run the program here: WebAssembly through its
/// runner, and native targets of the host's OS (another architecture may still run, e.g. under
/// Rosetta 2 or QEMU's binfmt handler; the OS decides). A program for another OS is built with
/// `velt build --target` and run there.
fn runnable_here(target: &str) -> Result<(), String> {
    if super::wasm::is_wasm(target) {
        return Ok(());
    }
    if System::of(target) == Some(System::Android) {
        return Err(format!(
            "`velt run` cannot run a `{target}` program: build it with `velt build --target \
             {target}`, copy it to a device or an emulator (`adb push <program> /data/local/tmp`) \
             and start it there (`adb shell /data/local/tmp/<program>`)"
        ));
    }
    let host = velt_link::TargetOs::host();
    match velt_link::TargetOs::from_triple(target) {
        Some(os) if os == host => Ok(()),
        Some(velt_link::TargetOs::Ios) => Err(format!(
            "`velt run` cannot run a `{target}` program: build it with `velt build --target \
             {target}` and start it where it is for: in the simulator (`xcrun simctl spawn booted \
             <program>`), or signed, as an app, on a device"
        )),
        Some(_) => Err(format!(
            "`velt run` cannot run a `{target}` program on this machine ({}); build it with \
             `velt build --target {target}` and run it on that system",
            velt_link::host_triple()
        )),
        None => Err(velt_common::target::refusal(target)
            .unwrap_or_else(|| format!("unsupported target `{target}`"))),
    }
}

/// Resolve the build inputs (file or package), run the pipeline, print diagnostics / timings.
/// `Err` carries the process exit code.
fn build(args: &BuildArgs) -> Result<Artifact, ExitCode> {
    let discarded = Discarded::of(args).map_err(|msg| {
        crate::style::error(&msg);
        ExitCode::from(1)
    })?;
    let args = discarded.as_ref().map_or(args, |(_, args)| args);
    // `velt cache warm` builds as `velt run` does, without running anything.
    let off = std::env::var("VELT_DEBUG_VARS").is_ok_and(|v| crate::build_cache::is_off(&v));
    build_with_input(args, !off, false).map(|(artifact, ..)| artifact)
}

/// [`build`], also returning the entry source file (a package's entry when no file was given) and
/// the target built for, which package.velt may have changed (`wasm::thread_target`).
/// `debug_vars`: describe variables for debuggers (`BuildOptions::debug_vars`); `runs_here`: the
/// program runs on this machine right away (`velt run`: [`super::cpu::for_running_here`]).
fn build_with_input(
    args: &BuildArgs,
    debug_vars: bool,
    runs_here: bool,
) -> Result<(Artifact, std::path::PathBuf, String), ExitCode> {
    let checked = match &args.input {
        Some(file) => super::project::check_input_file(file),
        None => Ok(()),
    };
    let mut opts = checked.and_then(|()| build_options(args)).map_err(|msg| {
        crate::style::error(&msg);
        ExitCode::from(1)
    })?;
    opts.debug_vars = debug_vars;
    if runs_here {
        if let (None, Some(file)) = (&opts.output, &args.input) {
            opts.output = driver::run_output(file, &opts.target());
        }
        opts.names_for = names_here(args).map_err(|msg| {
            crate::style::error(&msg);
            ExitCode::from(1)
        })?;
        opts.cpu = super::cpu::for_running_here(opts.cpu.take(), &opts.target(), opts.release);
    }
    let mut sess = Session::new();
    sess.show_details = args.timings;
    sess.verbose = args.verbose;
    sess.ends = !runs_here;
    let result = driver::build(&mut sess, &opts);
    report(&sess, args.verbose);
    let artifact = result.map_err(|e| failure_code(&e))?;
    finish_executable(&opts, &artifact).map_err(|msg| {
        crate::style::error(&msg);
        ExitCode::from(1)
    })?;
    if opts.release && matches!(artifact, Artifact::Executable(_)) {
        warn_debug_runtime();
    }
    if let (false, Some(host), Artifact::Executable(_)) = (opts.release, &opts.host, &artifact) {
        crate::style::warning(&format!(
            "a `--host` build without `--release` is several times larger and slower; deploy one \
             built with `velt build --release --host {}`",
            host.package
        ));
    }
    Ok((artifact, opts.input.clone(), opts.target()))
}

/// What a linked program needs beside it: the JavaScript glue of a WebAssembly module, and the
/// rest of a `--host` build (its host package's files).
fn finish_executable(opts: &BuildOptions, artifact: &Artifact) -> Result<(), String> {
    let Artifact::Executable(module) = artifact else {
        return Ok(());
    };
    super::wasm::write_glue(&opts.target(), module)?;
    match &opts.host {
        Some(host) => {
            let objects = OutputPaths::of(opts, &opts.target()).object;
            if objects.parent() != module.parent() {
                super::host::remove_by_products(module);
            }
            super::host::write(module, host, opts.packages.as_ref())
        }
        None => Ok(()),
    }
}

/// `velt build --json`: `{"executable", "debugInfo", "lldbScript", "diagnostics", "errors",
/// "warnings"}` on stdout, for editors (the VS Code debugger runs the executable it names, with
/// the LLDB formatters loaded). `executable` is the absolute path of the linked program, `null`
/// when the build failed, made no program (`--emit obj|vir|llvm`) or threw it away (`-o /dev/null`); `debugInfo` says whether it
/// has line information for debuggers ([`BuildOptions::has_line_info`]); `lldbScript` is the toolchain's
/// `velt_lldb.py` (`null` if missing). Exit codes are those of `velt build`.
fn build_json(args: &BuildArgs) -> ExitCode {
    let mut sess = Session::new();
    sess.ends = true;
    let checked = match &args.input {
        Some(file) => super::project::check_input_file(file),
        None => Ok(()),
    };
    let discarded = checked.and_then(|()| Discarded::of(args));
    let options = discarded.as_ref().map_err(String::clone).and_then(|d| {
        let args = d.as_ref().map_or(args, |(_, args)| args);
        build_options(args)
    });
    let (debug_info, result) = match options {
        Ok(mut opts) => {
            // What F5 debugs.
            opts.debug_vars = true;
            let result = driver::build(&mut sess, &opts).and_then(|artifact| {
                finish_executable(&opts, &artifact).map_err(BuildError::Failed)?;
                Ok(artifact)
            });
            (Some(opts.has_line_info()), result)
        }
        Err(msg) => (None, Err(BuildError::Failed(msg))),
    };
    let failure = match &result {
        Err(BuildError::Failed(msg)) => Some(msg.clone()),
        Err(BuildError::Ice(msg)) => Some(format!("internal compiler error: {msg}")),
        _ => None,
    };
    let mut out = super::check::report_json(&sess, failure.as_deref(), &[]);
    out["executable"] = match &result {
        Ok(Artifact::Executable(exe)) if matches!(discarded, Ok(None)) => {
            serde_json::json!(vpm::relpath::absolute(exe).to_string_lossy())
        }
        _ => serde_json::Value::Null,
    };
    out["debugInfo"] = serde_json::json!(debug_info);
    out["lldbScript"] =
        serde_json::json!(crate::debugger::lldb_script().map(|p| p.to_string_lossy().into_owned()));
    println!("{out}");
    match result {
        Ok(_) => ExitCode::SUCCESS,
        Err(BuildError::Ice(_)) => ExitCode::from(101),
        Err(_) => ExitCode::from(1),
    }
}

/// A debug `velt`'s programs have std's debug checks, also built with `--release`, which makes them
/// several times slower with no other sign, so say so.
fn warn_debug_runtime() {
    if crate::driver::debug_runtime() {
        crate::style::warning(
            "this `velt` is a debug build, so a `--release` program keeps std's allocation \
             checks, which make it much slower; use a release `velt` (`cargo build --release -p \
             veltc`)",
        );
    }
}

/// Print a session's diagnostics (and timings with `-v`) to stderr.
pub fn report(sess: &Session, verbose: bool) {
    crate::style::write(reported(sess));
    if verbose {
        crate::style::write(sess.render_timings());
    }
}

/// The text of `sess`'s diagnostics and reports, as [`report`] prints it.
pub(crate) fn reported(sess: &Session) -> String {
    let mut text = sess.render_diagnostics();
    if !text.is_empty() {
        text.push('\n');
    }
    text.extend(sess.reports.iter().map(String::as_str));
    text
}

/// Print a build failure (diagnostics are already printed) and map it to an exit code.
pub fn failure_code(err: &BuildError) -> ExitCode {
    match err {
        BuildError::Diagnostics => ExitCode::from(1),
        BuildError::Failed(msg) => {
            crate::style::error(msg);
            ExitCode::from(1)
        }
        BuildError::Ice(msg) => {
            crate::style::error(&format!("internal compiler error: {msg}"));
            ExitCode::from(101)
        }
    }
}

/// Resolve `args` into build options: the file (inside its package, if any) or the current
/// package's entry, the backend, the CPU (`--cpu`, `$VELT_CPU`, the package's `build.cpu`), the
/// threads of a browser build (`--threads`, the package's `build.wasm.threads`) and the default
/// output.
pub fn build_options(args: &BuildArgs) -> Result<BuildOptions, String> {
    if let Some(target) = &args.target {
        super::wasm::refuse_wasi_threads(target)?;
        if let Some(why) = velt_common::target::refusal(target) {
            return Err(why);
        }
        // Else std would say that it has no file for the build.
        if velt_common::target::System::of(target).is_none() {
            return Err(super::check::unsupported(target));
        }
        if args.emit == Emit::Exe {
            velt_link::refuse_link_here(target)?;
        }
    }
    let backend = match args.emit {
        // Printing IR needs neither clang nor a backend choice.
        Emit::Vir | Emit::Llvm => args.backend,
        // WebAssembly exists only in the LLVM backend (the driver rejects an explicit cranelift).
        // A host package's target is one the JavaScript glue runs: WebAssembly.
        Emit::Obj | Emit::Lib | Emit::StaticLib | Emit::Exe
            if args.host.is_some() || args.target.as_deref().is_some_and(super::wasm::is_wasm) =>
        {
            Some(args.backend.unwrap_or(Backend::Llvm))
        }
        Emit::Obj | Emit::Lib | Emit::StaticLib | Emit::Exe => {
            let (backend, note) = Backend::resolve(args.backend, args.release);
            if let Some(note) = note {
                eprintln!("{note}");
            }
            Some(backend)
        }
    };
    let mut opts = BuildOptions {
        output: args.output.clone(),
        objects_away: args.objects_away,
        release: args.release,
        debug_info: args.debug_info,
        target: args.target.clone(),
        emit: args.emit,
        backend,
        report_numbers: args.report_numbers,
        no_generators: args.no_generators,
        ..Default::default()
    };
    let config_cpu;
    let threads;
    match &args.input {
        Some(file) => {
            let dir = file
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut project =
                match args.tool {
                    false => Project::find(dir, args.locked, &opts.target())?,
                    true => Some(super::tools::installed(&opts.target())?.ok_or(
                        "the packages of this project are not installed as they are written",
                    )?),
                };
            if let Some(name) = &args.host {
                let stem = file.file_stem().unwrap_or_default().to_string_lossy();
                let graph = project.as_ref().map(|p| &p.graph);
                let host = super::host::resolve(name, graph, args.target.as_deref(), &stem)?;
                if opts.target.as_deref() != Some(host.config.target.as_str()) {
                    opts.target = Some(host.config.target.clone());
                    project = Project::find(dir, args.locked, &opts.target())?;
                }
                if args.emit == Emit::Exe {
                    let base = crate::driver::default_dir(file);
                    let module = super::host::module_path(args.output.as_deref(), &base, &host)?;
                    opts.output = Some(module);
                }
                opts.host = Some(host);
            }
            config_cpu = project.as_ref().and_then(Project::build_cpu);
            threads = super::wasm::thread_target(args, project.as_ref(), opts.host.as_ref())?;
            say_local_release(args.release, project.as_ref());
            opts.packages = project.map(|p| p.graph);
            opts.input = file.clone();
        }
        None => {
            let install = |target: String| {
                Project::current(vpm::OpenOptions {
                    locked: args.locked,
                    target: Some(&target),
                })
            };
            let mut project = install(opts.target())?;
            if let Some(name) = &args.host {
                let package = &project.manifest.package.name;
                let stem = vpm::manifest::last_segment(package).to_string();
                let host = super::host::resolve(
                    name,
                    Some(&project.graph),
                    args.target.as_deref(),
                    &stem,
                )?;
                if opts.target.as_deref() != Some(host.config.target.as_str()) {
                    opts.target = Some(host.config.target.clone());
                    project = install(opts.target())?;
                }
                opts.host = Some(host);
            }
            opts.input = project.entry()?;
            config_cpu = project.build_cpu();
            threads = super::wasm::thread_target(args, Some(&project), opts.host.as_ref())?;
            say_local_release(args.release, Some(&project));
            if let (Some(host), Emit::Exe) = (&opts.host, args.emit) {
                let base = project.target_dir();
                opts.output = Some(super::host::module_path(
                    args.output.as_deref(),
                    &base,
                    host,
                )?);
            } else if opts.output.is_none() {
                opts.output = Some(package_output(
                    &project.target_dir(),
                    &project.manifest.package.name,
                    args.emit,
                    &opts.target(),
                ));
            }
            opts.packages = Some(project.graph);
        }
    }
    // A `--host` build's directory is deployed as it is.
    opts.objects_away |= opts.host.is_some();
    if threads.is_some() {
        opts.target = threads;
    }
    let env = super::cpu::env_cpu();
    opts.cpu = super::cpu::resolve_cpu(
        args.cpu.as_deref(),
        env.as_deref(),
        config_cpu.as_deref(),
        &opts.target(),
    )?;
    Ok(opts)
}

/// Who reads the file names in a program built by `args` to run here right away.
pub(crate) fn names_here(args: &BuildArgs) -> Result<driver::NamesFor, String> {
    let dir =
        std::env::current_dir().map_err(|e| format!("cannot read the current directory: {e}"))?;
    let given = args.input.is_some();
    Ok(driver::NamesFor::run_in(&dir, args.release, given))
}

/// Default output of a package build: `<target dir>/<name>` (`.exe` added on Windows by the
/// driver), or `<name>.<o|obj>` for `--emit obj`.
fn package_output(target_dir: &Path, name: &str, emit: Emit, target: &str) -> PathBuf {
    let name = vpm::manifest::last_segment(name);
    match emit {
        Emit::Obj => target_dir.join(format!(
            "{name}.{}",
            if target.contains("windows") {
                "obj"
            } else {
                "o"
            }
        )),
        Emit::Lib | Emit::StaticLib => target_dir.join(driver::library_name(name, target, emit)),
        Emit::Exe | Emit::Vir | Emit::Llvm => target_dir.join(name),
    }
}

/// The child's exit code as our own (the low 8 bits are what the OS reports on Unix anyway);
/// signal termination on Unix maps to the shell convention 128 + signal.
pub fn exit_code(st: std::process::ExitStatus) -> i32 {
    if let Some(c) = st.code() {
        return c;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = st.signal() {
            return 128 + sig;
        }
    }
    1
}

/// A release build is seldom meant to have what is only on this machine.
fn say_local_release(release: bool, project: Option<&Project>) {
    if release && project.is_some_and(|p| !p.local_files.is_empty()) {
        crate::style::warning(
            "this release build has what package.local.velt says (`--local none` leaves it out)",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_accepts_targets_of_this_os_only() {
        let host = velt_link::host_triple();
        assert!(runnable_here(&host).is_ok());
        assert!(runnable_here("wasm32-wasip1").is_ok());
        let other = if cfg!(windows) {
            "x86_64-unknown-linux-gnu"
        } else {
            "x86_64-pc-windows-msvc"
        };
        let err = runnable_here(other).unwrap_err();
        assert!(
            err.contains(&format!("velt build --target {other}")),
            "{err}"
        );
        assert!(runnable_here("sparc-sun-solaris").is_err());
    }

    #[test]
    fn windows_cranelift_builds_need_the_bundled_linker_for_line_info() {
        let opts = |target: &str, backend, release| BuildOptions {
            target: Some(target.into()),
            backend,
            release,
            ..Default::default()
        };
        let win = "x86_64-pc-windows-msvc";
        let linux = "x86_64-unknown-linux-gnu";
        let with = |o: &BuildOptions, bundled: bool| o.line_info(|| bundled);
        assert!(with(&opts(linux, Some(Backend::Cranelift), false), false));
        assert!(!with(&opts(linux, Some(Backend::Cranelift), true), true));
        assert!(with(&opts(win, Some(Backend::Cranelift), false), true));
        assert!(!with(&opts(win, Some(Backend::Cranelift), false), false));
        assert!(with(&opts(win, Some(Backend::Llvm), false), false));
        // An object keeps its DWARF whoever links it.
        let obj = BuildOptions {
            emit: Emit::Obj,
            ..opts(win, Some(Backend::Cranelift), false)
        };
        assert!(with(&obj, false));
    }

    #[test]
    fn package_output_paths() {
        let dir = Path::new("p/target/velt");
        assert_eq!(
            package_output(dir, "app", Emit::Exe, "x86_64-pc-windows-msvc"),
            dir.join("app")
        );
        // A name with `/`s is called its last segment.
        assert_eq!(
            package_output(dir, "acme/tools/app", Emit::Exe, "x86_64-pc-windows-msvc"),
            dir.join("app")
        );
        assert_eq!(
            package_output(dir, "app", Emit::Obj, "x86_64-pc-windows-msvc"),
            dir.join("app.obj")
        );
        assert_eq!(
            package_output(dir, "app", Emit::Obj, "aarch64-apple-darwin"),
            dir.join("app.o")
        );
    }
}
