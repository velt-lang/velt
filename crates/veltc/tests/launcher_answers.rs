//! What a command keeps for the next one is used by an installed `velt` as a user starts it: through the
//! launcher, which says in the environment which toolchain it chose and why (packages/velt-launcher
//! `run_toolchain.velt`). `check_again.rs` has all else a kept answer goes by.

mod installed;
mod launched;
mod no_window;
mod test_dir;
mod velt_cli;

use std::path::Path;
use std::time::{Duration, SystemTime};

/// `velt <args>` through the launcher, with none of the variables this test was started with: what it
/// says on standard error.
fn velt(launcher: &Path, dir: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let mut cmd = no_window::command(launcher);
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("VELT_") && text != "VELT_ZIG" {
            cmd.env_remove(&name);
        }
    }
    cmd.args(args)
        .current_dir(dir.join("app"))
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_CHECK_KEEP", "always")
        .envs(env.iter().copied());
    let out = cmd.output().expect("run the launcher");
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "velt {args:?}: {said}");
    said
}

/// Gives every file below `dir` a time long ago.
fn make_old(dir: &Path) {
    let old = SystemTime::now() - Duration::from_secs(3600);
    for e in std::fs::read_dir(dir)
        .expect("read the directory")
        .flatten()
    {
        let path = e.path();
        if path.is_dir() {
            make_old(&path);
            continue;
        }
        let file = std::fs::File::options().write(true).open(&path);
        file.and_then(|f| f.set_modified(old))
            .expect("set the time");
    }
}

#[test]
fn an_unchanged_program_is_checked_and_built_once() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let Some(launcher) = launched::install(dir) else {
        return;
    };
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("src")).expect("dir");
    let manifest = "export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n";
    std::fs::write(app.join("package.velt"), manifest).expect("write");
    std::fs::write(app.join("src/main.velt"), "console.log(1);\n").expect("write");
    let chosen = [("VELT_TOOLCHAIN", "dev")];
    let used = "its answer is used again";
    // The first command writes down what the package depends on (`target/velt/install-….json`). A check
    // keeps no answer that goes by a file written this moment, so all of them are made old.
    velt(&launcher, dir, &["check"], &chosen);
    make_old(&app);
    let first = velt(&launcher, dir, &["check"], &chosen);
    assert!(!first.contains(used), "{first}");
    let second = velt(&launcher, dir, &["check"], &chosen);
    assert!(second.contains(used), "checked again: {second}");
    // Chosen another way, it is the same velt.
    let third = velt(&launcher, dir, &["+dev", "check"], &[]);
    assert!(third.contains(used), "checked again for `+dev`: {third}");

    let build = ["build", "src/main.velt", "-v"];
    let unchanged = "unchanged: nothing to compile";
    let first = velt(&launcher, dir, &build, &chosen);
    assert!(!first.contains(unchanged), "{first}");
    let second = velt(&launcher, dir, &build, &chosen);
    assert!(second.contains(unchanged), "built again: {second}");
    let args = ["+dev", "build", "src/main.velt", "-v"];
    let third = velt(&launcher, dir, &args, &[]);
    assert!(third.contains(unchanged), "built again for `+dev`: {third}");
}

/// The launcher starts the compiler itself only for a toolchain of its own version (`direct.velt`), and
/// `self-update` compares that version with the releases': a release that raises one without the other would
/// do both wrong, without a word.
#[test]
fn the_launcher_has_the_compiler_s_version() {
    const MANIFEST: &str = include_str!("../../../packages/velt-launcher/package.velt");
    let version = (MANIFEST.lines())
        .find_map(|l| l.trim().strip_prefix("version: \"")?.split('"').next())
        .expect("a version");
    assert_eq!(
        version,
        env!("CARGO_PKG_VERSION"),
        "packages/velt-launcher/package.velt"
    );
}
