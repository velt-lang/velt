//! Executing the compiler's commands: [`build`] (build/run), [`check`] (front end only, and its
//! TypeScript-compatibility lint [`ts_compat`]), [`test`] (the test runner), [`fmt`] (the formatter),
//! [`lsp`] (the language server), [`package`] (`velt manifest`, `velt native build`), [`version`]
//! (`--version`), [`warm`] (`velt cache warm`), and the [`answers`] to what `velt` asks. [`cpu`] picks
//! the CPU a build is for; [`project`] finds and opens the enclosing package; [`wasm`] runs
//! WebAssembly builds. `velt dev` lives in [`crate::dev`].

mod answers;
mod build;
pub(crate) mod check;
mod check_kept;
mod clean;
pub mod cpu;
mod discarded_output;
mod doc;
mod doctor;
mod fmt;
mod host;
mod lint;
pub mod lsp;
mod native_headers;
mod package;
mod playground;
pub(crate) mod project;
mod target_packs;
pub mod test;
mod ts_compat;
pub(crate) mod version;
pub(crate) mod warm;
pub(crate) mod warm_packages;
mod wasm;

use std::process::ExitCode;

use crate::cli::{Command, DevMode};
use crate::style;

pub(crate) use build::names_here;
pub(crate) use build::{argv_env, reported, ARGV_VAR, SCRIPT_VAR};
pub use build::{build_options, exit_code, failure_code, report};

/// Run `cmd` and return the process exit code (`velt run` exits directly with the program's code).
pub fn execute(cmd: Command) -> ExitCode {
    let code = execute_command(cmd);
    // The last thing a command does: its result is out.
    crate::driver::units_background::start_wanted();
    code
}

fn execute_command(cmd: Command) -> ExitCode {
    velt_codegen_llvm::set_probe_memo(&crate::build_cache::ClangProbes);
    style::set_verbose(match &cmd {
        Command::Build(args) => args.verbose,
        Command::Run { build, .. } => build.verbose,
        Command::Check(args) => args.verbose,
        Command::Test { verbose, .. } => *verbose,
        Command::Dev(args) => args.build.verbose,
        _ => false,
    });
    if !matches!(cmd, Command::Version | Command::Ask(_)) {
        if let Err(msg) = crate::driver::all_std::check_setting() {
            style::error(&msg);
            return ExitCode::from(2);
        }
    }
    let result = match cmd {
        Command::Version => {
            println!("{}", version::version_line());
            Ok(())
        }
        Command::Ask(question) => match answers::answer(&question) {
            Ok(code) => return code,
            Err(e) => Err(e),
        },
        Command::CleanCache => clean::clean_cache_command(),
        Command::CacheWarm { background, all } => warm::warm_command(background, all),
        Command::CacheHooks { out, target } => warm::hooks_command(&out, target.as_deref()),
        Command::CacheStdSnapshot { out } => warm::std_snapshot_command(&out),
        Command::CacheStdUnit { out } => warm::std_unit_command(&out),
        Command::CacheGeneratorHost { out } => crate::generate::ship_host(&out).map(|dir| {
            eprintln!("velt: wrote the generator host to {}", dir.display());
        }),
        Command::MakeStdUnit { mark } => crate::driver::units_background::make_std(&mark),
        Command::MakePackagesUnit { mark, program } => warm_packages::after(&program, || {
            crate::driver::units_background::make_packages(&mark, &program)
        }),
        Command::WarmPackages { background, dir } => {
            warm_packages::warm_packages_command(background, dir.as_deref())
        }
        Command::WarmPackage(args) => return warm_packages::warm_package_command(&args),
        Command::CacheHookLibrary {
            target,
            key,
            say,
            objects,
            thread_locals,
            words,
        } => {
            use crate::driver::{
                prebuilt_link_library, prebuilt_say_link, HOOK_LIBRARY, LASTING_LIBRARY,
            };
            let defines = [&thread_locals[..], &words];
            let linked = prebuilt_link_library(&target, &key, &objects, defines);
            if say {
                let name = match words.is_empty() {
                    true => HOOK_LIBRARY,
                    false => LASTING_LIBRARY,
                };
                return prebuilt_say_link(name, linked);
            }
            linked
        }
        Command::Build(args) => return build::build_command(&args),
        Command::Run {
            build: args,
            args: prog_args,
        } => return build::run_command(&args, &prog_args),
        Command::Check(args) => return check::check_command(&args),
        Command::Dev(args) if args.mode == DevMode::Host => return crate::dev::host_command(&args),
        Command::Dev(args) => return crate::dev::dev_command(args),
        Command::Test {
            path,
            release,
            locked,
            watch,
            filter,
            exact,
            pass_with_no_tests,
            no_run,
            json,
            cpu,
            jobs,
            no_cache,
            no_fallback,
            verbose,
        } => {
            let opts = test::TestOptions {
                release,
                locked,
                filter,
                exact,
                pass_with_no_tests,
                no_run,
                json,
                cpu,
                jobs,
                no_cache,
                no_fallback,
                verbose,
            };
            return test::test_command(path.as_deref(), &opts, watch);
        }
        Command::Fmt { paths, check } => return fmt::fmt_command(&paths, check),
        Command::Lsp => lsp::lsp_command(),
        Command::Doc(args) => doc::doc_command(&args),
        Command::NativeBuild { target } => package::native_build(target),
        Command::NativeHeaders { std } => native_headers::native_headers(std),
        Command::Manifest { json } => package::manifest(json),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            style::error(&msg);
            ExitCode::from(1)
        }
    }
}
