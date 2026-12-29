//! Programs of several threads (`--target wasm32-unknown-unknown-threads`) in a real browser: what
//! node can't stand in for in tests/wasm_threads.rs. The page's headers decide whether memory is
//! shared, worker 0 goes back to an event loop that draws, and the glue's workers are Web Workers.
//!
//! `VELT_BROWSER` names the browser (tests/wasm_threads_browser/serve.mjs):
//! `VELT_BROWSER=$(scripts/fetch-chrome.sh ~/.velt) cargo test -p veltc --test wasm_goldens
//! threads_in_a_browser`. It is no part of a Velt toolchain. Without it the test says what is
//! missing, as for every tool, but CI's shard on Linux, which is there to run it, fails.

use std::fmt::Write;
use std::path::PathBuf;

use crate::threads_module::{module_with, std_with};
use crate::wasm_tools::{self, for_node, missing_tool, prebuilt};
use crate::{no_window, work_dir};

/// The runs of one browser, and what serve.mjs prints of them.
#[derive(Default)]
struct Runs {
    asked: String,
    want: String,
    built: Vec<PathBuf>,
    /// The std the next programs are built with, if not the repository's.
    std: Option<PathBuf>,
}

impl Runs {
    /// The program `name`, built both ways and run `times` over on each number of `workers`, comes
    /// to its `end` and has printed `want(workers)`. The program is told `asked`.
    fn add(
        &mut self,
        name: &str,
        (page, workers): (&str, &[usize]),
        times: usize,
        (asked, end): (u32, &str),
        want: impl Fn(usize) -> String,
    ) {
        for flags in [&[][..], &["--release"]] {
            let module = module_with(name, flags, self.std.as_deref());
            let module = module.expect("the tools were found");
            for &n in workers {
                for _ in 0..times {
                    let path = for_node(&module);
                    let path = path.display();
                    writeln!(self.asked, "{path}\t{n}\t{page}\t{asked}").expect("a string");
                    let isolated = page != "plain";
                    let want = want(n);
                    write!(
                        self.want,
                        "{name} on {n} workers, {page}, isolated {isolated}: {end}\n{want}"
                    )
                    .expect("a string");
                }
            }
            self.built.push(module);
        }
    }
}

#[test]
fn programs_of_several_threads_run_in_a_browser() {
    if wasm_tools::missing_tools("wasm32-unknown-unknown", "node").is_some() {
        return;
    }
    if std::env::var_os("VELT_BROWSER").is_none_or(|b| b.is_empty()) {
        assert!(
            !(prebuilt() && cfg!(target_os = "linux")),
            "VELT_BROWSER is not set: this CI job needs .github/actions/chrome"
        );
        missing_tool::missing_tool("a browser (VELT_BROWSER, see scripts/fetch-chrome.sh)");
        return;
    }
    let mut runs = Runs::default();
    let ran_on = |n: usize| {
        let on: Vec<String> = (0..n).map(|i| i.to_string()).collect();
        format!("{n} workers, ran on {}, total true\n", on.join(","))
    };
    let all = ("shared", &[1, 2, 4, 8][..]);
    runs.add("atomic", all, 2, (0, "exit 0"), ran_on);
    runs.add("races", all, 2, (0, "exit 0"), |_| {
        "true true true true\n".into()
    });
    runs.add("frees", all, 2, (0, "exit 0"), |_| "true\n".into());
    let some = ("shared", &[1, 4][..]);
    runs.add("host_stays", some, 1, (0, "exit 0"), |_| {
        "500 200 0\n".into()
    });
    // The loop of yields alone, then beside a worker's drawing and other workers' work.
    runs.add("host_spin", some, 1, (0, "exit 0"), |_| {
        "1050 true true\n".into()
    });
    let others = ("shared", &[2, 4, 8][..]);
    runs.add("pictures", others, 1, (0, "exit 0"), |_| {
        "computed true drawn true\nin a loop of yields 5\n".into()
    });
    // A stack that is out, of worker 0 and of another: the program ends there (page.mjs).
    for worker in [100, 103] {
        let end = "the stack ran out";
        runs.add("stacks", ("shared", &[4]), 1, (worker, end), |_| {
            "true written\n".into()
        });
    }
    // Where threads can't be, the same module runs on one, and the console says why.
    let alone = |why: &str| {
        let ran = ran_on(1);
        format!("console: velt: the program runs on one thread: {why}\n{ran}")
    };
    runs.add("atomic", ("plain", &[4]), 1, (0, "exit 0"), |_| {
        alone(
            "the page is not cross-origin isolated (Cross-Origin-Opener-Policy: same-origin, \
             Cross-Origin-Embedder-Policy: require-corp)",
        )
    });
    runs.add("atomic", ("no-wait", &[4]), 1, (0, "exit 0"), |_| {
        alone("this browser has no Atomics.waitAsync")
    });
    // Memory one thread adds and another uses at once.
    runs.std = Some(std_with("grow_probe", "adds, uses"));
    runs.add("grows", ("shared", &[2]), 3, (0, "exit 0"), |_| {
        "300 300\n300 300\n".into()
    });

    let root = wasm_tools::root();
    let list = work_dir::work_dir(&root, "wasm-threads")
        .join(format!("browser-runs-{}", std::process::id()));
    std::fs::write(&list, &runs.asked).expect("the list of runs");
    let serve = root.join("crates/veltc/tests/wasm_threads_browser/serve.mjs");
    let out = no_window::command("node")
        .arg(for_node(&serve))
        .arg(for_node(&list))
        .output()
        .expect("run node");
    // What the pictures' runs measured, for a reader: shared machines are too uneven for a limit.
    eprint!("{}", String::from_utf8_lossy(&out.stderr));
    let said = String::from_utf8_lossy(&out.stdout);
    // The first line that differs, with the run it belongs to: all of them are some hundred lines.
    let (mut got, mut want) = (said.lines(), runs.want.lines());
    let mut run = "";
    loop {
        let (got, want) = (got.next(), want.next());
        if want.is_some_and(|l| l.contains(" workers, ")) {
            run = want.unwrap_or_default();
        }
        let rest = || said.lines().rev().take(8).collect::<Vec<_>>();
        assert_eq!(
            got,
            want,
            "in the run {run:?}; the last lines, backwards: {:#?}",
            rest()
        );
        if want.is_none() {
            break;
        }
    }
    assert!(out.status.success(), "{:?}", out.status);
    let _ = std::fs::remove_file(list);
    let _ = runs.std.map(std::fs::remove_dir_all);
    for module in runs.built {
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
}
