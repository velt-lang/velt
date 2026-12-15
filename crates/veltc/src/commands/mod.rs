//! Executing parsed `velt` commands: [`build`] (build/run), [`check`] (front end only, and its
//! TypeScript-compatibility lint [`ts_compat`]), [`create`] (new/init from templates),
//! [`package`] (add/install/update/publish), [`clean`], [`test`] (the test runner), [`fmt`] (the
//! formatter), [`lsp`] (the language server), [`doctor`] (installation checks), [`version`]
//! (`--version`), [`warm`] (`velt cache warm`); [`cpu`] picks the CPU a build is for; [`project`] finds and installs the enclosing package; [`wasm`] runs
//! WebAssembly builds. `velt dev` lives in [`crate::dev`]; help and completions come from
//! [`crate::cli`].

mod build;
mod check;
mod clean;
pub mod cpu;
mod create;
mod doc;
mod doctor;
mod fmt;
mod host;
mod lint;
mod login;
pub mod lsp;
pub mod members;
mod native_headers;
mod package;
pub(crate) mod project;
mod readme;
mod registry;
mod target;
pub mod test;
mod ts_compat;
pub(crate) mod version;
mod warm;
mod wasm;

use std::process::ExitCode;

use crate::cli::{self, Command, DevMode};
use crate::style;

pub(crate) use build::{argv_env, ARGV_VAR, SCRIPT_VAR};
pub use build::{build_options, exit_code, failure_code, report};

/// Run `cmd` and return the process exit code (`velt run` exits directly with the program's code).
pub fn execute(cmd: Command) -> ExitCode {
    velt_codegen_llvm::set_probe_memo(&crate::build_cache::ClangProbes);
    let result = match cmd {
        Command::Version => {
            println!("{}", version::version_line());
            Ok(())
        }
        Command::Help(topic) => {
            match topic.as_deref().and_then(cli::help::find) {
                Some(c) => println!("{}", cli::help::command(c)),
                None => println!("{}", cli::help::overview()),
            }
            Ok(())
        }
        Command::Completions(shell) => {
            print!("{}", cli::completions::script(shell));
            Ok(())
        }
        Command::Clean { cache: false } => clean::clean_command(),
        Command::Clean { cache: true } => clean::clean_cache_command(),
        Command::CacheWarm { background } => warm::warm_command(background),
        Command::CacheHooks { out, target } => warm::hooks_command(&out, target.as_deref()),
        Command::CacheStdSnapshot { out } => warm::std_snapshot_command(&out),
        Command::CacheGeneratorHost { out } => crate::generate::ship_host(&out).map(|dir| {
            eprintln!("velt: wrote the generator host to {}", dir.display());
        }),
        Command::CacheHookLibrary {
            target,
            key,
            say,
            objects,
            thread_locals,
        } => {
            let linked =
                crate::driver::prebuilt_link_library(&target, &key, &objects, &thread_locals);
            if say {
                return crate::driver::prebuilt_say_link(linked);
            }
            linked
        }
        Command::Target(action) => target::target_command(&action),
        Command::Toolchain => toolchain_without_launcher(),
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
            no_run,
            json,
            cpu,
            jobs,
            no_cache,
        } => {
            let opts = test::TestOptions {
                release,
                locked,
                filter,
                exact,
                no_run,
                json,
                cpu,
                jobs,
                no_cache,
            };
            return test::test_command(path.as_deref(), &opts, watch);
        }
        Command::Fmt { paths, check } => return fmt::fmt_command(&paths, check),
        Command::Lsp => lsp::lsp_command(),
        Command::Doc(args) => doc::doc_command(&args),
        Command::RegistryServe(args) => registry::serve_command(&args),
        Command::Playground(args) => return crate::playground::playground_command(&args),
        Command::Doctor => return doctor::doctor_command(),
        Command::New { name, template } => create::new_package(&name, template),
        Command::Init {
            name,
            template,
            force,
        } => create::init_package(name.as_deref(), template, force),
        Command::InitEditor { editor, dir } => create::init_editor(editor, dir.as_deref()),
        Command::Add {
            name,
            version,
            path,
        } => package::add(&name, version, path),
        Command::AddUrl { url, path } => package::add_url(&url, path),
        Command::Install { locked } => package::install(vpm::InstallOptions {
            locked,
            update: false,
            target: Some(velt_codegen_cl::host_triple()),
            ..Default::default()
        }),
        Command::Update => package::install(vpm::InstallOptions {
            locked: false,
            update: true,
            target: Some(velt_codegen_cl::host_triple()),
            ..Default::default()
        }),
        Command::Publish {
            native_artifacts,
            native_only,
        } => package::publish(native_artifacts.as_deref(), native_only),
        Command::NativeBuild { target } => package::native_build(target),
        Command::NativeHeaders { std } => native_headers::native_headers(std),
        Command::Manifest { json } => package::manifest(json),
        Command::Yank {
            name,
            version,
            undo,
        } => registry::yank_command(&name, &version, undo),
        Command::Owner { action, package } => registry::owner_command(&action, &package),
        Command::Search { query, json } => registry::search_command(&query, json),
        Command::Login { url, how } => login::login_command(url.as_deref(), how),
        Command::Logout { url } => registry::logout_command(url.as_deref()),
        Command::RegistryOwner {
            add,
            package,
            user,
            dir,
        } => registry::admin_owner_command(add, &package, &user, dir.as_ref()),
        Command::RegistryUser { action, name, dir } => {
            registry::user_command(action, &name, dir.as_ref())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            style::error(&msg);
            ExitCode::from(1)
        }
    }
}

/// `velt toolchain` reached a toolchain: it was started directly, not through the launcher
/// (which runs that command itself).
fn toolchain_without_launcher() -> Result<(), String> {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "velt".into());
    Err(format!(
        "`velt toolchain` is run by the velt launcher (<root>/bin/velt, which the installer puts \
         on PATH); this velt ({exe}) was started directly"
    ))
}
