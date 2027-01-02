//! `velt dev`'s library of std's lasting modules (veltc `std_cache/prebuilt_lasting.rs`): a process takes it with
//! its first version or never, and the state in it is the program's one through every save.

use std::path::{Path, PathBuf};
use std::time::Duration;

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

use reload_support::{Dev, Mark};

const LINKED: &str = "the library of std's lasting modules is linked and open";
const REPLACED_LINKED: &str = "std's prebuilt hook library is linked and open";
const TAKEN: &str = "prebuilt hooks: std/lang/hooks/out_native: object found";
const CHECKED: &str = "velt dev: the version handed over is checked";
const UNLIKE: &str = "did not match its sources";

/// Tasks on every worker that lock, wait on each other and sleep, and a tick that says what they did: the executor,
/// the mutex' slow path, thread-local values and stdout's writer, beside module state.
const TASKS: &str = r#"import { workerCount } from "velt/task";
let ticks: i64 = 0;
class Sum { n: i64 = 0; }
async function adds(m: shared<Mutex<Sum>>, c: shared<Atomic<i64>>): Promise<void> {
  while (true) {
    m.with((v) => { v.n += 1; });
    c.add(1);
    await sleep(1);
  }
}
async function one(k: i64): Promise<i64> { await sleep(1); return k; }
async function main() {
  const m = shared(new Mutex<Sum>(new Sum()));
  const c = shared(new Atomic<i64>(0));
  for (let k: i64 = 0; k < workerCount() * 2; k++) { spawn(adds(m, c)); }
  while (true) {
    const got = await Promise.all([spawn(one(1)), spawn(one(2)), one(3)]);
    ticks += 1;
    console.log(said(ticks, got[0] + got[1] + got[2]));
    await sleep(20);
  }
}
function said(n: i64, sum: i64): string { return `TAG1 ${n} ${sum}`; }
"#;

struct Place {
    _tmp: test_dir::TestDir,
    app: PathBuf,
    std: PathBuf,
}

impl Place {
    /// The program `main`, a std of its own, and a build cache with the hooks' objects.
    fn new(main: &str) -> Place {
        let tmp = test_dir::TestDir::new();
        let (app, std) = (tmp.path().join("app"), tmp.path().join("std"));
        let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
        wasm_tools::copy_dir(&own, &std);
        std::fs::create_dir_all(&app).unwrap();
        let place = Place {
            _tmp: tmp,
            app,
            std,
        };
        // (A program that uses all it can: the build stores every object it misses.)
        let texts = "ticks += 1;\n    console.log(\"ab\".repeat(Number(ticks)).charCodeAt(0));";
        place.save(&TASKS.replace("ticks += 1;", texts));
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "main.velt", "-o", "filled"])
            .current_dir(&place.app)
            .env("VELT_STD", &place.std)
            .env("VELT_BUILD_CACHE", place.app.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_PREBUILT_HOOKS", "fill")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        place.save(main);
        place
    }

    fn save(&self, main: &str) {
        let file = self.app.join("main.velt");
        std::fs::write(file.with_extension("new"), main).unwrap();
        std::fs::rename(file.with_extension("new"), file).unwrap();
    }

    fn start(&self) -> Dev {
        self.start_with(&[])
    }

    fn start_with(&self, more: &[(&str, &str)]) -> Dev {
        let cache = self.app.join("cache").to_string_lossy().into_owned();
        let own = [
            ("VELT_STD", self.std.to_str().unwrap()),
            ("VELT_BUILD_CACHE", cache.as_str()),
            ("VELT_STD_OBJECT_STATS", "1"),
        ];
        let env: Vec<_> = own.iter().chain(more).copied().collect();
        let dev = Dev::start_with_env(&self.app, &["-v"], &env);
        // (What a start takes is said before.)
        says(&dev, Mark::default(), "velt dev: started");
        dev
    }

    /// [`Self::new`], after a start that linked the library.
    fn linked(main: &str) -> Place {
        let place = Place::new(main);
        let dev = place.start();
        says(&dev, Mark::default(), LINKED);
        place
    }
}

fn says(dev: &Dev, mark: Mark, line: &str) {
    (dev.wait_stderr(mark, line)).unwrap_or_else(|e| panic!("{e}"));
}

fn count(dev: &Dev, line: &str) -> usize {
    let said = dev.stderr_since(Mark::default());
    said.iter().filter(|l| l.contains(line)).count()
}

/// Five ticks more of `tag`; the last one's number.
fn ticks(dev: &Dev, tag: &str) -> u64 {
    let rest = dev.stdout_after(&format!("{tag} ")).unwrap();
    let from: u64 = rest.split(' ').next().unwrap().parse().unwrap();
    for n in from..=from + 5 {
        let line = format!("{tag} {n} 6");
        (dev.wait_stdout(Mark::default(), &line)).unwrap_or_else(|e| panic!("{e}"));
    }
    from + 5
}

/// The program of `tag` began anew after `mark`: it counts from one. (Not told by how far it has come: that
/// is a matter of time.)
fn begins(dev: &Dev, mark: Mark, tag: &str) {
    (dev.wait_stdout(mark, &format!("{tag} 1 6"))).unwrap_or_else(|e| panic!("{e}"));
}

/// The tasks go on, in the library, while saves swap functions under them: one executor, whose state and thread-local
/// values every version has. A version that restarts takes the library as well, and is what its sources give.
#[test]
fn tasks_go_on_in_the_library_through_saves() {
    let place = Place::linked(TASKS);
    let dev = place.start();
    let mut last = ticks(&dev, "TAG1");
    assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
    for tag in ["TAG2", "TAG3", "TAG4"] {
        let mark = dev.mark();
        place.save(&TASKS.replace("TAG1", tag));
        says(&dev, mark, "velt dev: hot-swapped 1 ");
        let now = ticks(&dev, tag);
        assert!(now > last, "the count goes on: {now} after {last}");
        last = now;
    }
    assert_eq!(count(&dev, "restarted"), 0);
    // (`main` runs already.)
    let mark = dev.mark();
    let main = TASKS.replace("sleep(20)", "sleep(10)");
    place.save(&main.replace("TAG1", "TAG5"));
    says(&dev, mark, "velt dev: restarted (");
    begins(&dev, mark, "TAG5");
    says(&dev, mark, CHECKED);
    let mark = dev.mark();
    place.save(&main.replace("TAG1", "TAG6"));
    says(&dev, mark, "velt dev: hot-swapped 1 ");
    ticks(&dev, "TAG6");
    assert_eq!(count(&dev, UNLIKE), 0, "{}", dev.transcript());
}

/// A save that changes a constant makes what was made of it again, also in a program that reaches its module
/// state through the library's entries: the host has to see there that it has any.
#[test]
fn a_changed_constant_reaches_module_state_through_the_library() {
    let program = "const K = 6;
let w = K;
function more(): void { w += 10; }
setTimeout(more, 1);
let last = 0;
const show = () => {
  if (w !== last) { last = w; console.log(`shows ${w}`); }
};
setInterval(show, 5);
";
    let place = Place::linked(program);
    let dev = place.start();
    let shows = |mark: Mark, n: u32| {
        (dev.wait_stdout(mark, &format!("shows {n}"))).unwrap_or_else(|e| panic!("{e}"));
    };
    shows(Mark::default(), 16);
    assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
    for n in [7, 8] {
        let mark = dev.mark();
        place.save(&program.replace("K = 6", &format!("K = {n}")));
        shows(mark, n);
        says(&dev, mark, "velt dev: made again: w");
    }
    assert_eq!(count(&dev, "restarted"), 0, "{}", dev.transcript());
}

/// Workers with a copy of module state each (`installOnWorkers`): a changed constant restarts the program, which
/// makes what was made of it again for the workers too. It went on with the old values and said that it was
/// swapped. Any other edit is swapped in, and the state stays.
#[test]
fn a_changed_constant_reaches_workers_with_their_own_module_state() {
    let program = |k: u32, by: u32| {
        format!(
            "import {{ installOnWorkers }} from \"velt/task\";
const K = {k};
function make(n: number): {{ n: number; all: number[] }} {{ return {{ n: n * 2, all: [n] }}; }}
const made = make(K);
let rounds = 0;
function seen(): number {{ return made.n + {by}; }}
async function main() {{
  installOnWorkers(() => {{ seen(); }});
  let last = \"\";
  while (true) {{
    rounds++;
    const now = `shows ${{seen()}} ${{await spawn((async () => seen())(), {{ worker: 1 }})}}`;
    if (now !== last) {{ last = now; console.log(`${{now}} ${{rounds > 1 ? \"kept\" : \"started\"}}`); }}
    await sleep(5);
  }}
}}
"
        )
    };
    let place = Place::linked(&program(6, 0));
    for (library, env) in [(1, &[][..]), (0, &[("VELT_PREBUILT_HOOKS", "0")][..])] {
        place.save(&program(6, 0));
        let dev = place.start_with(env);
        let shows = |mark: Mark, line: &str| {
            (dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{env:?}: {e}"));
        };
        shows(Mark::default(), "shows 12 12 started");
        assert_eq!(count(&dev, TAKEN), library, "{}", dev.transcript());
        for (k, by, line) in [
            (6, 1, "shows 13 13 kept"),
            (7, 1, "shows 15 15 started"),
            (7, 2, "shows 16 16 kept"),
        ] {
            let mark = dev.mark();
            place.save(&program(k, by));
            shows(mark, line);
        }
        let why = "restarted (`made` would be made again, and workers have copies of it";
        assert_eq!(count(&dev, why), 1, "{}", dev.transcript());
        assert_eq!(count(&dev, "restarted ("), 1, "{}", dev.transcript());
    }
}

/// A save that brings a closure has the kept check look for what is live anew, with no build to ask: that the
/// executor's functions C calls are the library's is what its first check was told. (Its modules are in
/// this program for the abort signal.)
#[test]
fn a_new_closure_is_checked_warm() {
    let program = "const stop = new AbortController();
async function main() {
  for (let n = 1; !stop.signal.aborted; n++) { console.log(said(n)); await sleep(20); }
}
function said(n: i64): string { return [n].map((k) => `TAG1 ${k} 6`).join(); }
";
    let place = Place::linked(program);
    let dev = place.start();
    ticks(&dev, "TAG1");
    assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
    let more = "[[n].map((k) => `TAG2 ${k} 6`).join()].map((s) => s).join()";
    let mark = dev.mark();
    place.save(&program.replace("[n].map((k) => `TAG1 ${k} 6`).join()", more));
    ticks(&dev, "TAG2");
    dev.wait_outcome(mark);
    assert_eq!(count(&dev, "cold front end"), 0, "{}", dev.transcript());
}

/// The objects of more modules come into the cache after the start, as another build makes them: what the process has
/// of either library stays, and the save is swapped in. No file changed, so nothing is to be made anew.
#[test]
fn objects_that_come_after_the_start_are_for_the_next() {
    // One that is lasting for the thread-local values it shares with the executor, and one that isn't.
    for entry in [
        "entry velt_hook_string_char_code_at ",
        "entry velt_hook_string_repeat ",
    ] {
        let place = Place::new(TASKS);
        let hooks = std::fs::read_dir(place.app.join("cache/warm/hooks")).unwrap();
        let has = |p: &PathBuf| {
            let text = std::fs::read(p).unwrap_or_default();
            String::from_utf8_lossy(&text)
                .lines()
                .any(|l| l.starts_with(entry))
        };
        let object = (hooks.map(|e| e.unwrap().path()).find(has)).expect("the module's object");
        let aside = place.app.join("aside");
        std::fs::rename(&object, &aside).unwrap();
        let first = place.start();
        says(&first, Mark::default(), LINKED);
        says(&first, Mark::default(), REPLACED_LINKED);
        drop(first);
        let dev = place.start();
        let last = ticks(&dev, "TAG1");
        assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
        std::fs::rename(&aside, &object).unwrap();
        let mark = dev.mark();
        // (A class more: the whole program is checked again, which looks for the objects.)
        place.save(&format!(
            "class More {{ n = 1; }}\n{}",
            TASKS.replace("TAG1", "TAG2")
        ));
        says(&dev, mark, "velt dev: hot-swapped ");
        assert!(ticks(&dev, "TAG2") > last, "{}", dev.transcript());
        assert_eq!(count(&dev, TAKEN), 2, "{}", dev.transcript());
        assert_eq!(count(&dev, "restarted"), 0, "{}", dev.transcript());
    }
}

/// A function given away, which a save leaves in use: the program restarts behind, with the version handed over.
const GIVEN: &str = r#"const registry: (() => string)[] = [];
let said = "";
function setup(n: number, m: number): void {
  const own = () => { said = `one ${n}`; return said; };
  registry.push(own);
}
const setups = [setup];
async function main() {
  setups[0](1, 2);
  while (true) {
    console.log("runs " + registry[0]());
    await sleep(10);
  }
}
"#;

/// A process that is handed its version keeps to that version's hook library, though the cache has the objects of
/// more modules by then and a library of them all, as other builds made them meanwhile: the check behind the program
/// builds what was handed over.
#[test]
fn a_version_handed_over_is_checked_with_its_library() {
    let place = Place::new(GIVEN);
    let hooks = std::fs::read_dir(place.app.join("cache/warm/hooks")).unwrap();
    let has = |p: &PathBuf| {
        let text = std::fs::read(p).unwrap_or_default();
        String::from_utf8_lossy(&text)
            .lines()
            .any(|l| l.starts_with("entry velt_hook_string_repeat "))
    };
    let object = (hooks.map(|e| e.unwrap().path()).find(has)).expect("the module's object");
    let aside = place.app.join("aside");
    // The library of all modules, and the one without this module.
    for without in [false, true] {
        if without {
            std::fs::rename(&object, &aside).unwrap();
        }
        let first = place.start();
        says(&first, Mark::default(), REPLACED_LINKED);
    }
    let dev = place.start();
    (dev.wait_stdout(Mark::default(), "runs one 1")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(count(&dev, "are compiled in"), 0, "{}", dev.transcript());
    let mark = dev.mark();
    place.save(&GIVEN.replace("`one ${n}`", "`two ${n} ${m}`"));
    says(&dev, mark, "velt dev: hot-swapped ");
    // (The restart is made ready when the old function has been in use for a second.)
    std::fs::rename(&aside, &object).unwrap();
    says(&dev, mark, "velt dev: restarted (");
    says(&dev, mark, CHECKED);
    assert_eq!(count(&dev, UNLIKE), 0, "{}", dev.transcript());
}

/// The library is there only after the process began: its modules stay compiled in, also in what a restart hands
/// over, and no save restarts the program for it.
#[test]
fn a_process_that_began_without_it_goes_without() {
    let place = Place::new(TASKS);
    let dev = place.start();
    says(&dev, Mark::default(), LINKED);
    let last = ticks(&dev, "TAG1");
    let mark = dev.mark();
    // (A function more: a check of the whole program, which asks for the hooks.)
    let more = format!("{TASKS}function more(): i64 {{ return 1; }}\n");
    place.save(&more.replace("TAG1 ${n}", "TAG2 ${n * more()}"));
    says(&dev, mark, "velt dev: hot-swapped");
    assert!(ticks(&dev, "TAG2") > last);
    let mark = dev.mark();
    place.save(
        &TASKS
            .replace("sleep(20)", "sleep(10)")
            .replace("TAG1", "TAG3"),
    );
    says(&dev, mark, "velt dev: restarted (");
    ticks(&dev, "TAG3");
    says(&dev, mark, CHECKED);
    assert_eq!(count(&dev, TAKEN), 0, "{}", dev.transcript());
    // The next one has it.
    drop(dev);
    let dev = place.start();
    ticks(&dev, "TAG3");
    assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
}

/// A link that fails is tried once more: the next start or save has that library, and `velt dev` isn't without
/// it for as long as it runs.
#[cfg(unix)]
#[test]
fn a_link_that_fails_is_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new(TASKS);
    let linker = place.app.join("fails-once");
    let failed = place.app.join("failed");
    // (Of all runs one makes the directory.)
    let script = format!(
        "#!/bin/sh\nmkdir '{}' 2>/dev/null && exit 1\nexec cc \"$@\"\n",
        failed.display()
    );
    std::fs::write(&linker, script).unwrap();
    std::fs::set_permissions(&linker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let dev = place.start_with(&[("VELT_LINKER", linker.to_str().unwrap())]);
    let again = ": it is linked once more";
    says(&dev, Mark::default(), again);
    // Of either library: both are there then.
    says(&dev, Mark::default(), LINKED);
    says(&dev, Mark::default(), "hook library is linked and open");
    assert_eq!(count(&dev, again), 1, "{}", dev.transcript());
    assert_eq!(count(&dev, "its link failed"), 1, "{}", dev.transcript());
}

/// A version that goes without the library, as it wasn't there when its process began, is not the next start's, nor is
/// one that process hands over. One that has it is kept, and the start that runs it has it too: its tasks go on
/// through a save.
#[test]
fn the_version_that_is_kept_has_the_library() {
    let place = Place::new(TASKS);
    let soon = [("VELT_DEV_KEEP", "100")];
    let dev = place.start_with(&soon);
    says(
        &dev,
        Mark::default(),
        "velt dev: this version is not kept: ",
    );
    says(&dev, Mark::default(), LINKED);
    // (`main` runs already.)
    let mark = dev.mark();
    let main = TASKS.replace("sleep(20)", "sleep(10)");
    place.save(&main);
    says(&dev, mark, "velt dev: restarted (");
    let why = "this version is not kept: the next start has std's lasting modules";
    says(&dev, mark, why);
    assert_eq!(count(&dev, TAKEN), 0, "{}", dev.transcript());
    drop(dev);
    let dev = place.start_with(&soon);
    says(&dev, Mark::default(), "velt dev: kept this version");
    assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
    drop(dev);
    let dev = place.start_with(&soon);
    says(&dev, Mark::default(), "velt dev: runs the version kept");
    let last = ticks(&dev, "TAG1");
    says(&dev, Mark::default(), CHECKED);
    let mark = dev.mark();
    place.save(&main.replace("TAG1", "TAG2"));
    assert!(ticks(&dev, "TAG2") > last, "{}", dev.transcript());
    dev.wait_outcome(mark);
    for no in ["restarted", UNLIKE] {
        assert_eq!(count(&dev, no), 0, "{}", dev.transcript());
    }
}

/// An edit of a lasting module of std is another library, which the running program's state isn't in: it restarts,
/// and says why.
#[test]
fn an_edit_of_a_lasting_module_restarts() {
    let place = Place::linked(TASKS);
    let dev = place.start();
    ticks(&dev, "TAG1");
    assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
    let writer = place.std.join("lang/hooks/out_native.velt");
    let text = std::fs::read_to_string(&writer).unwrap();
    let mark = dev.mark();
    std::fs::write(&writer, format!("{text}// edited\n")).unwrap();
    says(
        &dev,
        mark,
        "velt dev: restarted (a file of std's lasting modules changed)",
    );
    begins(&dev, mark, "TAG1");
    assert_eq!(count(&dev, UNLIKE), 0, "{}", dev.transcript());
}

/// So does a save that overtakes the build of that edit, though it is checked warm from what the build kept. A
/// build that failed leaves nothing of the kind.
#[test]
fn a_save_that_overtakes_such_an_edit_restarts_for_it() {
    let place = Place::linked(TASKS);
    let dev = place.start();
    let last = ticks(&dev, "TAG1");
    assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
    let writer = place.std.join("lang/hooks/out_native.velt");
    let text = std::fs::read_to_string(&writer).unwrap();
    let mark = dev.mark();
    std::fs::write(&writer, format!("{text}function (\n")).unwrap();
    says(&dev, mark, "error: ");
    std::fs::write(&writer, &text).unwrap();
    place.save(&TASKS.replace("TAG1", "TAG2"));
    assert!(ticks(&dev, "TAG2") > last, "{}", dev.transcript());
    dev.wait_outcome(mark);
    assert_eq!(count(&dev, "restarted"), 0, "{}", dev.transcript());
    let mark = dev.mark();
    std::fs::write(&writer, format!("{text}// edited\n")).unwrap();
    // timing: the second save comes while the first is built, which takes a second.
    std::thread::sleep(Duration::from_millis(50));
    place.save(&TASKS.replace("TAG1", "TAG3"));
    begins(&dev, mark, "TAG3");
    says(&dev, mark, "velt dev: restarted (");
    let said = dev.stderr_since(mark);
    let restarts: Vec<_> = said.iter().filter(|l| l.contains("restarted")).collect();
    let why = "restarted (a file of std's lasting modules changed)";
    assert!(
        restarts.len() == 1 && restarts[0].contains(why),
        "{restarts:?}: {}",
        dev.transcript()
    );
}

/// The writer is in the library: what was printed last is written out, by an `exit` in a task, by a panic (which
/// says where) and at the end of `main`.
#[test]
fn a_program_ends_as_without_it() {
    let ends = |end: &str| {
        format!("async function late(): Promise<void> {{ await sleep(5); {end} }}\nasync function main() {{\n  for (let i = 0; i < 300; i++) console.log(`line ${{i}}`);\n  await spawn(late());\n  console.log(\"after\");\n}}\n")
    };
    // (The first one goes on: a library opens in the process that had it linked, which ends with its program.)
    let place = Place::linked(&ends("await sleep(600_000);"));
    for (end, code, last) in [
        ("", 0, "after"),
        ("console.log(\"exits\"); process.exit(3);", 3, "exits"),
        (
            "console.log(\"throws\"); throw new Error(\"no\");",
            1,
            "throws",
        ),
    ] {
        place.save(&ends(end));
        let dev = place.start();
        says(
            &dev,
            Mark::default(),
            &format!("program exited with code {code}"),
        );
        let out = dev.stdout_since(Mark::default());
        assert_eq!(out.len(), 301, "{end}: {}", dev.transcript());
        assert_eq!(out.last().map(String::as_str), Some(last), "{end}");
        assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
    }
}

/// An interrupt ends the program and `velt dev` with it. One that joins the stop hears SIGTERM first, by the
/// library's handler, and ends its work.
#[cfg(unix)]
#[test]
fn an_interrupt_ends_it() {
    let joins = r#"import { drained, joinStop } from "velt/dev";
async function main() {
  const stop = joinStop();
  console.log("ready");
  if (stop !== null) { await stop.whenAborted(); }
  console.log("stopping");
  drained();
}
"#;
    let place = Place::linked(TASKS);
    for (main, ready, signal) in [
        (TASKS, "TAG1 5 6", libc::SIGINT),
        (joins, "ready", libc::SIGTERM),
    ] {
        place.save(main);
        let mut dev = place.start();
        dev.wait_stdout(Mark::default(), ready)
            .unwrap_or_else(|e| panic!("{e}"));
        dev.signal(signal);
        let ended = dev.wait_exit(Duration::from_secs(30));
        assert_eq!(ended, Some(128 + signal), "{}", dev.transcript());
        assert_eq!(count(&dev, TAKEN), 1, "{}", dev.transcript());
        if main == joins {
            let out = dev.stdout_since(Mark::default());
            assert_eq!(out, ["ready", "stopping"], "{}", dev.transcript());
        }
    }
}
