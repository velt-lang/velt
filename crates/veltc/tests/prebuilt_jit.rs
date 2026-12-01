//! Prebuilt hook modules under `velt dev`'s JIT (veltc `std_cache/prebuilt_jit.rs`): the JIT host
//! calls the objects the build cache holds in one shared library it loads, which calls the
//! runtime inside `velt`; where that library can't be made, the modules are compiled in, with the
//! same output.

use std::io::BufRead;
use std::path::Path;
use std::process::Output;

mod no_window;
mod runtime_support;
mod test_dir;

/// Strings made by the trim, case, replace and fill modules' objects and dropped by the program
/// (and the other way round: the program's strings are what the objects read and copy).
const PROGRAM: &str = r#"function main() {
  const n = process.argv.length + 99;
  const base = "  a string long enough to live on the heap, " + n.toString() + "  ";
  let total = 0;
  for (let i = 0; i < n; i++) {
    const s = base + i.toString();
    total += s.toUpperCase().length + s.trim().length + s.replaceAll("a", "bb").length;
    total += s.padEnd(80, "-").length;
  }
  console.log(total);
}
"#;
const OUTPUT: &str = "23506";

/// The modules whose objects the program calls: none keeps state of the program's.
const MODULES: [&str; 4] = [
    "string/case",
    "string/trim",
    "string/replace",
    "string/fill",
];

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `velt run a.velt` in `dir`, with the build cache `dir/cache` and `env` added.
fn run(dir: &Path, env: &[(&str, &str)]) -> Output {
    runtime_support::build_native_runtime(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "a.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_PREBUILT_HOOKS")
        .env_remove("VELT_RT_LINK");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    out
}

/// What `velt dev -v a.velt` in `dir` prints until the program exits, under the debug allocator
/// with the runtime's counters: its first line of output and its messages up to the counters.
fn dev(dir: &Path, env: &[(&str, &str)]) -> (String, String) {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["dev", "-v", "a.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_RT_DEBUG_ALLOC", "1")
        .env("VELT_RC_STATS", "1")
        .env_remove("VELT_PREBUILT_HOOKS")
        .env_remove("VELT_RT_LINK")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap();
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    let (sent, got) = std::sync::mpsc::channel();
    let sent_err = sent.clone();
    std::thread::spawn(move || {
        let first = std::io::BufReader::new(out).lines().next();
        let _ = sent.send((true, first.and_then(Result::ok).unwrap_or_default()));
    });
    std::thread::spawn(move || {
        let mut said = String::new();
        for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
            said.push_str(&line);
            said.push('\n');
            if line.starts_with("rc stats:") {
                break;
            }
        }
        let _ = sent_err.send((false, said));
    });
    // timing: `velt dev` runs until stopped, waiting for an edit after the program exits, so
    // only a time limit ends this when it is broken.
    let limit = std::time::Duration::from_secs(600);
    let (mut first, mut said) = (None, None);
    while first.is_none() || said.is_none() {
        match got.recv_timeout(limit) {
            Ok((true, line)) => first = Some(line),
            Ok((false, text)) => said = Some(text),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let said = said.expect("`velt dev` printed no counters");
    (first.unwrap_or_else(|| panic!("no output\n{said}")), said)
}

/// The runtime's counters line of `said`.
fn counters(said: &str) -> &str {
    (said.lines())
        .find(|l| l.starts_with("rc stats:"))
        .unwrap_or_else(|| panic!("no counters in\n{said}"))
}

/// A counter of `line` (`rc stats: retain=… alloc=… free=… blocks=made/freed`).
fn counter<'a>(line: &'a str, name: &str) -> &'a str {
    (line.split(' '))
        .find_map(|w| w.strip_prefix(name)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("no `{name}` in {line}"))
}

/// Without a library (no linker here), the modules are compiled in and `-v` says why; with one,
/// the program calls the objects in it. The same output, and under the debug allocator the same
/// counters, all balanced: the strings the objects make are the runtime's blocks the program
/// frees. Windows links no library: the modules are compiled in there.
#[test]
fn velt_dev_calls_the_objects_in_a_library_on_the_runtime_of_velt() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    // The objects, as `velt cache warm` stores them.
    run(dir, &[("VELT_PREBUILT_HOOKS", "fill")]);
    let (out, compiled) = dev(dir, &[("VELT_PREBUILT_HOOKS", "0")]);
    assert_eq!(out, OUTPUT, "{compiled}");
    let (out, unlinked) = dev(dir, &[("VELT_LINKER", "velt-no-such-linker")]);
    assert_eq!(out, OUTPUT, "{unlinked}");
    assert!(
        unlinked.contains("std's prebuilt hook modules are compiled in"),
        "{unlinked}"
    );
    let (out, loaded) = dev(dir, &[]);
    assert_eq!(out, OUTPUT, "{loaded}");
    let found = if cfg!(windows) {
        "no object"
    } else {
        "object found"
    };
    for m in MODULES {
        let line = format!("prebuilt hooks: std/lang/{m}: {found}");
        assert!(loaded.contains(&line), "{line}\n{loaded}");
        assert!(
            unlinked.contains(&format!("std/lang/{m}: no object")),
            "{unlinked}"
        );
    }
    let (with, without) = (counters(&loaded), counters(&compiled));
    assert_eq!(with, without);
    assert_eq!(counter(with, "alloc"), counter(with, "free"), "{with}");
    let blocks = counter(with, "blocks");
    assert_eq!(
        blocks.split_once('/').map(|(a, b)| a == b),
        Some(true),
        "{with}"
    );
    assert!(
        counter(with, "alloc").parse::<u64>().unwrap() >= 400,
        "{with}"
    );
}
