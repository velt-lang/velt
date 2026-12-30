//! Prebuilt hook modules under `velt dev`'s JIT (veltc `std_cache/prebuilt_jit.rs`): the JIT host
//! calls the objects the build cache holds in one shared library it loads, which calls the
//! mimalloc inside `velt`; where that library can't be made, the modules are compiled in, with the
//! same output.

use std::io::BufRead;
use std::path::Path;
use std::process::Output;

mod no_window;
mod rc_stats;
// The `velt dev` session only: its HTTP and signal helpers serve tests/reload.rs.
#[allow(dead_code)]
mod reload_support;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

/// Strings made by the trim, case, replace and fill modules' objects and dropped by the program
/// (and the other way round: the program's strings are what the objects read and copy), and
/// `charCodeAt` of non-ASCII ones, which the positions module translates (its cache of
/// translations is thread-local values of its own, which the library defines; keyed by std's
/// process static `STR_EPOCH`, whose word is `velt`'s).
const PROGRAM: &str = r#"function main() {
  const n = process.argv.length + 99;
  const base = "  a string long enough to live on the heap, " + n.toString() + "  ";
  let total = 0;
  for (let i = 0; i < n; i++) {
    const s = base + i.toString();
    total += s.toUpperCase().length + s.trim().length + s.replaceAll("a", "bb").length;
    total += s.padEnd(80, "-").length;
    total += (s + "é" + s).charCodeAt(s.length + 2 + i % 7);
  }
  console.log(total);
}
"#;
const OUTPUT: &str = "32221";

/// The modules whose objects the program calls: none keeps state of the program's.
const MODULES: [&str; 4] = [
    "string/case",
    "string/trim",
    "string/replace",
    "string/fill",
];

/// A module whose object keeps thread-local values (`tls` lines in its manifest), in the library
/// too, which defines them (#2196 M4).
const POSITIONS: &str = "prebuilt hooks: std/lang/string/positions: object found";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `velt run a.velt` in `dir`, with the build cache `dir/cache` and `env` added.
fn run(dir: &Path, env: &[(&str, &str)]) -> Output {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    // A build that links a debug runtime (this profile's) fills objects that allocate through
    // std's checking allocator, as `velt dev`'s JIT in a debug `velt` does (veltc
    // `driver/heap_hooks.rs` `prebuilt_heap`): the same objects.
    cmd.args(["run", "a.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_PREBUILT_HOOKS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    out
}

/// A started `velt dev`, stopped with its host and program when dropped, also when the test
/// fails (`reload_support::stop`).
struct Stopped(std::process::Child);

impl Drop for Stopped {
    fn drop(&mut self) {
        reload_support::stop(&mut self.0);
    }
}

/// The lines of `velt dev`'s supervisor (`velt dev: …`) and of a hook library's link
/// (`velt: std's prebuilt hook library…`) cut out of `raw`, what three processes wrote to one
/// standard error: the rest, the host's lines and the runtime's counters, and those lines. Each
/// of those lines is one write (`style::line`), which no other process cuts, but it may cut the
/// runtime's counters line, which is written in pieces (`rc stats: retain=velt dev: started in
/// 5 ms` and `204 release=…` on the next line). A line not yet complete stays where it is.
fn untangle(raw: &str) -> (String, Vec<String>) {
    const OTHERS: [&str; 2] = ["velt dev: ", "velt: std's prebuilt hook library"];
    let (mut rest, mut others) = (String::new(), vec![]);
    let mut text = raw;
    loop {
        let next = (OTHERS.iter())
            .filter_map(|m| text.find(m))
            .min()
            .and_then(|at| Some((at, at + text[at..].find('\n')?)));
        let Some((at, end)) = next else {
            rest.push_str(text);
            return (rest, others);
        };
        rest.push_str(&text[..at]);
        others.push(text[at..=end].to_string());
        text = &text[end + 1..];
    }
}

/// The counters line cut by the supervisor's line, and a link's line not yet complete.
#[test]
fn untangle_cuts_the_other_lines_out_of_the_counters() {
    let raw = "prebuilt hooks: std/lang/string/trim: no object\nrc stats: retain=velt dev: \
               program exited (0)\n204 release=204\nvelt: std's prebuilt hook lib";
    let (host, others) = untangle(raw);
    assert_eq!(
        host,
        "prebuilt hooks: std/lang/string/trim: no object\nrc stats: retain=204 release=204\n\
         velt: std's prebuilt hook lib"
    );
    assert_eq!(others, ["velt dev: program exited (0)\n"]);
}

/// What `velt dev -v a.velt` in `dir` prints until the program exits, under the debug allocator
/// with the runtime's counters: its first line of output and its messages up to the counters, and
/// up to a line holding `until` as well when given (one a background thread prints). With a
/// [`gated_linker`]'s `gate`, `velt dev` and the processes it starts hold it ([`Gate::hold`]),
/// and with [`Opens::AtExit`] it opens once `velt dev` says the program exited.
fn dev(
    dir: &Path,
    env: &[(&str, &str)],
    until: Option<&'static str>,
    gate: Option<(&Gate, Opens)>,
) -> (String, String) {
    let opens = gate.and_then(|(g, o)| (o == Opens::AtExit).then(|| g.path.clone()));
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["dev", "-v", "a.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_DEBUG_ALLOC", "1")
        .env("VELT_RC_STATS", "1")
        .env_remove("VELT_PREBUILT_HOOKS")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    if let Some((g, _)) = gate {
        g.hold(&mut cmd);
    }
    let mut child = Stopped(cmd.spawn().unwrap());
    let out = child.0.stdout.take().unwrap();
    let err = child.0.stderr.take().unwrap();
    let (sent, got) = std::sync::mpsc::channel();
    let sent_err = sent.clone();
    std::thread::spawn(move || {
        let first = std::io::BufReader::new(out).lines().next();
        let _ = sent.send((true, first.and_then(Result::ok).unwrap_or_default()));
    });
    // What it said so far, for the failure when the limit ends it.
    let so_far = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let kept = so_far.clone();
    std::thread::spawn(move || {
        let mut err = std::io::BufReader::new(err);
        let (mut raw, mut said) = (String::new(), String::new());
        loop {
            match err.read_line(&mut raw) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            // The supervisor's and the link's lines, cut out of the host's (`untangle`).
            let (host, others) = untangle(&raw);
            said = format!("{host}{}", others.concat());
            kept.lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone_from(&said);
            let counted = (host.split_inclusive('\n'))
                .any(|l| l.starts_with("rc stats:") && l.ends_with('\n'));
            let seen = until.is_none_or(|u| said.contains(u));
            if others.iter().any(|l| l.contains("program exited")) {
                if let Some(g) = &opens {
                    std::fs::write(g, "").unwrap();
                }
            }
            if counted && seen {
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
    drop(child);
    let said = said.unwrap_or_else(|| {
        let so_far = so_far.lock().unwrap_or_else(|e| e.into_inner());
        panic!(
            "`velt dev` printed no counters{}, in {limit:?}; it said:\n{so_far}",
            until.map(|u| format!(" or no `{u}`")).unwrap_or_default()
        )
    });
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

/// What the link of the library says under `-v` when it is done (`prebuilt_jit.rs`).
const LINKED: &str = "std's prebuilt hook library";

/// A linker in `dir` (`cc`, the system's driver) that starts linking only once a gate file is
/// there, and counts its runs in a file: the linker's path, the gate's, and the count's. A
/// condition, not a time: the links it runs end after what the test makes happen first. A linker
/// still waiting when `dir` is removed, or when this test process is gone (a failed or killed
/// test), gives up.
#[cfg(unix)]
fn gated_linker(dir: &Path) -> (String, Gate, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (gate, runs, linker) = (dir.join("gate"), dir.join("links"), dir.join("gated-cc"));
    let script = format!(
        "#!/bin/sh\necho link >> '{}'\nwhile [ ! -f '{}' ]; do\n  [ -d '{}' ] || exit 1\n  \
         kill -0 {} 2>/dev/null || exit 1\n  sleep 0.05\ndone\nexec cc \"$@\"\n",
        runs.display(),
        gate.display(),
        dir.display(),
        std::process::id()
    );
    std::fs::write(&linker, script).unwrap();
    std::fs::set_permissions(&linker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (ended, held) = std::io::pipe().unwrap();
    let gate = Gate {
        path: gate,
        ended: Some(ended),
        held: Some(held),
    };
    (linker.display().to_string(), gate, runs)
}

/// When [`dev`] opens a [`Gate`].
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(unix), allow(dead_code))]
enum Opens {
    /// Once `velt dev` says the program exited.
    AtExit,
    /// Not: the test opens it ([`Gate::open`]).
    Later,
}

/// The gate of a [`gated_linker`]. The `velt dev`s started with it hold it ([`Gate::hold`]), and
/// so do the processes they start: the hosts, the links, their linker. Dropped, also when a test
/// fails, it opens and waits until all of them have exited, so a link that waited for the gate
/// or for another link's lock doesn't write into the test's directory after it is removed.
#[cfg_attr(not(unix), allow(dead_code))]
struct Gate {
    path: std::path::PathBuf,
    /// The pipe's read end: it ends once every process holding the write end has exited.
    ended: Option<std::io::PipeReader>,
    /// The write end, which the processes started with [`Gate::hold`] inherit.
    held: Option<std::io::PipeWriter>,
}

#[cfg_attr(not(unix), allow(dead_code))]
impl Gate {
    fn open(&self) {
        std::fs::write(&self.path, "").unwrap();
    }

    /// `cmd`'s process, and those it starts, inherit the write end of the gate's pipe (which this
    /// process opened not to be inherited).
    fn hold(&self, cmd: &mut std::process::Command) {
        #[cfg(unix)]
        if let Some(held) = &self.held {
            use std::os::fd::AsRawFd;
            use std::os::unix::process::CommandExt;
            let fd = held.as_raw_fd();
            // SAFETY: runs in the child between fork and exec; `fcntl` is async-signal-safe and
            // changes only the child's descriptor flags.
            unsafe {
                cmd.pre_exec(move || match libc::fcntl(fd, libc::F_SETFD, 0) {
                    -1 => Err(std::io::Error::last_os_error()),
                    _ => Ok(()),
                });
            }
        }
        #[cfg(not(unix))]
        let _ = cmd;
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.path, "");
        drop(self.held.take());
        let Some(mut ended) = self.ended.take() else {
            return;
        };
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = std::io::Read::read_to_end(&mut ended, &mut vec![]);
            let _ = done.send(());
        });
        // timing: a limit on links that never end, which only a broken link reaches.
        let _ = wait.recv_timeout(std::time::Duration::from_secs(300));
    }
}

/// Without a library, the modules are compiled in and `-v` says why: the start that finds none
/// links it in the background (here first with no linker, which fails), and the next one loads
/// it and calls the objects in it. The same output, and under the debug allocator the same
/// counters, all balanced: the strings the objects make are the runtime's blocks the program
/// frees. The link that succeeds ends after the program exited, which ends the host that
/// started it: the link says itself that it is done (#4387). On Windows the library is a DLL
/// that imports from `velt.exe` (velt_link `hook_library.rs`).
#[test]
fn velt_dev_calls_the_objects_in_a_library_on_the_runtime_of_velt() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    // The objects, as `velt cache warm` stores them.
    run(dir, &[("VELT_PREBUILT_HOOKS", "fill")]);
    let (out, compiled) = dev(dir, &[("VELT_PREBUILT_HOOKS", "0")], None, None);
    assert_eq!(out, OUTPUT, "{compiled}");
    let linked = Some(LINKED);
    let unlinkable = [("VELT_LINKER", "velt-no-such-linker")];
    let (out, unlinked) = dev(dir, &unlinkable, linked, None);
    assert_eq!(out, OUTPUT, "{unlinked}");
    assert!(
        unlinked.contains("std's prebuilt hook modules are compiled in"),
        "{unlinked}"
    );
    assert!(unlinked.contains("its link failed"), "{unlinked}");
    #[cfg(unix)]
    let (linker, gate, _) = gated_linker(dir);
    #[cfg(unix)]
    let (env, held) = (
        [("VELT_LINKER", linker.as_str())],
        Some((&gate, Opens::AtExit)),
    );
    #[cfg(not(unix))]
    let env: [(&str, &str); 0] = [];
    #[cfg(not(unix))]
    let held: Option<(&Gate, Opens)> = None;
    let (out, linking) = dev(dir, &env, linked, held);
    assert_eq!(out, OUTPUT, "{linking}");
    assert!(linking.contains("hook library is linked"), "{linking}");
    let (out, loaded) = dev(dir, &[], None, None);
    assert_eq!(out, OUTPUT, "{loaded}");
    for m in MODULES {
        let line = format!("prebuilt hooks: std/lang/{m}: object found");
        assert!(loaded.contains(&line), "{line}\n{loaded}");
        assert!(
            unlinked.contains(&format!("std/lang/{m}: no object")),
            "{unlinked}"
        );
    }
    assert!(loaded.contains(POSITIONS), "{loaded}");
    let (with, without) = (counters(&loaded), counters(&compiled));
    assert_eq!(with, without);
    // Blocks and heap strings balance together (`rc_stats::balance`).
    let balance = rc_stats::balance(with);
    assert!(balance.is_some_and(|(a, f)| a == f), "{with}");
    // The case, replace and fill objects' results, three a round for 100 rounds, are std's
    // blocks (built in std's builder, #2196 S4 step 3b), as the program's own concatenations are.
    let made = counter(with, "blocks").split('/').next().unwrap_or("0");
    assert!(made.parse::<u64>().unwrap() >= 300, "{with}");
}

/// A program that keeps printing a string `trim` made, tagged `v1`.
const WATCHED: &str = r#"function main() {
  const s = "  x" + (process.argv.length > 99 ? "!" : "") + "  ";
  setInterval(() => {
    console.log("[" + s.trim() + "]v1");
  }, 100);
}
"#;

/// [`WATCHED`] that also prints whether freeing a
/// non-ASCII string whose positions it translated (positions.velt, in the library) bumped
/// `STR_EPOCH` as the prebuilt test hook reads it (std/lang/hooks/prebuilt_probe.velt's object,
/// in the library) and as the program reads it (`true`: one word), the code unit it read, and
/// `PROBE_MARK` as the hook reads it after the program set it to 7 (one value per thread: the
/// library defines it, the program calls its accessors there).
const EPOCH_WATCHED: &str = r#"import { epoch, ownEpoch, mark, setMark } from "velt/zz_prebuilt";

function codeAt(n: i64): i64 {
  let w = "";
  for (let i: i64 = 0; i < n; i++) {
    w += "é日😀a";
  }
  return w.charCodeAt(n * 2 + 1);
}

function main() {
  const s = "  x" + (process.argv.length > 99 ? "!" : "") + "  ";
  setInterval(() => {
    const before = epoch();
    const c = codeAt(100);
    const after = epoch();
    const one = after > before && after == ownEpoch();
    setMark(7);
    console.log(`[${s.trim()}]v1 ${one} ${c} ${mark()}`);
  }, 100);
}
"#;

/// The end of each line of [`EPOCH_WATCHED`].
const ONE_WORD: &str = " true 26085 7";

/// The test hooks of std/lang/hooks/prebuilt_probe.velt by role, as the module `velt/zz_prebuilt`
/// of a copied std (no program can name them).
const PROBE: &str = r#"import { hookCall } from "velt/lang/intrinsics";
import { STR_EPOCH } from "velt/lang/hooks/process_statics";
import { PROBE_MARK } from "velt/lang/hooks/prebuilt_probe_mark";

/** `probeEpoch` by role: `STR_EPOCH` as the hook reads it. */
export function epoch(): u64 {
  return hookCall("prebuilt_probe_epoch");
}

/** `STR_EPOCH` as the program reads it. */
export function ownEpoch(): u64 {
  return STR_EPOCH.load();
}

/** `probeMark` by role: `PROBE_MARK` on this thread as the hook reads it. */
export function mark(): u64 {
  return hookCall("prebuilt_probe_mark");
}

/** `PROBE_MARK` on this thread becomes `v`, as the program writes it. */
export function setMark(v: u64): void {
  PROBE_MARK.set(v);
}
"#;

/// What makes `trim` keep the leading blanks, in std/lang/string/trim.velt.
const TRIM_BODY: &str = "return byteSlice(s, start as u64, trailing(s, start, n)";
const TRIM_EDITED: &str = "return byteSlice(s, 0, trailing(s, start, n)";

/// `velt build main.velt` in `dir`, storing the hook objects it misses (std from `std`).
fn fill(dir: &Path, std: &Path) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "filled"])
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_PREBUILT_HOOKS", "fill")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
}

/// One `velt dev` host, two std states. An edit of a std file of a module in the library reloads
/// the program as an edit of a loaded std file does (its files are watched though the module is
/// never loaded). Then, with the edited module's object stored, a reload links a second library
/// and the program calls the edited `trim` in it, not the first library's. Throughout, the
/// program (which has positions.velt, a lasting module) and the test hook's object in each library use one
/// `STR_EPOCH` (`velt`'s word), which a string freed before and after each reload bumps.
#[test]
fn a_std_edit_reloads_and_the_next_library_replaces_the_first() {
    let tmp = test_dir::TestDir::new();
    // The std copy beside the program's directory, not in it (whose files are watched anyway).
    let (dir, std) = (&tmp.path().join("app"), tmp.path().join("std"));
    wasm_tools::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    std::fs::create_dir_all(std.join("zz_prebuilt")).unwrap();
    std::fs::write(std.join("zz_prebuilt/index.velt"), PROBE).unwrap();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("main.velt"), EPOCH_WATCHED).unwrap();
    fill(dir, &std);
    let (std_s, cache) = (
        std.display().to_string(),
        dir.join("cache").display().to_string(),
    );
    let env = [
        ("VELT_STD", std_s.as_str()),
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
        // What `fill` stores meanwhile, only a cold check looks for.
        ("VELT_DEV_WARM", "off"),
    ];
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    // A program edit, tagging the lines `tag` (each a size of its own, so each edit is seen).
    let edit = |tag: &str| {
        let mark = dev.mark();
        std::fs::write(dir.join("main.velt"), EPOCH_WATCHED.replace("]v1", tag)).unwrap();
        mark
    };
    let line = |text: &str| format!("{text}{ONE_WORD}");
    // Each module of the library that the program calls (the test hook's object imports
    // `STR_EPOCH`: `velt`'s word).
    let found = |mark| {
        for m in ["string/trim", "hooks/prebuilt_probe"] {
            let said = format!("std/lang/{m}: object found");
            dev.wait_stderr(mark, &said).unwrap();
        }
    };
    let linked = "hook library is linked and open";
    // The first start links the library in the background, and the thread waiting for the link
    // opens it; a reload takes it, and opens no file.
    dev.wait_stdout(Default::default(), &line("[x]v1")).unwrap();
    dev.wait_stderr(Default::default(), linked).unwrap();
    let mark = edit("]v11");
    dev.wait_stdout(mark, &line("[x]v11")).unwrap();
    found(mark);
    dev.wait_stderr(mark, "hook library is open already")
        .unwrap();
    // The std edit: `trim` keeps the leading blanks.
    let trim = std.join("lang/string/trim.velt");
    let src = std::fs::read_to_string(&trim).unwrap();
    assert_eq!(src.matches(TRIM_BODY).count(), 1);
    let mark = dev.mark();
    std::fs::write(&trim, src.replace(TRIM_BODY, TRIM_EDITED)).unwrap();
    dev.wait_stdout(mark, &line("[  x]v11")).unwrap();
    // Its object stored: a reload links the next library, and the one after loads it, which
    // holds the edited `trim`.
    fill(dir, &std);
    let mark = edit("]v222");
    dev.wait_stdout(mark, &line("[  x]v222")).unwrap();
    dev.wait_stderr(mark, linked).unwrap();
    let mark = edit("]v3333");
    dev.wait_stdout(mark, &line("[  x]v3333")).unwrap();
    found(mark);
    // Each reload kept the program, also the ones that moved modules between it and a library:
    // std's writer, whose start registers its exit flush, stays in the program (its manifest's
    // `held` lines).
    let said = dev.stderr_since(Default::default());
    let restarts: Vec<&String> = said.iter().filter(|l| l.contains("restarted")).collect();
    assert!(restarts.is_empty(), "{restarts:?}");
}

/// Module state and what the program put into it while it ran.
const STATE_WATCHED: &str = r#"import { greetings, names, word } from "./words";

const kept: string[] = [];
const seen = new Map<string, number>();
kept.push("  first  ".trim());
seen.set("one", 1);
let turns = 0;

setInterval(() => {
  turns++;
  console.log(`${word()} ${greetings[0]} ${names[0]} ${kept.length} ${seen.size} ${turns > 1}`);
}, 50);
"#;

/// The module of it that is edited: a function, a value made of a constant, and one whose own
/// initializer changes.
const STATE_WORDS: &str = r#"const SUFFIX = "-1";
export const greetings = ["hello"].map((word) => word + SUFFIX);
export const names = ["one"].slice();

export function word(): string {
  return "v1";
}
"#;

/// The first save after the library was linked moves std's hooks out of the program: the functions
/// that call them are compiled again and make the same values, so the module state stays. What was
/// made of a constant changed in the same save, here by a closure in std's `map`, is made again.
#[test]
fn a_reload_that_takes_the_library_keeps_module_state() {
    for warm in ["1", "off"] {
        let tmp = test_dir::TestDir::new();
        let dir = tmp.path();
        let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
        std::fs::write(dir.join("main.velt"), STATE_WATCHED).unwrap();
        std::fs::write(dir.join("words.velt"), STATE_WORDS).unwrap();
        fill(dir, &std);
        let (std_s, cache) = (
            std.display().to_string(),
            dir.join("cache").display().to_string(),
        );
        let env = [
            ("VELT_STD", std_s.as_str()),
            ("VELT_BUILD_CACHE", cache.as_str()),
            ("VELT_STD_OBJECT_STATS", "1"),
            ("VELT_DEV_WARM", warm),
        ];
        let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
        dev.wait_stdout(Default::default(), "v1 hello-1 one 1 1 true")
            .unwrap();
        dev.wait_stderr(Default::default(), "hook library is linked and open")
            .unwrap();
        let mark = dev.mark();
        let edited = (STATE_WORDS.replace("v1", "v22"))
            .replace("-1", "-2")
            .replace("one", "two");
        std::fs::write(dir.join("words.velt"), edited).unwrap();
        // The reload that takes the library.
        dev.wait_stderr(mark, "std/lang/string/trim: object found")
            .unwrap();
        let first = dev.stdout_after("v22 ").unwrap();
        assert!(
            first.ends_with("hello-2 two 1 1 true"),
            "VELT_DEV_WARM={warm}: {first}"
        );
    }
}

/// With warm reloads: an edit of a std file whose module is in the library in use, which the program
/// never loads, takes the new text at once, and the saves after it keep it.
#[test]
fn a_std_edit_of_a_library_module_refuses_a_warm_reload() {
    let tmp = test_dir::TestDir::new();
    let (dir, std) = (&tmp.path().join("app"), tmp.path().join("std"));
    wasm_tools::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("main.velt"), WATCHED).unwrap();
    fill(dir, &std);
    let (std_s, cache) = (
        std.display().to_string(),
        dir.join("cache").display().to_string(),
    );
    let env = [
        ("VELT_STD", std_s.as_str()),
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
        ("VELT_DEV_WARM", "1"),
    ];
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    let edit = |tag: &str| {
        let mark = dev.mark();
        std::fs::write(dir.join("main.velt"), WATCHED.replace("]v1", tag)).unwrap();
        mark
    };
    dev.wait_stderr(Default::default(), "hook library is linked and open")
        .unwrap();
    let mark = edit("]v11");
    dev.wait_stdout(mark, "[x]v11").unwrap();
    dev.wait_stderr(mark, "std/lang/string/trim: object found")
        .unwrap();
    // `trim` keeps the leading blanks.
    let trim = std.join("lang/string/trim.velt");
    let src = std::fs::read_to_string(&trim).unwrap();
    let mark = dev.mark();
    std::fs::write(&trim, src.replace(TRIM_BODY, TRIM_EDITED)).unwrap();
    dev.wait_stdout(mark, "[  x]v11").unwrap();
    let mark = edit("]v222");
    dev.wait_stdout(mark, "[  x]v222").unwrap();
}

/// The same in a program too large to take a library at its next save, where the first check of the
/// edit fails: the program stays on its library, and the next save still finds that a file of it
/// changed, also one made while the program itself doesn't compile.
#[test]
fn a_std_edit_of_a_library_module_is_seen_after_a_check_that_failed() {
    let tmp = test_dir::TestDir::new();
    let (dir, std) = (&tmp.path().join("app"), tmp.path().join("std"));
    wasm_tools::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    let program = |tag: &str| {
        let filler = "// a line of a large program\n".repeat(5000);
        WATCHED.replace("]v1", tag) + &filler
    };
    std::fs::create_dir_all(dir).unwrap();
    let main = dir.join("main.velt");
    std::fs::write(&main, program("]v1")).unwrap();
    fill(dir, &std);
    let (std_s, cache) = (
        std.display().to_string(),
        dir.join("cache").display().to_string(),
    );
    let env = [
        ("VELT_STD", std_s.as_str()),
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
        ("VELT_DEV_WARM", "1"),
    ];
    // The library is linked in one start, for the next ones.
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    dev.wait_stderr(Default::default(), "hook library is linked and open")
        .unwrap();
    drop(dev);
    let trim = std.join("lang/string/trim.velt");
    let src = std::fs::read_to_string(&trim).unwrap();
    // `trim` keeps the leading blanks.
    let edited = src.replace(TRIM_BODY, TRIM_EDITED);
    for in_std in [true, false] {
        std::fs::write(&main, program("]v1")).unwrap();
        std::fs::write(&trim, &src).unwrap();
        let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
        dev.wait_stdout(Default::default(), "[x]v1").unwrap();
        dev.wait_stderr(Default::default(), "std/lang/string/trim: object found")
            .unwrap();
        let failed = "build failed";
        let mark = dev.mark();
        if in_std {
            std::fs::write(&trim, src.replace(TRIM_BODY, "return missing(s")).unwrap();
            dev.wait_stderr(mark, failed).unwrap();
            let mark = dev.mark();
            std::fs::write(&trim, &edited).unwrap();
            dev.wait_stdout(mark, "[  x]v1").unwrap();
        } else {
            std::fs::write(&main, program("]v1") + "const n: number = missing;\n").unwrap();
            dev.wait_stderr(mark, failed).unwrap();
            let mark = dev.mark();
            std::fs::write(&trim, &edited).unwrap();
            dev.wait_stderr(mark, failed).unwrap();
        }
        let mark = dev.mark();
        std::fs::write(&main, program("]v22")).unwrap();
        dev.wait_stdout(mark, "[  x]v22").unwrap();
    }
}

/// A link of a std state the host has left (an edit undone while it ran) that ends during a check
/// of the current state changes nothing that check calls: the thread waiting for it only opens
/// the library. A stand-in linker holds the edited state's link until the check of the undone
/// state has taken its library, then lets it end. The stand-in is a shell script: Unix only.
#[cfg(unix)]
#[test]
fn a_stale_link_ending_during_a_check_changes_nothing_it_calls() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = test_dir::TestDir::new();
    let (dir, std) = (&tmp.path().join("app"), tmp.path().join("std"));
    wasm_tools::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("main.velt"), WATCHED).unwrap();
    fill(dir, &std);
    // A link started while `hold` exists waits for `release`.
    let (hold, release, linker) = (
        tmp.path().join("hold"),
        tmp.path().join("release"),
        tmp.path().join("held-cc"),
    );
    let script = format!(
        "#!/bin/sh\nif [ -e '{}' ]; then\n  while [ ! -e '{}' ]; do sleep 0.05; done\nfi\nexec cc \"$@\"\n",
        hold.display(),
        release.display()
    );
    std::fs::write(&linker, script).unwrap();
    std::fs::set_permissions(&linker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (std_s, cache, linker_s) = (
        std.display().to_string(),
        dir.join("cache").display().to_string(),
        linker.display().to_string(),
    );
    let env = [
        ("VELT_STD", std_s.as_str()),
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
        ("VELT_LINKER", linker_s.as_str()),
        // What `fill` stores meanwhile, only a cold check looks for.
        ("VELT_DEV_WARM", "off"),
    ];
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    let edit = |tag: &str| {
        let mark = dev.mark();
        std::fs::write(dir.join("main.velt"), WATCHED.replace("]v1", tag)).unwrap();
        mark
    };
    let found = "std/lang/string/trim: object found";
    // The first state's library, linked and taken by a check.
    dev.wait_stderr(Default::default(), "hook library is linked and open")
        .unwrap();
    let mark = edit("]v11");
    dev.wait_stdout(mark, "[x]v11").unwrap();
    dev.wait_stderr(mark, found).unwrap();
    // The edited state: `trim` keeps the leading blanks; its objects stored, a check starts its
    // library's link, which the stand-in holds.
    let trim = std.join("lang/string/trim.velt");
    let src = std::fs::read_to_string(&trim).unwrap();
    let mark = dev.mark();
    std::fs::write(&trim, src.replace(TRIM_BODY, TRIM_EDITED)).unwrap();
    dev.wait_stdout(mark, "[  x]v11").unwrap();
    fill(dir, &std);
    std::fs::write(&hold, b"").unwrap();
    let mark = edit("]v222");
    dev.wait_stdout(mark, "[  x]v222").unwrap();
    dev.wait_stderr(mark, "their library is being linked")
        .unwrap();
    std::fs::remove_file(&hold).unwrap();
    // The edit undone and the first state's objects stored again (the edited state's replaced
    // `trim`'s manifest): a check takes the first state's library from the cache, and the held
    // link ends while it runs.
    let mark = dev.mark();
    std::fs::write(&trim, &src).unwrap();
    dev.wait_stdout(mark, "[x]v222").unwrap();
    fill(dir, &std);
    let mark = edit("]v3333");
    dev.wait_stderr(mark, found).unwrap();
    std::fs::write(&release, b"").unwrap();
    dev.wait_stderr(mark, "hook library is linked and open")
        .unwrap();
    dev.wait_stdout(mark, "[x]v3333").unwrap();
}

/// A program that exits at once ends its host before a slow link is done: the link runs in a
/// process of its own (`velt cache hook-library`), which outlives the host. Ten such starts while
/// the first link waits (a gated linker: no start finds the library, and their own links wait for
/// its lock), then ten after it is stored: one link and one library of each kind (std's lasting modules
/// have their own), which every later start loads, and no temporary directory left. The gated linker is a shell script: Unix only.
#[cfg(unix)]
#[test]
fn quick_exits_link_the_library_once_and_leave_nothing_behind() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    run(dir, &[("VELT_PREBUILT_HOOKS", "fill")]);
    let temp = dir.join("tmp");
    std::fs::create_dir_all(&temp).unwrap();
    let (linker, gate, runs) = gated_linker(dir);
    let temp_s = temp.display().to_string();
    let env = [
        ("TMPDIR", temp_s.as_str()),
        ("VELT_LINKER", linker.as_str()),
    ];
    let found = "std/lang/string/trim: object found";
    for i in 0..10 {
        let (out, said) = dev(dir, &env, None, Some((&gate, Opens::Later)));
        assert_eq!(out, OUTPUT, "{said}");
        assert!(!said.contains(found), "start {i} found the library\n{said}");
        assert!(said.contains("is being linked"), "start {i}\n{said}");
    }
    let libraries = dir.join("cache/v5/stdhooklib/files");
    let stored = || -> Vec<std::path::PathBuf> {
        (std::fs::read_dir(&libraries)
            .into_iter()
            .flatten()
            .flatten())
        .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
        .map(|f| f.path())
        .filter(|p| p.extension().is_none())
        .collect()
    };
    // The links' directories (`velt-hook-lib-*`), not the sockets of the `velt dev` killed here.
    let left = || -> Vec<std::path::PathBuf> {
        (std::fs::read_dir(&temp).unwrap().flatten())
            .map(|e| e.path())
            .filter(|p| (p.file_name().unwrap().to_string_lossy()).starts_with("velt-hook-"))
            .collect()
    };
    // The gate opens: the first link of each ends, storing its library and removing its directory.
    gate.open();
    // timing: a limit on waiting for that, which only a broken link reaches.
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(300);
    while (stored().len() < 2 || !left().is_empty()) && std::time::Instant::now() < limit {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    for i in 0..10 {
        let (out, said) = dev(dir, &env, None, None);
        assert_eq!(out, OUTPUT, "{said}");
        assert!(
            said.contains(found),
            "start {} after the link\n{said}",
            i + 10
        );
    }
    let links = std::fs::read_to_string(&runs).unwrap_or_default();
    assert_eq!(links.lines().count(), 2, "links run: {links:?}");
    assert_eq!(stored().len(), 2, "{:?}", stored());
    assert!(left().is_empty(), "left in TMPDIR: {:?}", left());
}

/// The link runs after other work (`velt cache hook-library` lowers its own priority): its linker,
/// here one that records the niceness it inherited and fails, runs 10 nicer than its caller. The
/// command runs 5 nicer than this test, so a niceness set rather than added (10) fails too.
#[cfg(unix)]
#[test]
fn the_library_links_at_a_lower_priority() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let (linker, niceness) = (dir.join("record-cc"), dir.join("niceness"));
    // `ps` reads a niceness on Linux and macOS alike (macOS's `nice` prints none).
    let script = format!(
        "#!/bin/sh\nps -o nice= -p $$ > '{}'\nexit 1\n",
        niceness.display()
    );
    std::fs::write(&linker, script).unwrap();
    std::fs::set_permissions(&linker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let os = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-gnu"
    };
    let target = format!("{}-{os}", std::env::consts::ARCH);
    std::fs::write(dir.join("some.o"), "for the linker to refuse").unwrap();
    let ps = no_window::command("ps")
        .args(["-o", "nice=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    let ours: i32 = String::from_utf8(ps.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let out = no_window::command("nice")
        .args(["-n", "5", env!("CARGO_BIN_EXE_velt")])
        .args(["cache", "hook-library", "--target", &target, "--key"])
        .arg("0".repeat(64))
        .arg(dir.join("some.o"))
        .env("VELT_LINKER", &linker)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .output()
        .unwrap();
    assert!(!out.status.success(), "the stand-in linker fails");
    let theirs = std::fs::read_to_string(&niceness)
        .unwrap_or_else(|_| panic!("the linker did not run\n{}", text(&out.stderr)));
    assert_eq!(theirs.trim().parse::<i32>().unwrap(), (ours + 15).min(19));
}

/// Windows: the link a start leaves to the background (`velt cache hook-library`) leaves the job
/// that ends `velt dev`'s programs with it (dev/job.rs), as on Unix it leaves the terminal's
/// process group: a `velt dev` killed while the link runs leaves it to store the library, which
/// the next start loads.
#[cfg(windows)]
#[test]
fn a_link_outlives_the_velt_dev_that_started_it() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    run(dir, &[("VELT_PREBUILT_HOOKS", "fill")]);
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["dev", "-v", "a.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env_remove("VELT_PREBUILT_HOOKS")
        .env_remove("VELT_RT_LINK")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    let mut err = std::io::BufReader::new(child.stderr.take().unwrap()).lines();
    let mut said = String::new();
    for line in err.by_ref() {
        let Ok(line) = line else { break };
        said.push_str(&line);
        said.push('\n');
        // (That of the lasting modules, then the other.)
        if line.contains("hook modules are compiled in: their library is being linked") {
            break;
        }
    }
    assert_eq!(said.matches("is being linked").count(), 2, "{said}");
    // The links share that standard error (`-v`): read it to its end, as a terminal would.
    std::thread::spawn(move || err.for_each(drop));
    // Killed at once: the links have just started.
    child.kill().unwrap();
    child.wait().unwrap();
    // An entry of the build cache's (its checksum beside it is a `.check`).
    let libraries = dir.join("cache/v5/stdhooklib/files");
    let stored = || {
        (std::fs::read_dir(&libraries)
            .into_iter()
            .flatten()
            .flatten())
        .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
        .filter(|f| f.path().extension().is_none())
        .count()
    };
    // timing: a limit on a link that never ends, which only a killed or broken link reaches.
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(300);
    while stored() < 2 {
        assert!(
            std::time::Instant::now() < limit,
            "not both libraries in {}",
            libraries.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let (out, loaded) = dev(dir, &[], None, None);
    assert_eq!(out, OUTPUT, "{loaded}");
    for m in MODULES {
        let line = format!("prebuilt hooks: std/lang/{m}: object found");
        assert!(loaded.contains(&line), "{line}\n{loaded}");
    }
}
