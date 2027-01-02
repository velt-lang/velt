//! WebAssembly programs on several threads (`--target wasm32-unknown-unknown-threads`,
//! docs/internals/design/wasm-threads.md) under node, whose worker threads stand in for a browser's
//! Web Workers: each program of tests/wasm_threads/ built once and run on 1, 2, 4 and 8 workers.
//! The programs check their own totals, which hold for any order of the threads, and the ones that
//! must run at once start their tasks at a common line.
//!
//! Needs what the browser goldens need (tests/wasm_goldens.rs).

mod no_window;
mod threads_module;
mod wasm_tools;
mod work_dir;

use std::path::Path;
use std::process::Output;
use std::time::{Duration, Instant};

use threads_module::{module_with, std_with};

/// A program of tests/wasm_threads/ with the repository's std (`module_with`).
fn module(name: &str, flags: &[&str]) -> Option<std::path::PathBuf> {
    module_with(name, flags, None)
}

/// One run of `module` on `workers` workers by `script`, a file beside it; a program that waits for ever is stopped and fails.
fn run(module: &Path, script: &str, workers: usize) -> Output {
    run_with(module, script, workers, &[])
}

/// [`run`], with more environment variables.
fn run_with(module: &Path, script: &str, workers: usize, vars: &[(&str, &str)]) -> Output {
    let mut child = no_window::command("node")
        .arg(wasm_tools::for_node(&module.with_file_name(script)))
        .arg(wasm_tools::for_node(module))
        .env("VELT_THREADS", workers.to_string())
        .envs(vars.iter().copied())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run node");
    let start = Instant::now();
    while child.try_wait().expect("node").is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let out = child.wait_with_output().expect("node");
            panic!("{module:?} on {workers} workers still ran after a minute: {out:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    child.wait_with_output().expect("node")
}

/// `name` prints `want(workers)` and exits with `code` on each number of workers, `times` over: a
/// fault of the order of threads shows in some runs only.
fn check(name: &str, workers: &[usize], times: usize, code: i32, want: impl Fn(usize) -> String) {
    check_by("velt_threads.mjs", name, workers, times, code, want);
}

/// [`check`], run by `script`: the glue itself, or a page's script of tests/wasm_threads/.
fn check_by(
    script: &str,
    name: &str,
    workers: &[usize],
    times: usize,
    code: i32,
    want: impl Fn(usize) -> String,
) {
    for flags in [&[][..], &["--release"]] {
        let Some(module) = module(name, flags) else {
            return;
        };
        for &n in workers {
            for _ in 0..times {
                let out = run(&module, script, n);
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                assert_eq!(text, want(n), "{name} {flags:?} on {n} workers");
                assert_eq!(
                    out.status.code(),
                    Some(code),
                    "{name} {flags:?} on {n} workers"
                );
            }
        }
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
}

#[test]
fn additions_from_every_worker_add_up() {
    check("atomic", &[1, 2, 4, 8], 10, 0, |n| {
        let on: Vec<String> = (0..n).map(|i| i.to_string()).collect();
        format!("{n} workers, ran on {}, total true\n", on.join(","))
    });
}

/// A `Mutex`, channels between workers and what they carry, at once. Worker 0 sleeps in its host's
/// event loop between them: a wake that the monitor's look at its reactor took left it there, in
/// one run of four.
#[test]
fn a_mutex_and_channels_lose_nothing() {
    check("races", &[1, 2], 5, 0, |_| "true true true true\n".into());
    check("races", &[8], 25, 0, |_| "true true true true\n".into());
}

/// Values made on one worker and freed on another, while the memory grows: an engine tells a thread
/// late of memory another one added, which stopped about one run in five on 8 workers in a copy.
#[test]
fn values_are_freed_on_other_workers_while_memory_grows() {
    check("frees", &[1, 2, 8], 25, 0, |_| "true\n".into());
}

/// Another worker's lines after `velt_main` returned to its host, long before the program ends: the
/// flush at its end shut the others out of stdout.
#[test]
fn every_worker_prints_to_the_end() {
    check("prints", &[1, 4], 5, 0, |_| {
        (0..20).map(|k| format!("line {k}\n")).collect()
    });
}

#[test]
fn sleeps_and_timers_on_every_worker() {
    check("timers", &[4], 3, 0, |_| "11 22 30 true\ntimer\n".into());
}

/// A panic and `process.exit` on another worker end the program, with worker 0 asleep or busy.
#[test]
fn an_end_on_another_worker_is_the_programs() {
    check("panic", &[2, 4], 3, 101, |_| {
        "on worker 1\npanic: index out of bounds: the len is 2 but the index is 2 at panic.velt:5:15\n".into()
    });
    check("exit", &[2, 4], 3, 7, |_| "leaving\n".into());
}

/// `main` and a task that waits for a host's promise stay where the promise is.
#[test]
fn a_hosts_promise_keeps_its_task_on_worker_0() {
    check_by("drive.mjs", "host_stays", &[1, 4], 10, 0, |_| {
        "500 200 0\n".into()
    });
    // Woken many at once, so that idle workers take from worker 0's queue.
    check_by("drive.mjs", "host_moves", &[4], 10, 0, |_| {
        "0 320 true\n".into()
    });
}

/// Worker 0 goes back to its host while tasks of its own are always ready.
#[test]
fn a_loop_of_yields_lets_the_hosts_promises_settle() {
    check_by("drive.mjs", "host_spin", &[1, 2, 4], 3, 0, |_| {
        "1050 true true\n".into()
    });
    // One task, which its worker takes on again with nothing else queued.
    check_by("drive.mjs", "host_alone", &[1, 2, 4], 3, 0, |_| {
        "5 true\n".into()
    });
}

/// A thread the stall monitor adds never says it is worker 0: a task that asked before it called the
/// host was told so, and stopped the program (one run of six on a busy machine).
#[test]
fn a_spare_thread_is_not_worker_0() {
    check("spares", &[2, 4], 10, 0, |_| "20 0\n".into());
}

/// Another worker awaits a host's promise, or drops it: worker 0 waits for it all the same.
#[test]
fn a_hosts_promise_is_awaited_from_another_worker() {
    check_by("drive.mjs", "host_away", &[2, 4], 10, 0, |_| {
        "100 600 200 100 100 850 100 600\n".into()
    });
}

/// A start that fails, an error of the page's `write` and a wrong number of workers reject, and leave
/// no worker behind: node would not end.
#[test]
fn a_run_that_fails_leaves_no_worker() {
    check_by("ends.mjs", "prints", &[1, 4], 3, 0, |_| {
        let wrong = ["0", "-1", "1.5", "NaN", "Infinity", "1000000000"].map(|n| {
            format!(
                "workers {n}: RangeError velt: workers is {n}, not a whole number from 1 to 256\n"
            )
        });
        let fields = ["fields:", "fields inside:"].map(|what| {
            format!(
                "{what} true Refused the page's rule true {{\"code\":7,\"at\":{{\"line\":[1,2]}}}} true false\n \
                 cause: true the page's limit {{\"most\":3}}\n"
            )
        });
        let fields = fields.concat();
        format!(
            "no reason: Error velt: the program could not start: its host was rejected without a \
             reason\na reason: RangeError the page\n\
             not to be sent: Error velt: the program could not start: () => 1\n\
             no text: Error velt: the program could not start: a value that has no text was thrown\n\
             {fields}many: true AggregateError 0\n errors: true no 1 {{\"n\":1}}, true no 2 {{\"n\":2}}, false velt: () => 1 {{}}\n\
             not to be sent inside: Error velt: () => 1\n\
             exit 1: Error velt: a worker ended, with exit code 1, before the program did\n\
             exit 0: Error velt: a worker ended, with exit code 0, before the program did\n\
             transfer: DataCloneError \nmodule: TypeError \nwrite: RangeError the page's own\n\
             writes heard: 1\n{}whole: 0\n",
            wrong.concat()
        )
    });
}

/// Whoever hears the end may call `process.exit`, which node (22.24 on Windows) took badly while it still
/// stopped the workers: one run in some thousands ended with node's own fault and code. Of a program
/// that ends well and of one that never starts, no worker runs then.
#[test]
fn no_worker_runs_when_the_end_is_told() {
    check_by("stops.mjs", "prints", &[2, 8], 5, 0, |_| {
        "ended with 0: true 0\nno host: 0\n".into()
    });
}

/// A worker may be stopped while it still loads. Where a module it had loaded waits at its top (an
/// `await`), node (22.24) then died now and then with a fault of its own, after the program had
/// printed all it should. A run rarely stops one at that moment, so what is asked is that none waits.
#[test]
fn a_worker_loads_without_waiting() {
    check_by("loads.mjs", "prints", &[1], 1, 0, |_| {
        "velt_web.mjs function\nvelt_threads.mjs function\n".into()
    });
}

/// A program that waits for what can't come any more says so, with an exit code of its own; where another
/// module runs it, how node ends is that module's to say.
#[test]
fn a_run_that_nothing_settles_is_told() {
    if let Some(missing) = wasm_tools::missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the run that waits");
        return;
    }
    let root = wasm_tools::root();
    let dir =
        work_dir::work_dir(&root, "wasm-threads").join(format!("waits-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("work dir");
    for file in ["velt_web.mjs", "velt_threads.mjs"] {
        std::fs::copy(root.join("crates/veltc/js").join(file), dir.join(file)).expect("the glue");
    }
    let scripts = root.join("crates/veltc/tests/wasm_threads");
    std::fs::copy(scripts.join("waits.mjs"), dir.join("waits.mjs")).expect("the script");
    // `velt_start` hands its root to the host's turns, asks for none and returns.
    let module = dir.join("waits.wasm");
    let bytes = b"\0asm\x01\0\0\0\0\x21\x09velt.hostvelt:turns\thosted\t\tvoid\
        \x01\x08\x02\x60\0\0\x60\0\x01\x7f\x02\x15\x01\x0avelt:turns\x06hosted\0\0\
        \x03\x02\x01\x01\x07\x0e\x01\x0avelt_start\0\x01\x0a\x08\x01\x06\0\x10\0\x41\0\x0b";
    std::fs::write(&module, bytes).expect("the module");
    let told = "velt: the program ended while it still waited for something\n";
    for (script, code, said) in [("velt_web.mjs", 13, told), ("waits.mjs", 0, "")] {
        let out = run(&module, script, 1);
        assert_eq!(out.status.code(), Some(code), "{script}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stderr), said, "{script}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread uses an address in memory that another one added a moment ago, with each kind of
/// operation an engine stops where the thread has not heard of the growth: V8 stopped nearly every
/// such run, and one in some hundred of the programs above.
#[test]
fn a_thread_knows_the_memory_another_one_added() {
    if let Some(missing) = wasm_tools::missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the memory's growth");
        return;
    }
    let std = std_with("grow_probe", "adds, uses");
    for flags in [&[][..], &["--release"]] {
        let Some(module) = module_with("grows", flags, Some(&std)) else {
            return;
        };
        for _ in 0..3 {
            let out = run(&module, "velt_threads.mjs", 2);
            let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
            assert_eq!(said, "300 300\n300 300\n", "{flags:?}");
        }
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
    let _ = std::fs::remove_dir_all(std);
}

/// The heap's checks, which a program of a debug-built `velt` has: what they say of each wrong use, and
/// the count of blocks. The program is built with a copy of std that has the wrong uses in it.
#[cfg(debug_assertions)]
#[test]
fn the_heap_finds_a_wrong_use_of_a_block() {
    if let Some(missing) = wasm_tools::missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the heap's checks");
        return;
    }
    let std = std_with("heap_probe", "keep, likeness, misuse, offer, together");
    for flags in [&[][..], &["--release"]] {
        let Some(module) = module_with("heap_checks", flags, Some(&std)) else {
            return;
        };
        // ASKED: the blocks kept, whether the block has pages of its own, the use.
        for (asked, code, want) in [
            ("0", 0, "went on\nrc stats: blocks=N/N\n"),
            ("1", 134, "velt heap: a block was given back twice ("),
            ("11", 134, "velt heap: a block was given back twice ("),
            (
                "2",
                134,
                "velt heap: a block was written to after it was given back (",
            ),
            (
                "12",
                134,
                "velt heap: memory was written to after it was given back (",
            ),
            (
                "3",
                134,
                "velt heap: an address no block starts at was given back (",
            ),
            (
                "13",
                134,
                "velt heap: an address no block starts at was given back (",
            ),
            (
                "4",
                134,
                "velt heap: a block was written to after it was given back (",
            ),
            (
                "14",
                134,
                "velt heap: memory was written to after it was given back (",
            ),
            ("5", 0, "went on\nrc stats: blocks=N/N\n"),
            ("6", 134, "velt heap: a block was given back twice ("),
            ("700", 0, "went on\nrc stats: blocks=N+7/N\n"),
        ] {
            let vars = [("ASKED", asked), ("VELT_RC_STATS", "1")];
            let out = run_with(&module, "drive.mjs", 2, &vars);
            let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
            assert_eq!(out.status.code(), Some(code), "{asked} {flags:?}: {said}");
            // The count itself is the program's; what was kept is over what came back.
            let said = match said
                .trim_end()
                .rsplit_once("blocks=")
                .and_then(|(a, n)| Some((a, n.split_once('/')?)))
            {
                Some((a, (made, back))) => {
                    let [made, back] = [made, back].map(|n| n.parse::<i64>().expect("a count"));
                    match made - back {
                        0 => format!("{a}blocks=N/N\n"),
                        kept => format!("{a}blocks=N+{kept}/N\n"),
                    }
                }
                None => said.into_owned(),
            };
            assert!(said.starts_with(want), "{asked} {flags:?}: {said}");
        }
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
    let _ = std::fs::remove_dir_all(std);
}

/// A worker whose stack is out ends the program, before it writes into the memory below.
#[test]
fn a_stack_that_is_out_ends_the_program() {
    for flags in [&[][..], &["--release"]] {
        let Some(module) = module("stacks", flags) else {
            return;
        };
        // 200 runs worker 0 through a timer that is already due.
        for worker in ["0", "1", "3", "200"] {
            let out = run_with(
                &module,
                "drive.mjs",
                4,
                &[("ASKED", worker), ("ONE_STREAM", "1")],
            );
            let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                said,
                "true written\nwasm trap: the stack ran out: calls too deep, or locals too large\n",
                "worker {worker} {flags:?}"
            );
            assert_eq!(out.status.code(), Some(134), "worker {worker} {flags:?}");
        }
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
}

/// The same trap in a program without workers: even an unfinished line precedes the report.
#[test]
fn a_trap_writes_what_stdout_holds() {
    for (name, prefix) in [("partial", "partial"), ("bytes", "hi"), ("silent", "")] {
        let Some(module) = threads_module::build(name, &[], None, "wasm32-unknown-unknown") else {
            return;
        };
        let prints = if prefix.is_empty() { "no" } else { "yes" };
        let out = run_with(&module, "partial.mjs", 1, &[("PRINTS", prints)]);
        let (code, said) = if prefix.is_empty() {
            (0, String::new())
        } else {
            (134, format!("{prefix}wasm trap: ended\n"))
        };
        assert_eq!(out.status.code(), Some(code), "{name}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), said, "{name}");
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
}

/// The linker writes the name of its output into the module, and that was a temporary file with the number of
/// the process in it: two builds of one program were never the same bytes (#8171).
#[test]
fn every_build_gives_the_same_bytes() {
    for target in ["wasm32-unknown-unknown", "wasm32-unknown-unknown-threads"] {
        for flags in [&[][..], &["--release"]] {
            let Some(module) = threads_module::build("tails", flags, None, target) else {
                return;
            };
            let first = std::fs::read(&module).expect("the module");
            let dir = module.parent().expect("a directory");
            // Again in the same place, which a debug build knows, and linked again.
            std::fs::remove_file(&module).expect("the module");
            let again = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .current_dir(dir)
                .args(["build", "--target", target])
                .args(flags)
                .args(["tails.velt", "-o"])
                .arg(&module)
                .output()
                .expect("run velt");
            assert!(again.status.success(), "{again:?}");
            let second = std::fs::read(&module).expect("the module");
            assert!(first == second, "{target} {flags:?}: other bytes");
            let left = (std::fs::read_dir(dir).expect("its directory").flatten())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .find(|n| n.contains(".link-") && !n.ends_with(".link-stamp"));
            assert_eq!(left, None, "left by {target} {flags:?}");
            let _ = std::fs::remove_dir_all(dir);
            let named = |name: &[u8]| first.windows(name.len()).any(|w| w == name);
            // A release module keeps no names.
            let debug = flags.is_empty();
            assert_eq!(named(b"tails.wasm"), debug, "{target} {flags:?}: its name");
        }
    }
}

/// Both streams can have text left when main returns or process.exit ends the program.
#[test]
fn the_console_finishes_both_streams() {
    let Some(module) = threads_module::build("tails", &[], None, "wasm32-unknown-unknown") else {
        return;
    };
    let out = run(&module, "tails.mjs", 1);
    assert!(out.status.success(), "{out:?}");
    let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
}

/// std's own deep walks stop before a worker's stack is out, for which it has to know where that is.
#[test]
fn std_knows_the_end_of_each_workers_stack() {
    if let Some(missing) = wasm_tools::missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the ends of stacks");
        return;
    }
    let std = std_with("stack_probe", "stackEnds");
    for flags in [&[][..], &["--release"]] {
        let Some(module) = module_with("stack_ends", flags, Some(&std)) else {
            return;
        };
        let out = run(&module, "velt_threads.mjs", 4);
        let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert_eq!(said, "true true true true\n", "{flags:?}");
        assert!(out.status.success(), "{flags:?}: {:?}", out.status);
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
    let _ = std::fs::remove_dir_all(std);
}

/// The glue calls back into the program from a host function (a string's bytes), on what is left of
/// the caller's stack: its end holds for that call too.
#[test]
fn a_call_back_from_the_host_stops_at_the_same_end() {
    check("stack_calls_back", &[2], 3, 134, |_| {
        "true 51\nwasm trap: the stack ran out: calls too deep, or locals too large\n".into()
    });
}

#[test]
fn a_host_function_off_worker_0_stops_the_program() {
    check_by("drive.mjs", "off_zero", &[2, 4], 3, 101, |_| {
        "panic: host function page.later is called off worker 0, which alone may call the host's \
         functions: give its task to worker 0, spawn(task, { worker: 0 })\n"
            .into()
    });
}

const ERROR_WORKERS: usize = 4;

/// Every line tests/wasm_threads/error_lines.velt writes, sorted: the order is the threads' own.
fn error_lines() -> Vec<String> {
    let mut out = vec![];
    for w in 0..ERROR_WORKERS {
        let even = w % 2 == 0;
        for k in 0..200 {
            out.extend([
                format!("worker {w}"),
                format!("worker {w} {k} {even}"),
                format!("worker {w} of {ERROR_WORKERS}"),
                if even {
                    format!("worker {w}")
                } else {
                    "undefined".into()
                },
                even.to_string(),
                format!("{k}.5"),
                k.to_string(),
                (9_000_000_000_000_000_000 - w as u64).to_string(),
                "no values 7".into(),
            ]);
        }
    }
    out.sort();
    out
}

fn check_error_lines(run: &mut std::process::Command) {
    let out: Output =
        (run.env("VELT_THREADS", ERROR_WORKERS.to_string()).output()).expect("run it");
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{:?}: {text}", out.status);
    let mut found: Vec<&str> = text.lines().collect();
    found.sort_unstable();
    let want = error_lines();
    let wrong: Vec<&&str> = (found.iter())
        .filter(|l| want.binary_search_by(|w| w.as_str().cmp(l)).is_err())
        .take(5)
        .collect();
    assert!(wrong.is_empty(), "no line of the program: {wrong:?}");
    assert!(found == want, "{} lines of {}", found.len(), want.len());
}

/// A line of `console.error` or `console.warn` comes out whole where several threads write to stderr
/// at once, as in Node, whose worker threads hand theirs to the main thread line by line: stderr has
/// no buffer, so the line has to be one write. Written piece by piece, most lines of this program
/// had another thread's text in them.
#[test]
fn a_line_to_stderr_is_whole() {
    let Some(module) = module("error_lines", &[]) else {
        return;
    };
    let glue = module.with_file_name("velt_threads.mjs");
    check_error_lines(
        no_window::command("node")
            .arg(wasm_tools::for_node(&glue))
            .arg(wasm_tools::for_node(&module)),
    );
    let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
}

/// The same program natively, whose lines broke the same way.
#[test]
fn a_line_to_stderr_is_whole_natively() {
    let dir = work_dir::work_dir(&wasm_tools::root(), "stderr-lines");
    std::fs::create_dir_all(&dir).expect("work dir");
    let program = dir.join(format!("error_lines{}", std::env::consts::EXE_SUFFIX));
    let source = wasm_tools::root().join("crates/veltc/tests/wasm_threads/error_lines.velt");
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(source)
        .arg("-o")
        .arg(&program)
        .output()
        .expect("run velt");
    let said = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{said}");
    check_error_lines(&mut no_window::command(&program));
}
