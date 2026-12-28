//! Reload goldens: drive `velt dev` through `tests/reload/<case>/<step>/` and check what the
//! running program does after each step.
//!
//! Each step directory holds the files to write into the program directory (step 1: the whole
//! program, later steps: the files that change) and an `expect` file with lines in order:
//! - `action: start|swap|restart|keep|exit`: the supervisor started the program, hot-swapped
//!   the change into it (JIT mode; `--exe` mode restarts instead), replaced it after a good
//!   build, kept the old version after a failed build, or saw the program exit;
//! - `reason: <text>`: (JIT mode) the restart said `restarted (<text>)`;
//! - `get <path>: <body>`: an HTTP GET to the program (its port comes from its
//!   `listening on <port>` line) answers `<body>`;
//! - `background: <path>`: start a GET that stays in flight across the next step's reload;
//! - `await <path>: <body>`: that GET answers `<body>`, after this step's action happened;
//! - `stdout: <line>`: the program printed `<line>` during this step.
//!
//! A line starting with `jit ` or `exe ` applies to that mode only (state that survives a hot
//! swap starts over on a restart). Every case runs in both `velt dev` modes (JIT host and
//! `--exe`) on every platform. For servers a client thread keeps connecting throughout; since
//! the supervisor hands the listening socket over, no connection may be refused. Each case is a
//! test, `reload_goldens::<case>`; `VELT_RELOAD=<text>` runs only the cases whose name contains
//! the text. `bench_save_to_first_response` (ignored) times save → first new response.

mod no_window;
#[path = "reload_support/bench.rs"]
mod reload_bench;
mod reload_support;
mod test_dir;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reload_support::{get, Background, Dev, Mark, Probe};
use test_dir::TestDir;

/// One `expect` line.
#[derive(Debug)]
enum Expect {
    Action(String),
    Reason(String),
    Get(String, String),
    Background(String),
    Await(String, String),
    Stdout(String),
}

/// The two `velt dev` modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Jit,
    Exe,
}

impl Mode {
    fn flags(self) -> &'static [&'static str] {
        match self {
            Mode::Jit => &[],
            Mode::Exe => &["--exe"],
        }
    }
}

/// `expect` lines that apply in `mode`.
fn parse_expect(text: &str, mode: Mode) -> Vec<Expect> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            let (key, value) = line
                .split_once(": ")
                .unwrap_or_else(|| panic!("bad expect line `{line}`"));
            let (only, key) = match key.split_once(' ') {
                Some(("jit", rest)) => (Some(Mode::Jit), rest),
                Some(("exe", rest)) => (Some(Mode::Exe), rest),
                _ => (None, key),
            };
            if only.is_some_and(|m| m != mode) {
                return None;
            }
            Some(parse_line(line, key, value))
        })
        .collect()
}

fn parse_line(line: &str, key: &str, value: &str) -> Expect {
    let value = value.to_string();
    match key {
        "action" => Expect::Action(value),
        "reason" => Expect::Reason(value),
        "stdout" => Expect::Stdout(value),
        "background" => Expect::Background(value),
        _ => {
            if let Some(path) = key.strip_prefix("get ") {
                Expect::Get(path.to_string(), value)
            } else if let Some(path) = key.strip_prefix("await ") {
                Expect::Await(path.to_string(), value)
            } else {
                panic!("bad expect line `{line}`")
            }
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn steps(case: &Path) -> Vec<PathBuf> {
    let mut steps: Vec<PathBuf> = std::fs::read_dir(case)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    steps.sort_by_key(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(u32::MAX)
    });
    steps
}

/// Put a step's files (all but `expect`) into the program directory the way an editor saves:
/// each file is written to a temporary name and renamed into place, so `velt dev` never sees
/// it half-written, and files new to the directory come first, so a module exists before the
/// files that import it change. They get the current time as their mtime (a copy keeps the
/// source's, and two versions with the same length and checkout time would look unchanged).
/// The project the cases run in: their servers are packages/http-server's, a path dependency.
fn manifest(dir: &Path) {
    let manifest = dir.join("package.velt");
    if manifest.exists() {
        return;
    }
    let server = root().join("packages/http-server");
    let path = server.to_string_lossy().replace('\\', "/");
    std::fs::write(
        manifest,
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"reload-case\",\n  version: \"0.0.0\",\n  dependencies: {{ \"http-server\": {{ path: \"{path}\" }} }},\n}};\n"
        ),
    )
    .unwrap();
}

fn apply(step: &Path, dir: &Path) {
    manifest(dir);
    let mut files: Vec<PathBuf> = std::fs::read_dir(step)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.file_name().is_some_and(|n| n != "expect"))
        .collect();
    files.sort_by_key(|path| (dir.join(path.file_name().unwrap()).exists(), path.clone()));
    for path in files {
        save(
            &dir.join(path.file_name().unwrap()),
            std::fs::read(&path).unwrap(),
        );
    }
}

/// Write `path` like an editor: to a temporary name next to it (not a `.velt` file), then renamed
/// into place, so a watcher never sees it half-written.
fn save(path: &Path, contents: impl AsRef<[u8]>) {
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(path.file_name().unwrap());
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    std::fs::write(&tmp, contents).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

/// What a case keeps between expectations.
struct Run<'d> {
    dev: &'d Dev,
    mode: Mode,
    probe: Option<Probe>,
    /// When this step's action happened.
    acted: Option<Instant>,
    background: HashMap<String, Background>,
}

/// `case`, with each warm version also built cold and compared (`VELT_DEV_VERIFY=1`), and the
/// build cache in `cache`. In a cache other tests use too, one of them may store prebuilt code of
/// std between the warm build and the cold one, which then takes it: two versions that differ.
fn run_case(case: &Path, mode: Mode, cache: &Path) -> Result<(), String> {
    let cache = cache.to_str().expect("a UTF-8 temporary directory");
    let env = [("VELT_DEV_VERIFY", "1"), ("VELT_BUILD_CACHE", cache)];
    let log = run_case_with(case, mode, &[], &env)?;
    match log.lines().find(|l| l.contains("is not the cold one")) {
        Some(line) => Err(format!("{}: {line}", case.display())),
        None => Ok(()),
    }
}

/// [`run_case`] with `velt dev` given `flags` besides the mode's and `env`: the transcript.
fn run_case_with(
    case: &Path,
    mode: Mode,
    flags: &[&str],
    env: &[(&str, &str)],
) -> Result<String, String> {
    let args: Vec<&str> = mode.flags().iter().chain(flags).copied().collect();
    let dir = TestDir::new();
    let mut dev: Option<Dev> = None;
    let mut probe = None;
    let mut background = HashMap::new();
    for (i, step) in steps(case).iter().enumerate() {
        let ctx = format!("step {}", i + 1);
        let text = std::fs::read_to_string(step.join("expect")).unwrap();
        let expect = parse_expect(&text, mode);
        let mark = dev.as_ref().map(Dev::mark);
        if i > 0 {
            // Let the previous version's file times settle apart from the new ones.
            std::thread::sleep(Duration::from_millis(50));
        }
        apply(step, dir.path());
        let dev = dev.get_or_insert_with(|| Dev::start_with_env(dir.path(), &args, env));
        let mut run = Run {
            dev,
            mode,
            probe: probe.take(),
            acted: None,
            background: std::mem::take(&mut background),
        };
        for e in &expect {
            run.check(mark.unwrap_or_default(), e)
                .map_err(|m| format!("{ctx}: {m}"))?;
        }
        probe = run.probe;
        background = run.background;
    }
    if let Some(probe) = probe {
        let refused = probe.stop();
        if refused > 0 {
            return Err(format!("{refused} connections were refused during reloads"));
        }
    }
    Ok(dev.map(|d| d.transcript()).unwrap_or_default())
}

/// Without std's prebuilt hook library: the first save after its link is built cold to take it.
const NO_LIBRARY: (&str, &str) = ("VELT_PREBUILT_HOOKS", "0");

/// A server's body edit is checked from the kept check and swapped in.
#[test]
fn a_body_edit_reloads_warm() {
    let case = root().join("tests/reload/hello_server");
    let log =
        run_case_with(&case, Mode::Jit, &["-v"], &[NO_LIBRARY]).unwrap_or_else(|e| panic!("{e}"));
    assert!(log.contains("sema (warm)"), "no warm reload:\n{log}");
    // What was lowered again is said with every save: a splice names its functions.
    let lowered = |l: &&str| l.starts_with("velt dev: lowered ");
    let said: Vec<&str> = log.lines().filter(lowered).collect();
    assert!(
        said.iter()
            .any(|l| l.contains(" functions again: ") && !l.contains("lowered all")),
        "no spliced save said:\n{log}"
    );
}

/// A save that does not compile leaves the running version's code kept: the one that mends it
/// lowers its own functions again, not every one.
#[test]
fn the_save_after_a_failed_one_lowers_only_what_changed() {
    let case = root().join("tests/reload/compile_error");
    let env = [("VELT_DEV_WARM", "1"), NO_LIBRARY];
    let log = run_case_with(&case, Mode::Jit, &["-v"], &env).unwrap_or_else(|e| panic!("{e}"));
    let last = (log.lines()).rfind(|l| l.starts_with("velt dev: lowered "));
    assert!(
        last.is_some_and(|l| l.contains(" functions again: ") && !l.contains("lowered all")),
        "{last:?}:\n{log}"
    );
}

/// With warm reloads off every function is lowered again, and `-v` says why.
#[test]
fn a_save_that_lowers_everything_says_why() {
    let case = root().join("tests/reload/hello_server");
    let log = run_case_with(&case, Mode::Jit, &["-v"], &[("VELT_DEV_WARM", "off")])
        .unwrap_or_else(|e| panic!("{e}"));
    let all = |l: &str| l.starts_with("velt dev: lowered all ") && l.contains("reloads are off");
    assert!(log.lines().any(all), "no reason said:\n{log}");
}

/// Files saved just before the start, as the first build read them, are no change: the first
/// reload is the first edit's (a large program's edit waited for a reload that changed nothing).
#[test]
fn a_start_is_followed_by_no_reload_of_its_own() {
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    // Beside the program, where nothing is watched before the first build has read it.
    let lib = dir.path().join("lib");
    std::fs::create_dir(&lib).unwrap();
    save(&lib.join("word.velt"), "export const word = \"v1\";\n");
    let main = main.replace("\"v1\"", "word + \"\"");
    let main = format!("import {{ word }} from \"./lib/word\";\n{main}");
    save(&dir.path().join("main.velt"), &main);
    let dev = Dev::start(dir.path(), &["-v"]);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    save(&dir.path().join("main.velt"), main.replace("\"\"", "\"!\""));
    ok(dev.wait_stderr(Mark::default(), "velt dev: hot-swapped"));
    let log = dev.stderr_since(Mark::default());
    let changed: Vec<_> = (log.iter())
        .filter(|l| l.contains("velt dev: changed: ") || l.contains("no change to the program"))
        .collect();
    assert_eq!(changed.len(), 1, "{log:?}");
    assert!(changed[0].ends_with("main.velt"), "{log:?}");
}

/// A module moved away and back with the text it had: the save that failed without it runs once
/// it is there again.
#[test]
fn a_module_that_comes_back_unchanged_reloads() {
    let dir = TestDir::new();
    manifest(dir.path());
    let word = dir.path().join("word.velt");
    save(&word, "export const word = \"a\";\n");
    let main = |mark: &str| {
        format!(
            "import {{ word }} from \"./word\";\nfunction show(): string {{ return word + \"{mark}\"; }}\n\
             async function main() {{\n  let last = \"\";\n  while (true) {{\n    const now = show();\n    \
             if (now !== last) console.log(now);\n    last = now;\n    await sleep(5);\n  }}\n}}\n"
        )
    };
    save(&dir.path().join("main.velt"), main("1"));
    let dev = Dev::start(dir.path(), &[]);
    dev.wait_stdout(Mark::default(), "a1")
        .unwrap_or_else(|e| panic!("{e}"));
    let away = dir.path().join("word.away");
    std::fs::rename(&word, &away).unwrap();
    save(&dir.path().join("main.velt"), main("2"));
    let failed = dev.wait_stderr(Mark::default(), "build failed");
    failed.unwrap_or_else(|e| panic!("{e}"));
    std::fs::rename(&away, &word).unwrap();
    dev.wait_stdout(Mark::default(), "a2")
        .unwrap_or_else(|e| panic!("{e}"));
}

/// `VELT_DEV_WARM=off` checks every version from its sources.
#[test]
fn no_edit_reloads_warm_when_turned_off() {
    let case = root().join("tests/reload/hello_server");
    let log = run_case_with(&case, Mode::Jit, &["-v"], &[("VELT_DEV_WARM", "off")])
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!log.contains("sema (warm)"), "a warm reload:\n{log}");
}

impl Run<'_> {
    fn check(&mut self, mark: Mark, e: &Expect) -> Result<(), String> {
        match e {
            Expect::Action(action) => {
                self.acted = Some(self.action(mark, action)?);
                Ok(())
            }
            Expect::Reason(reason) if self.mode == Mode::Jit => self
                .dev
                .wait_stderr(mark, &format!("velt dev: restarted ({reason})"))
                .map(drop),
            Expect::Reason(_) => Ok(()),
            Expect::Stdout(line) => self.dev.wait_stdout(mark, line),
            Expect::Get(path, body) => self.get(path, body),
            Expect::Background(path) => {
                let port = self.dev.port()?;
                self.background
                    .insert(path.clone(), Background::start(port, path));
                Ok(())
            }
            Expect::Await(path, body) => self.finish(path, body),
        }
    }

    /// Wait for the stderr line of `action`; when it appeared.
    fn action(&self, mark: Mark, action: &str) -> Result<Instant, String> {
        let needles: &[&str] = match (action, self.mode) {
            ("start", _) => &["velt dev: started"],
            ("swap", Mode::Jit) => &["velt dev: hot-swapped"],
            ("swap", Mode::Exe) | ("restart", _) => &["velt dev: reloaded", "velt dev: restarted"],
            ("keep", _) => &["(the previous version keeps running)"],
            ("exit", _) => &["velt dev: program exited"],
            (other, _) => return Err(format!("unknown action `{other}`")),
        };
        self.dev.wait_stderr_any(mark, needles)
    }

    fn get(&mut self, path: &str, body: &str) -> Result<(), String> {
        let port = self.dev.port()?;
        if self.probe.is_none() {
            self.probe = Some(Probe::start(port));
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            match get(port, path) {
                Ok(got) if got == *body => return Ok(()),
                other if Instant::now() > deadline => {
                    let log = self.dev.transcript();
                    return Err(format!(
                        "GET {path}: want `{body}`, got {other:?}:
{log}"
                    ));
                }
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    /// The background GET of `path` answered `body`, and only after this step's action.
    fn finish(&mut self, path: &str, body: &str) -> Result<(), String> {
        let request = self
            .background
            .remove(path)
            .ok_or_else(|| format!("no background GET {path}"))?;
        let (arrived, got) = request.finish();
        if got.as_deref() != Ok(body) {
            return Err(format!("background GET {path}: want `{body}`, got {got:?}"));
        }
        match self.acted {
            Some(acted) if arrived > acted => Ok(()),
            _ => Err(format!(
                "background GET {path} finished before the reload: it was not in flight"
            )),
        }
    }
}

/// Cases known to fail under the executor in Velt since #2649's switch, on one OS, in one mode:
/// `(case, mode, OS, issue)`. Skipped there, with the issue named.
const KNOWN_FAILING: &[(&str, Mode, &str, &str)] = &[];

/// One test per case, `reload_goldens::<case>`, named after its directory (hence no tests from a
/// directory listing: nextest needs the names in the binary). nextest runs them in parallel
/// (`.config/nextest.toml`, test group `reload`), each under its own time limit: all of them in
/// one test, over 100 compiles one after the other, ran past the 20 minutes a test has on CI.
macro_rules! reload_goldens {
    ($($case:ident)*) => {
        mod reload_goldens {
            $(#[test]
            fn $case() {
                super::reload_golden(stringify!($case));
            })*

            /// Every directory of tests/reload has its test here, and every test its directory.
            #[test]
            fn every_case_has_a_test() {
                let mut tests = vec![$(stringify!($case).to_string()),*];
                tests.sort();
                assert_eq!(super::cases(), tests, "the list of `reload_goldens!`");
            }
        }
    };
}

reload_goldens! {
    any_across_swap
    awaited_in_loop
    closed_server_exits
    closure_captures
    closure_edited_beside_others
    closure_edited_in_another
    closure_moved_async
    closure_numbers_kept
    closure_removed
    compile_error
    constant_in_component
    constant_in_main
    constant_read_later
    console_program
    constant_starts_itself
    counted_change
    counted_seed
    fatal_keeps_stdout
    first_std_module
    fn_identity_change
    generator_expressions
    generic_edit
    graceful_stop
    hello_server
    imported_module
    in_flight
    kept_keys_across_swap
    logging_server
    module_state_kept
    moved_lines
    mutex_module_state
    new_function
    new_module
    os_random
    panic_restarts
    proxy_dropped
    returned_pair
    root_script_state
    shared_counter
    signature_change
    struct_field
    swap_in_a_round
    text_between_tags
    throwing_callback
    told_of_swaps
    type_changes
    view_shapes
    views_beside_literals
}

/// The names of the cases in tests/reload, sorted.
fn cases() -> Vec<String> {
    let mut cases: Vec<String> = std::fs::read_dir(root().join("tests/reload"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    cases.sort();
    cases
}

/// Runs the case `name` in both modes, unless `VELT_RELOAD` leaves it out.
fn reload_golden(name: &str) {
    if !name.contains(&std::env::var("VELT_RELOAD").unwrap_or_default()) {
        return;
    }
    let case = root().join("tests/reload").join(name);
    let mut failures = vec![];
    // One cache for both modes, which run one after the other.
    let cache = TestDir::new();
    for mode in [Mode::Jit, Mode::Exe] {
        if let Some((.., issue)) = KNOWN_FAILING
            .iter()
            .find(|(c, m, os, _)| *c == name && *m == mode && *os == std::env::consts::OS)
        {
            println!("reload: {name} {mode:?} skipped here, known to fail ({issue})");
            continue;
        }
        if let Err(msg) = run_case(&case, mode, cache.path()) {
            failures.push(format!("{name} {mode:?}: {msg}"));
        }
    }
    // (nightly.yml's `flake` job finds the failed cases by these lines' starts.)
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}

/// SIGTERM to the supervisor alone (a process manager, `docker stop`) stops the program the
/// way a reload does and waits for it before `velt dev` exits; the port is closed afterwards.
#[cfg(unix)]
#[test]
fn sigterm_stops_the_program() {
    let dir = TestDir::new();
    apply(&root().join("tests/reload/hello_server/1"), dir.path());
    let mut dev = Dev::start(dir.path(), &[]);
    let started = dev.wait_stderr(Mark::default(), "velt dev: started");
    started.unwrap_or_else(|e| panic!("{e}"));
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    assert!(get(port, "/").is_ok());
    dev.signal(libc::SIGTERM);
    assert_eq!(
        dev.wait_exit(Duration::from_secs(30)),
        Some(128 + libc::SIGTERM)
    );
    assert!(get(port, "/").is_err(), "the program outlived velt dev");
}

/// A server's log line reaches stdout while the server waits for the next request (a worker going
/// idle writes stdout out), before an interrupt stops the program (#2196): the dev JIT registers
/// no exit flush, so this is what keeps a server's log complete should the program end by an exit
/// of the runtime's own.
#[cfg(unix)]
#[test]
fn a_servers_log_is_out_before_an_interrupt() {
    let dir = TestDir::new();
    apply(&root().join("tests/reload/logging_server/1"), dir.path());
    let mut dev = Dev::start(dir.path(), &[]);
    let started = dev.wait_stderr(Mark::default(), "velt dev: started");
    started.unwrap_or_else(|e| panic!("{e}"));
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    let mark = dev.mark();
    assert_eq!(get(port, "/").as_deref(), Ok("v1"));
    dev.wait_stdout(mark, "got a request")
        .unwrap_or_else(|e| panic!("{e}"));
    dev.signal(libc::SIGINT);
    assert_eq!(
        dev.wait_exit(Duration::from_secs(30)),
        Some(128 + libc::SIGINT)
    );
}

/// The listener `velt dev` hands over is close-on-exec in the program (Linux; macOS children get
/// only the descriptors their spawn names): a child the program spawned doesn't hold the port
/// after `velt dev` stops, so the next `velt dev` can bind it while the child still runs.
#[cfg(target_os = "linux")]
#[test]
fn a_spawned_child_does_not_keep_the_port() {
    const PROGRAM: &str = r#"import { serve } from "http-server";
import { spawn } from "velt/process/child";

async function main() {
  const server = await serve({ port: 0 }, async (req: Request): Promise<Response> => {
    return new Response("v1");
  });
  const child = spawn("sleep", ["60"], { stdin: "ignore", stdout: "ignore", stderr: "ignore" });
  console.log(`child ${child.pid}`);
  console.log(`listening on ${server.port}`);
  await sleep(1000000000);
}
"#;
    let dir = TestDir::new();
    apply(&root().join("tests/reload/hello_server/1"), dir.path());
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let mut dev = Dev::start(dir.path(), &[]);
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    let child: i32 = dev
        .stdout_after("child ")
        .unwrap_or_else(|e| panic!("{e}"))
        .trim()
        .parse()
        .expect("the child's pid");
    dev.signal(libc::SIGTERM);
    assert_eq!(
        dev.wait_exit(Duration::from_secs(30)),
        Some(128 + libc::SIGTERM)
    );
    let alive = std::path::Path::new(&format!("/proc/{child}")).exists();
    let bound = std::net::TcpListener::bind(("0.0.0.0", port));
    // SAFETY: plain syscall on the child the program spawned (it was alive a moment ago).
    unsafe { libc::kill(child, libc::SIGKILL) };
    assert!(alive, "the child ended before the check");
    assert!(
        bound.is_ok(),
        "port {port} still held after velt dev stopped: {bound:?}"
    );
}

/// After a restart, the next reload starts a spare host beside the running one (Linux): a
/// failed build's diagnostics appear once, and the spare is killed when the running host fails
/// the build or swaps the change in.
#[cfg(target_os = "linux")]
#[test]
fn spare_host_is_discarded() {
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let write = |text: String| save(&dir.path().join("main.velt"), text);
    let dev = Dev::start(dir.path(), &[]);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    // `main` changed: a restart, so the next reload gets a spare.
    let mark = dev.mark();
    write(main.replace("1000000000", "1000000001"));
    ok(dev.wait_stderr(mark, "velt dev: restarted"));
    let one_program = |what: &str| {
        // A hang guard: the spare is gone at once, but a loaded machine may take its time.
        let deadline = Instant::now() + Duration::from_secs(60);
        while dev.children().len() != 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            dev.children().len(),
            1,
            "{what}: the spare host is still running"
        );
    };
    one_program("after the restart");
    // A failed build: one diagnostic, and the spare is gone.
    let mark = dev.mark();
    write(
        main.replace("1000000000", "1000000001")
            .replace("new Response(", "Response.txt("),
    );
    ok(dev.wait_stderr(mark, "velt dev: build failed"));
    std::thread::sleep(Duration::from_millis(300));
    let errors = dev.stderr_since(mark);
    let count = errors
        .iter()
        .filter(|l| l.contains("is not a static method"))
        .count();
    assert_eq!(count, 1, "{errors:?}");
    one_program("after the failed build");
    // A body edit swaps (still with a spare: the last finished reload restarted); the spare
    // is killed.
    let mark = dev.mark();
    write(main.replace("1000000000", "1000000001").replace("v1", "v2"));
    ok(dev.wait_stderr(mark, "velt dev: hot-swapped"));
    one_program("after the swap");
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(get(port, "/"), Ok("v2".to_string()));
}

/// A save that changes what `main` did at the start restarts the program: the next version starts while
/// the running one still builds the change, not after it. One that changes the code of a handler written
/// in `main` starts none, and is swapped in.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn the_version_after_an_edit_of_main_starts_beside_the_running_one() {
    const BESIDE: &str = "velt dev: main changed: the next version starts beside this one";
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let write = |text: &str| save(&dir.path().join("main.velt"), text);
    let dev = Dev::start(dir.path(), &["-v"]);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    let beside = |mark| dev.stderr_since(mark).iter().any(|l| l.contains(BESIDE));
    let mark = dev.mark();
    let handler = main.replace("v1", "v2");
    write(&handler);
    ok(dev.wait_stderr(mark, "velt dev: hot-swapped"));
    assert!(!beside(mark), "{:?}", dev.stderr_since(mark));
    let mark = dev.mark();
    write(&handler.replace("1000000000", "1000000001"));
    ok(dev.wait_stderr(mark, "velt dev: restarted (main changed"));
    assert!(beside(mark), "{:?}", dev.stderr_since(mark));
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(get(port, "/"), Ok("v2".to_string()));
}

/// The code generated for a type's JSON is among what a build reads, and no file: a version built ahead is
/// not taken for one of a file that changed since, and built once more.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn a_version_with_generated_code_is_built_ahead_once() {
    let dir = TestDir::new();
    let program = |n: u32| {
        format!(
            "type Row = {{ n: number; name?: string }};\nasync function main() {{\n  const row = JSON.parse<Row>(`{{\"n\":{n}}}`);\n  console.log(\"row\", row.n, JSON.stringify(row));\n  await sleep(1000000000);\n}}\n"
        )
    };
    let write = |text: &str| save(&dir.path().join("main.velt"), text);
    write(&program(1));
    let dev = Dev::start(dir.path(), &["-v"]);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    for n in [2, 3, 4] {
        let mark = dev.mark();
        write(&program(n));
        ok(dev.wait_stderr(mark, "velt dev: restarted (main changed"));
        let said = dev.stderr_since(mark);
        let has = |text: &str| said.iter().any(|l| l.contains(text));
        // On Windows each is built ahead for this; elsewhere the later ones are for the restart before.
        let told = has("the next version starts beside this one");
        assert!(told || (n > 2 && !cfg!(windows)), "{said:?}");
        assert!(!has("read a file that changed"), "{said:?}");
    }
}

/// Saves while the next version starts beside the running one: one that breaks the program ends it without
/// a word and leaves the running one, and of two in a row the last is what runs.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn a_save_while_the_next_version_starts_ends_it() {
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let write = |text: &str| save(&dir.path().join("main.velt"), text);
    let dev = Dev::start(dir.path(), &["-v"]);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    // Only Linux says which processes the supervisor has.
    #[cfg(not(target_os = "linux"))]
    let one_program = |_: &str| {};
    #[cfg(target_os = "linux")]
    let one_program = |what: &str| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while dev.children().len() != 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(dev.children().len(), 1, "{what}");
    };
    const BESIDE: &str = "the next version starts beside this one";
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));

    let mark = dev.mark();
    let second = main.replace("1000000000", "1000000001");
    write(&second);
    ok(dev.wait_stderr(mark, BESIDE));
    write(&second.replace("new Response(", "Response.txt("));
    ok(dev.wait_stderr(
        mark,
        "velt dev: build failed (the previous version keeps running)",
    ));
    let said = dev.stderr_since(mark);
    let errors = said.iter().filter(|l| l.contains("error: `Response.txt`"));
    assert_eq!(errors.count(), 1, "{said:?}");
    one_program("after the broken save");
    assert_eq!(get(port, "/"), Ok("v1".to_string()));

    let mark = dev.mark();
    write(&second);
    ok(dev.wait_stderr(mark, BESIDE));
    write(&second.replace("v1", "v2"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while get(port, "/") != Ok("v2".to_string()) {
        assert!(Instant::now() < deadline, "{:?}", dev.stderr_since(mark));
        std::thread::sleep(Duration::from_millis(5));
    }
    one_program("after two saves in a row");
}

/// A host that crashes while it takes a change is reported as such, not as an ordinary reload,
/// and a new host runs the change (#880: a crash during a hot swap printed `reloaded`).
#[test]
fn crash_during_reload_is_reported() {
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let dev = Dev::start_with_env(dir.path(), &[], &[("VELT_DEV_CRASH_ON_RELOAD", "1")]);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    let mark = dev.mark();
    save(&dir.path().join("main.velt"), main.replace("v1", "v2"));
    let crashed = "velt dev: the running program crashed during the reload (";
    ok(dev.wait_stderr(mark, crashed));
    let lines = dev.stderr_since(mark);
    let line = lines.iter().find(|l| l.contains(crashed)).unwrap();
    assert!(line.contains("); restarted it in "), "{line}");
    assert!(
        !lines.iter().any(|l| l.contains("velt dev: reloaded")),
        "{lines:?}"
    );
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while get(port, "/").ok().as_deref() != Some("v2") {
        assert!(Instant::now() < deadline, "the new host does not serve v2");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A program that ends while its host takes a change in is reported as ended, not as reloaded: no
/// process runs the new code until a new host does.
#[test]
fn a_program_that_ends_during_a_reload_is_reported_as_ended() {
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let dev = Dev::start_with_env(dir.path(), &[], &[("VELT_DEV_CRASH_ON_RELOAD", "exit")]);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    let mark = dev.mark();
    save(&dir.path().join("main.velt"), main.replace("v1", "v2"));
    let ended = "the running program exited during the reload (exit code 0); restarted it in ";
    ok(dev.wait_stderr(mark, ended));
    let lines = dev.stderr_since(mark);
    assert!(
        !lines.iter().any(|l| l.contains("hot-swapped")),
        "{lines:?}"
    );
}

/// A host that faults while it swaps says what it touched, on which thread and in which step of
/// the reload, before the supervisor reports the signal and restarts it (#3194).
#[cfg(unix)]
#[test]
fn fault_during_reload_says_where() {
    let dir = TestDir::new();
    let case = root().join("tests/reload/hello_server/1");
    apply(&case, dir.path());
    let main = std::fs::read_to_string(case.join("main.velt")).unwrap();
    let dev = Dev::start_with_env(dir.path(), &[], &[("VELT_DEV_CRASH_ON_RELOAD", "segv")]);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    let mark = dev.mark();
    save(&dir.path().join("main.velt"), main.replace("v1", "v2"));
    // A write to a page that allows none: a protection fault, which macOS delivers as SIGBUS.
    let signal = if cfg!(target_os = "macos") { 10 } else { 11 };
    let crashed =
        format!("velt dev: the running program crashed during the reload (signal {signal})");
    ok(dev.wait_stderr(mark, &crashed));
    let lines = dev.stderr_since(mark);
    let report = format!("velt dev: signal {signal} touching 0x");
    let reports: Vec<_> = (lines.iter())
        .filter(|l| l.starts_with(&report) && l.contains(" at 0x"))
        .collect();
    assert_eq!(reports.len(), 1, "{lines:?}");
    let tail = "on thread `velt-dev-reload`; reload 1: generating and swapping code";
    assert!(reports[0].ends_with(tail), "{lines:?}");
}

/// A host started with `VELT_DEV_QUIET` (a spare) prints nothing about its build; without it
/// the same failed build prints its diagnostics.
#[test]
fn quiet_host_prints_no_diagnostics() {
    let dir = TestDir::new();
    let main = std::fs::read_to_string(root().join("tests/reload/hello_server/1/main.velt"));
    let bad = main.unwrap().replace("new Response(", "Response.txt(");
    manifest(dir.path());
    save(&dir.path().join("main.velt"), bad);
    let host = |quiet: bool| {
        let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["dev", "--host", "main.velt"])
            .current_dir(dir.path());
        if quiet {
            cmd.env("VELT_DEV_QUIET", "1");
        }
        let out = cmd.output().expect("run velt dev --host");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, stderr) = host(false);
    assert_eq!(code, Some(1));
    assert!(stderr.contains("is not a static method"), "{stderr}");
    assert_eq!(host(true), (Some(1), String::new()));
}

/// Windows: a stop channel whose pipe is not there gives up after its deadline (5 s), not
/// after a count of 1 ms sleeps (a timer tick each, 15.6 ms by default: about 78 s), so
/// `joinStop` returns null and the program goes on.
#[cfg(windows)]
#[test]
fn a_stop_channel_with_no_pipe_gives_up_in_seconds() {
    let dir = TestDir::new();
    save(
        &dir.path().join("main.velt"),
        "import { joinStop } from \"velt/dev\";\nfunction main() {\n  console.log(joinStop() == null);\n}\n",
    );
    // Built first, so only the run is timed: a loaded machine's build time cannot push the
    // fixed version over the bound, or hide most of the old loop's.
    let built = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main.exe"])
        .current_dir(dir.path())
        .output()
        .expect("run velt build");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let started = Instant::now();
    let out = crate::no_window::command(dir.path().join("main.exe"))
        .env("VELT_DEV_SOCKET", r"\\.\pipe\velt-dev-no-such-pipe")
        .current_dir(dir.path())
        .output()
        .expect("run the program");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.trim(),
        "true",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The 5 s deadline plus the process's start and exit; the old count of 1 ms sleeps took
    // about 60-80 s.
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "joinStop took {:?}",
        started.elapsed()
    );
}

/// A second SIGTERM exits at once, and takes the program along: the program is killed when
/// `velt dev` exits, instead of draining or running on, orphaned. Checked by how the program
/// ended, not by how soon: the test process becomes the subreaper of its descendants, so the
/// orphaned program becomes its child and its exit status can be read.
///
/// The program is stopped (SIGSTOP) before the first SIGTERM, so it cannot drain and exit by
/// itself; only a SIGKILL ends it. `velt dev`'s graceful stop sends that too, but only after
/// its stop grace (set to a minute here, so a loaded machine cannot delay the second SIGTERM
/// past it), and then reaps the program itself: the program ends as a SIGKILLed zombie handed
/// on to the test process only through the second-interrupt path.
#[cfg(target_os = "linux")]
#[test]
fn second_interrupt_kills_the_program() {
    let dir = TestDir::new();
    apply(&root().join("tests/reload/hello_server/1"), dir.path());
    // Before `Dev`: dropped after it, so it reaps the program `Dev`'s drop kills.
    let mut reaper = Subreaper::become_one();
    let mut dev = Dev::start_with_env(dir.path(), &[], &[("VELT_DEV_STOP_GRACE_MS", "60000")]);
    let started = dev.wait_stderr(Mark::default(), "velt dev: started");
    started.unwrap_or_else(|e| panic!("{e}"));
    let port = dev.port().unwrap_or_else(|e| panic!("{e}"));
    assert!(get(port, "/").is_ok());
    let programs = dev.children();
    assert_eq!(programs.len(), 1, "{programs:?}");
    let program = programs[0] as libc::pid_t;
    reaper.program = Some(program);
    // SAFETY: plain syscall on a child of `velt dev`, which has not reaped it (it is running).
    let rc = unsafe { libc::kill(program, libc::SIGSTOP) };
    assert_eq!(rc, 0, "SIGSTOP: {}", std::io::Error::last_os_error());
    dev.signal(libc::SIGTERM);
    // A second signal sent before the first is delivered would merge with it.
    let deadline = Instant::now() + Duration::from_secs(60);
    while dev.signal_pending(libc::SIGTERM) {
        assert!(
            Instant::now() < deadline,
            "the first SIGTERM was not delivered"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    dev.signal(libc::SIGTERM);
    assert_eq!(
        dev.wait_exit(Duration::from_secs(60)),
        Some(128 + libc::SIGTERM)
    );
    // The program was killed before `velt dev` exited: a zombie handed on to us. A hang guard
    // only: a program left stopped would wait forever.
    let mut status = 0;
    let deadline = Instant::now() + Duration::from_secs(60);
    let reaped = loop {
        // SAFETY: plain syscall; `status` is writable.
        match unsafe { libc::waitpid(program, &mut status, libc::WNOHANG) } {
            0 => {}
            pid => break pid,
        }
        assert!(Instant::now() < deadline, "the program outlived velt dev");
        std::thread::sleep(Duration::from_millis(5));
    };
    let error = std::io::Error::last_os_error();
    reaper.program = None;
    assert_eq!(
        reaped, program,
        "waitpid: {error} (ECHILD: `velt dev` reaped the program itself, after its stop grace)"
    );
    assert!(
        libc::WIFSIGNALED(status) && libc::WTERMSIG(status) == libc::SIGKILL,
        "the program was not killed: wait status {status:#x}"
    );
    assert!(get(port, "/").is_err(), "the port is still open");
}

/// Makes the test process the subreaper of its orphaned descendants (Linux) until dropped.
/// Drop kills and reaps `program` if it was not reaped yet, so a failed test leaves no stopped
/// process behind.
#[cfg(target_os = "linux")]
struct Subreaper {
    program: Option<libc::pid_t>,
}

#[cfg(target_os = "linux")]
impl Subreaper {
    fn become_one() -> Subreaper {
        // SAFETY: plain syscall; it only changes who reaps this process's orphaned
        // descendants. Other tests' orphans then end as zombies of the test process, which
        // they count as gone.
        let rc = unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) };
        assert_eq!(rc, 0, "prctl: {}", std::io::Error::last_os_error());
        Subreaper { program: None }
    }
}

#[cfg(target_os = "linux")]
impl Drop for Subreaper {
    fn drop(&mut self) {
        if let Some(program) = self.program {
            // SAFETY: plain syscalls. `program` is not reaped yet (we would have cleared it),
            // so its pid is not reused; if it is `velt dev`'s child still, waitpid fails.
            unsafe {
                libc::kill(program, libc::SIGKILL);
                libc::waitpid(program, std::ptr::null_mut(), 0);
            }
        }
        // SAFETY: plain syscall.
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 0, 0, 0, 0) };
    }
}
