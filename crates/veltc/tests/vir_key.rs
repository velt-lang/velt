//! The key of an executable's build (crates/veltc/src/driver/vir_key.rs), which the golden test
//! skips runs by (crates/veltc/tests/golden_skip): `VELT_VIR_KEY=1` prints it and runs nothing; it
//! follows the program and what the build links; `VELT_VIR_KEY_OUT` writes its hash with the
//! salt and builds on, unless `VELT_VIR_KEY_PASSED` lists that hash, where the build stops.

use std::path::Path;
use std::process::Output;

use no_window::command;

mod no_window;
mod test_dir;

const PROGRAM: &str = "function main() {\n  console.log(\"it ran\");\n}\n";

/// `velt <args> <file>` in `dir` with `vars` set, with a build cache of its own there: a debug build
/// links the std functions it finds in the cache as objects, which are in its key, so another test's
/// build storing or removing one between two builds here would change it.
fn velt(dir: &Path, args: &[&str], file: &Path, vars: &[(&str, &str)]) -> Output {
    let mut cmd = command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .arg(file)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"));
    for (n, v) in vars {
        cmd.env(n, v);
    }
    cmd.output().unwrap()
}

/// The key `velt run` prints for `src` with `vars` (`VELT_VIR_KEY=1`): nothing runs.
fn key_of(dir: &Path, src: &str, args: &[&str], vars: &[(&str, &str)]) -> String {
    let file = dir.join("p.velt");
    std::fs::write(&file, src).unwrap();
    let vars: Vec<_> = [("VELT_VIR_KEY", "1")]
        .into_iter()
        .chain(vars.iter().copied())
        .collect();
    let o = velt(dir, args, &file, &vars);
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out.starts_with("velt vir key 1\nvir "), "{out}");
    assert!(!out.contains("it ran"), "the program ran:\n{out}");
    out
}

#[test]
fn the_key_follows_the_program_and_what_it_links() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let run = ["run"];
    let base = key_of(dir, PROGRAM, &run, &[]);
    assert_eq!(
        key_of(dir, PROGRAM, &run, &[]),
        base,
        "the same build, the same key"
    );
    // A comment after the code changes nothing (one before it moves the code's lines, which the
    // program's panics and debug information name).
    let commented = format!("{PROGRAM}// a comment\n");
    assert_eq!(key_of(dir, &commented, &run, &[]), base);
    // Another string printed, another program.
    let other = PROGRAM.replace("it ran", "it run");
    assert_ne!(key_of(dir, &other, &run, &[]), base);
    // The same program optimized.
    let release = key_of(dir, PROGRAM, &["run", "--release"], &[]);
    assert_ne!(release, base);
    assert!(release.contains("release true\n"), "{release}");
    // Another CPU to compile for (names every architecture has): the code generation options
    // are in the key.
    let baseline = key_of(dir, PROGRAM, &["build", "--cpu", "baseline"], &[]);
    let native = key_of(dir, PROGRAM, &["build", "--cpu", "native"], &[]);
    assert!(baseline.contains("cpu Some(\"baseline\")\n"), "{baseline}");
    assert_ne!(baseline, native);
}

#[test]
fn a_listed_key_stops_the_build_and_any_other_builds_on() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let file = dir.join("p.velt");
    std::fs::write(&file, PROGRAM).unwrap();
    let out = dir.join("key");
    let passed = dir.join("passed.txt");
    let (out_s, passed_s) = (out.to_string_lossy(), passed.to_string_lossy());
    let armed = |salt: &'static str| {
        vec![
            ("VELT_VIR_KEY_OUT", out_s.to_string()),
            ("VELT_VIR_KEY_SALT", salt.to_string()),
            ("VELT_VIR_KEY_PASSED", passed_s.to_string()),
        ]
    };
    let run = |vars: &[(&str, String)]| {
        let vars: Vec<(&str, &str)> = vars.iter().map(|(n, v)| (*n, v.as_str())).collect();
        velt(dir, &["run"], &file, &vars)
    };
    let before = key_of(dir, PROGRAM, &["run"], &[]);
    // Nothing listed: the build writes its key and the program runs.
    std::fs::write(&passed, "").unwrap();
    let o = run(&armed("a"));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "it ran\n");
    let key = std::fs::read_to_string(&out).unwrap();
    assert_eq!(key.lines().count(), 1, "{key}");
    let key = key.trim().to_string();
    assert_eq!(key.len(), 64);
    // Listed: the build stops at the key and nothing runs.
    std::fs::write(&passed, format!("{}\n{key}\n", "0".repeat(64))).unwrap();
    let o = run(&armed("a"));
    assert!(o.status.success());
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "",
        "the key was\n{before}and is\n{}",
        key_of(dir, PROGRAM, &["run"], &[])
    );
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        format!("{key}\npassed\n")
    );
    // Another salt (the golden test's own inputs) is another key: the program runs.
    let o = run(&armed("b"));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "it ran\n");
    assert_ne!(std::fs::read_to_string(&out).unwrap().trim(), key);
}

/// The key's variables are the build's: the program `velt run` starts doesn't see them, so a
/// program that runs `velt` itself writes no key of this build.
#[test]
fn the_program_does_not_see_the_key_variables() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let file = dir.join("p.velt");
    let src = "function main() {\n  console.log(process.env.VELT_VIR_KEY_OUT ?? \"unset\");\n  \
               console.log(process.env.VELT_VIR_KEY_SALT ?? \"unset\");\n}\n";
    std::fs::write(&file, src).unwrap();
    let out = dir.join("key").to_string_lossy().into_owned();
    let vars = [
        ("VELT_VIR_KEY_OUT", out.as_str()),
        ("VELT_VIR_KEY_SALT", "s"),
    ];
    let o = velt(dir, &["run"], &file, &vars);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "unset\nunset\n");
    assert!(dir.join("key").is_file(), "the build still wrote its key");
}
