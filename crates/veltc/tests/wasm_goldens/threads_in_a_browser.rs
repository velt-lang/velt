//! Programs of several threads (`--target wasm32-unknown-unknown-threads`) in a real browser: what
//! node can't stand in for in tests/wasm_threads.rs. The page's headers decide whether memory is
//! shared, worker 0 goes back to an event loop that draws, and the glue's workers are Web Workers.
//!
//! `VELT_BROWSER` names the browser (tests/wasm_threads_browser/serve.mjs):
//! `VELT_BROWSER=$(scripts/fetch-chrome.sh ~/.velt) cargo test -p veltc --test wasm_goldens
//! threads_in_a_browser`. It is no part of a Velt toolchain. Without it the test says what is
//! missing, as for every tool, but CI's shard on Linux, which is there to run it, fails.
//!
//! For a browser no script starts, `VELT_BROWSER_PAGE=<a new directory>` writes the same runs there
//! in place of running them: `node <the directory>/serve.mjs`, on any machine with that browser, says
//! which address to open, and the page how it went.

use std::path::{Path, PathBuf};

use crate::threads_module::{module_with, std_with};
use crate::wasm_tools::{self, for_node, missing_tool, prebuilt};
use crate::{no_window, work_dir};

/// The runs of one browser, a line each as serve.mjs reads them.
#[derive(Default)]
struct Runs {
    lines: String,
    /// The modules, by their numbers in the lines: each program's debug build, then its release build.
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
        for (way, flags) in [("debug", &[][..]), ("release", &["--release"])] {
            let module = module_with(name, flags, self.std.as_deref());
            let at = self.built.len();
            self.built.push(module.expect("the tools were found"));
            for &n in workers {
                // Plain text with line ends: as JSON.
                let want = format!("{end}\n{}", want(n)).replace('\n', "\\n");
                let line = format!("{at}-{way}/{name}.wasm\t{n}\t{page}\t{asked}\t\"{want}\"\n");
                self.lines.push_str(&line.repeat(times));
            }
        }
    }

    /// The runs in the directory `to`: the list, the modules with their glue, the page and what
    /// serves it.
    fn write(&self, to: &Path) {
        let page = wasm_tools::root().join("crates/veltc/tests/wasm_threads_browser");
        wasm_tools::copy_dir(&page, to);
        std::fs::write(to.join("runs"), &self.lines).expect("the list of runs");
        for (at, module) in self.built.iter().enumerate() {
            let way = format!("{at}-{}", ["debug", "release"][at % 2]);
            let dir = to.join(way);
            std::fs::create_dir_all(&dir).expect("a directory");
            let from = module.parent().expect("a directory");
            let glue = ["velt_threads.mjs", "velt_web.mjs"].map(|f| from.join(f));
            for file in glue.iter().chain([module]) {
                let name = file.file_name().expect("a file");
                std::fs::copy(file, dir.join(name)).expect("copy");
            }
        }
    }
}

/// Fails unless `dir`, which VELT_BROWSER_PAGE names, is empty or not there: nothing is written over.
fn refuse_files(dir: &Path) {
    let what = match std::fs::read_dir(dir).map(|files| files.count()) {
        Ok(0) => return,
        Ok(_) => "has files already".to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => e.to_string(),
    };
    panic!("VELT_BROWSER_PAGE: {}: {what}", dir.display());
}

#[test]
fn programs_of_several_threads_run_in_a_browser() {
    if wasm_tools::missing_tools("wasm32-unknown-unknown", "node").is_some() {
        return;
    }
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let page = set("VELT_BROWSER_PAGE").map(PathBuf::from);
    if page.is_none() && set("VELT_BROWSER").is_none() {
        assert!(
            !(prebuilt() && cfg!(target_os = "linux")),
            "VELT_BROWSER is not set: this CI job needs .github/actions/chrome"
        );
        missing_tool::missing_tool("a browser (VELT_BROWSER, see scripts/fetch-chrome.sh)");
        return;
    }
    if let Some(dir) = &page {
        refuse_files(dir);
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
    // No write callback: the page's console shows the last line even without a newline.
    runs.add("worker_tail", ("shared", &[4]), 1, (0, "exit 0"), |_| {
        "last\n".into()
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
    runs.add("atomic", ("no-buffer", &[4]), 1, (0, "exit 0"), |_| {
        alone("this browser has no SharedArrayBuffer")
    });
    // One that waits for the host again and again on worker 0, which sleeps without it there.
    runs.add("host_stays", ("no-wait", &[4]), 1, (0, "exit 0"), |_| {
        "console: velt: the program runs on one thread: this browser has no Atomics.waitAsync\n\
         500 200 0\n"
            .into()
    });
    // Memory one thread adds and another uses at once.
    runs.std = Some(std_with("grow_probe", "adds, uses"));
    runs.add("grows", ("shared", &[2]), 3, (0, "exit 0"), |_| {
        "300 300\n300 300\n".into()
    });

    let root = wasm_tools::root();
    let dir = page.clone().unwrap_or_else(|| {
        let name = format!("browser-{}", std::process::id());
        work_dir::work_dir(&root, "wasm-threads").join(name)
    });
    if page.is_some() {
        // Again: building the programs took a while.
        refuse_files(&dir);
    }
    runs.write(&dir);
    let _ = runs.std.map(std::fs::remove_dir_all);
    for module in runs.built {
        let _ = std::fs::remove_dir_all(module.parent().expect("a directory"));
    }
    if page.is_some() {
        eprintln!("written: node {}", dir.join("serve.mjs").display());
        return;
    }
    let out = no_window::command("node")
        .arg(for_node(&dir.join("serve.mjs")))
        .env(
            "VELT_PLAYWRIGHT",
            for_node(&root.join("tests/browsers/node_modules/playwright")),
        )
        .output()
        .expect("run node");
    let said = String::from_utf8_lossy(&out.stdout);
    // What the pictures' runs measured, for a reader: shared machines are too uneven for a limit.
    eprint!("{}{said}", String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{:?}: {said}", out.status);
    let _ = std::fs::remove_dir_all(dir);
}
