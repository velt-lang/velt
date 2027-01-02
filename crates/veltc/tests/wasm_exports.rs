//! The program's `@export` functions are exports of a module for a browser, which the page calls by
//! their names with numbers: after `main` ran, in a build for one thread and in one for several, there from
//! each of the page's own workers at once over one memory (docs/internals/design/wasm-threads.md "A page
//! with workers of its own"). Under node.

use std::path::Path;

mod no_window;
#[allow(dead_code)]
mod wasm_tools;
mod work_dir;

use wasm_tools::{for_node, missing_tools, root};

const TARGET: &str = "wasm32-unknown-unknown";

fn velt(app: &Path, args: &[&str]) -> (bool, String) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(app)
        .args(["build", "src/main.velt"])
        .args(args)
        .env("NO_COLOR", "1")
        .output()
        .expect("run velt");
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), said)
}

#[test]
fn a_page_calls_the_program_s_exports() {
    if let Some(missing) = missing_tools(TARGET, "node") {
        eprintln!("note: {missing} not available; skipping");
        return;
    }
    let root = root();
    wasm_tools::build_runtime(&root, TARGET);
    let work = work_dir::work_dir(&root, "wasm-exports").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    wasm_tools::copy_dir(&root.join("crates/veltc/tests/wasm_exports"), &work);
    let drive = |how: &str| {
        let out = no_window::command("node")
            .arg(for_node(&work.join("drive.mjs")))
            .arg(for_node(&work.join("out")))
            .arg(how)
            .output()
            .expect("run node");
        assert!(out.status.success(), "{how}: {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let each = "mixed 11.75 deep 577 boom VeltExit 101 flags 0,7,7,7 after 101 577 3 577";
    // Each of 500 phases and 4 lanes adds the length of `<phase>:<lane>`, four times.
    let digits: usize = (1..=500).map(|n: u32| n.to_string().len()).sum();
    let total = (digits + 500 * 2) * 4 * 4;
    for release in [&[][..], &["--release"]] {
        let build = |more: &[&str]| {
            let args = [
                &["--target", TARGET, "-o", "../out/app.wasm"],
                release,
                more,
            ]
            .concat();
            let (ok, said) = velt(&work.join("app"), &args);
            assert!(ok, "{args:?}: {said}");
        };
        build(&[]);
        let said = drive("one");
        assert!(
            said.starts_with("main ran\nsaid 5\n")
                && said.contains(&format!("ended 0 work 31 total 12 starts 1 {each}\n"))
                && said.contains("panic: from the page"),
            "{release:?}: {said}"
        );
        build(&["--threads"]);
        let lanes: String = (0..4)
            .map(|lane| {
                let sum = (1..=500).sum::<u32>() * 10 + 500 * lane;
                format!("lane {lane} {sum} of {total} starts 1 {each}\n")
            })
            .collect();
        assert_eq!(drive("threads"), lanes, "{release:?}");
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// A name that std's own functions have is refused, as the runtime's are.
#[test]
fn an_export_named_as_one_of_std_s_is_an_error() {
    let root = root();
    let work = work_dir::work_dir(&root, "wasm-exports-names").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    wasm_tools::copy_dir(&root.join("crates/veltc/tests/wasm_exports"), &work);
    for name in [
        "std_sched_poll",
        "std_rw_thread_end",
        "std_stdout_flush_at_exit",
        "velt_turn",
    ] {
        let lib = format!(
            "import {{ export as cExport }} from \"velt/ffi\";\n\n\
            @cExport(\"{name}\")\nfunction f(): i32 {{\n  return 1;\n}}\n\n\
            export const started = new Atomic<i32>(0);\n"
        );
        std::fs::write(work.join("sim/src/lib.velt"), lib).unwrap();
        let (ok, said) = velt(&work.join("app"), &["--emit", "vir", "--target", TARGET]);
        let why = format!("`{name}` can't be the C name of an `@export` function");
        assert!(!ok && said.contains(&why), "{name}: {said}");
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// What has no form there is an error that says why, for each.
#[test]
fn an_export_that_javascript_cannot_call_is_an_error() {
    let root = root();
    let work =
        work_dir::work_dir(&root, "wasm-exports-errors").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    wasm_tools::copy_dir(&root.join("crates/veltc/tests/wasm_exports"), &work);
    let lib = "import { export as cExport } from \"velt/ffi\";\n\n\
        declare c struct P {\n  x: f64;\n}\n\n\
        @cExport(\"take\")\nfunction take(p: P): f64 {\n  return p.x;\n}\n\n\
        @cExport(\"memory\")\nfunction memory(): i32 {\n  return 1;\n}\n\n\
        export const started = new Atomic<i32>(0);\n";
    std::fs::write(work.join("sim/src/lib.velt"), lib).unwrap();
    let check = |target: &str| velt(&work.join("app"), &["--emit", "vir", "--target", target]);
    let (ok, said) = check(TARGET);
    for why in [
        "`@export(\"take\")` has no WebAssembly form: JavaScript passes numbers, and no C struct",
        "`@export(\"memory\")` has no WebAssembly form: the module exports its memory by that name",
    ] {
        assert!(!ok && said.contains(why), "{said}");
    }
    let (ok, said) = check("wasm32-wasip1");
    let why = "has no WebAssembly form: a module for WASI has no C callers to link with";
    assert!(!ok && said.matches(why).count() == 2, "{said}");
    let _ = std::fs::remove_dir_all(&work);
}
