//! A host package whose target has threads (docs/internals/design/wasm-threads.md "A host package with
//! threads"): `velt build --host` gives a program of several threads beside its glue, the package's
//! modules run on worker 0 with the program at hand, and a second build goes into the same directory. The
//! program waits for a module that isn't ready at once, and one that panics or traps while it takes an event
//! of the page is over for the page as any other.
//! Under node, and with `VELT_BROWSER` in that browser too, on an isolated page and on another.

use std::path::Path;

mod no_window;
#[allow(dead_code)]
mod wasm_tools;
mod work_dir;

use wasm_tools::{for_node, missing_tool, missing_tools, root};

#[test]
fn a_host_package_runs_programs_of_several_threads() {
    if let Some(missing) = missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping");
        return;
    }
    let root = root();
    wasm_tools::build_runtime(&root, "wasm32-unknown-unknown");
    let work = work_dir::work_dir(&root, "host-threads").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    wasm_tools::copy_dir(&root.join("crates/veltc/tests/host_threads"), &work);
    let app = work.join("app");
    let build = |flags: &[&str]| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .current_dir(&app)
            .args(["build", "--host", "page"])
            .args(flags)
            .output()
            .expect("run velt");
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{flags:?}: {said}");
    };
    let run = |browser: Option<&Path>| {
        let mut node = no_window::command("node");
        node.arg(for_node(&work.join("drive.mjs")))
            .arg(for_node(&app.join("target/velt/app-web")))
            .args(browser);
        let out = node.output().expect("run node");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let said = "0,1,2 answer 42 entered 1 left true (shared true)\nended 0\nended 101\nended 134\n";
    // The second is over the first one's files, as is the third, which has threads anyway.
    for flags in [&[][..], &["--release"], &["--release", "--threads"]] {
        build(flags);
        assert_eq!(run(None), said, "{flags:?}");
    }
    // On a page that isn't isolated: worker 0 alone, with the same kind of memory.
    let alone = said.replace("0,1,2", "0");
    let browser = std::env::var_os("VELT_BROWSER").filter(|b| Path::new(b).is_file());
    match browser {
        Some(browser) => assert_eq!(
            run(Some(Path::new(&browser))),
            format!("isolated true\n{said}isolated false\n{alone}")
        ),
        None => missing_tool::missing_tool("a browser (VELT_BROWSER, see scripts/fetch-chrome.sh)"),
    }
    let _ = std::fs::remove_dir_all(&work);
}
