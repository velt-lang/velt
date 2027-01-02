//! A release module for a JS host exports only what the glue calls for it (velt_link `wasm_host.rs`): the
//! turns of a program with tasks, and std's functions for the strings and bytes that its host functions
//! pass. So a program without tasks has none of the executor, also where it links std's object of it.
//! Under node.

use std::path::Path;

#[allow(dead_code)]
mod executor_object;
mod no_window;
#[allow(dead_code)]
mod wasm_tools;
mod work_dir;

use wasm_tools::{build_runtime, for_node, missing_tools, root};

const TARGET: &str = "wasm32-unknown-unknown";

const RUN: &str = r#"import { readFileSync, writeSync } from "node:fs";
import { runVelt } from "./velt_web.mjs";
const module = await WebAssembly.compile(readFileSync(process.argv[2]));
const names = WebAssembly.Module.exports(module).map((e) => e.name.replace("velt_", ""));
console.log(names.filter((n) => /^(host_.*|turn|settle)$/.test(n)).sort().join());
const write = (stream, bytes) => writeSync(stream, bytes);
const page = {
  twice: (n) => n * 2,
  say: (text) => console.log(`page: ${text}`),
  name: () => "Zoë",
  bytes: () => new Uint8Array([7, 8, 9]),
  later: async (text) => text + "!",
};
const many = process.argv[2].startsWith("many");
const run = many ? (await import("./velt_threads.mjs")).runVelt : runVelt;
process.exitCode = await run(module, { write, imports: { page } });
"#;

fn prints(work: &Path, name: &str, more: &[&str], source: &str) -> String {
    std::fs::write(work.join("page.velt"), source).unwrap();
    let wasm = format!("{name}.wasm");
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(work)
        .args(["build", "--target", TARGET, "page.velt", "-o", &wasm])
        .args(more)
        .output()
        .expect("run velt");
    let said = String::from_utf8_lossy(&built.stderr).into_owned();
    assert!(built.status.success(), "{said}");
    let out = no_window::command("node")
        .current_dir(work)
        .arg(for_node(&work.join("run.mjs")))
        .arg(&wasm)
        .output()
        .expect("run node");
    assert!(out.status.success(), "{name}: {out:?}");
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

#[test]
fn a_release_module_exports_what_its_host_functions_need() {
    if let Some(missing) = missing_tools(TARGET, "node") {
        eprintln!("note: {missing} not available; skipping");
        return;
    }
    let root = root();
    build_runtime(&root, TARGET);
    // The executor's object is there to link, as in an installed toolchain.
    executor_object::ready(&root, TARGET);
    let work = work_dir::work_dir(&root, "wasm-host-exports").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("run.mjs"), RUN).unwrap();
    let numbers = "declare host(\"page\") function twice(n: i32): i32;\nconsole.log(twice(4));\n";
    let says = "declare host(\"page\") function say(text: string): void;\n\
        say(\"a text longer than an inline string\");\nsay(\"é\");\n";
    let gives = "declare host(\"page\") function name(): string;\n\
        declare host(\"page\") function bytes(): u8[];\n\
        console.log(name(), bytes().join());\n";
    let later = "declare host(\"page\") async function later(text: string): Promise<string>;\n\
        console.log(await later(\"soon\"));\n";
    let state = "const xs: i32[] = [1, 2, 3];\nfunction main(): void {\n  xs.push(4);\n  console.log(xs.length);\n}\nmain();\n";
    let release: &[&str] = &["--release"];
    let strings = "host_alloc,host_str_len,host_str_new,host_str_ptr";
    for (name, more, source, expected) in [
        ("numbers", release, numbers, "\n8\n".to_string()),
        ("state", release, state, "\n4\n".to_string()),
        // (std asks for its settings there, which a page may pass: with std's checks at least.)
        (
            "many",
            &["--release", "--threads"],
            state,
            format!("{strings}\n4\n"),
        ),
        (
            "says",
            release,
            says,
            "host_str_len,host_str_ptr\npage: a text longer than an inline string\npage: é\n"
                .to_string(),
        ),
        (
            "gives",
            release,
            gives,
            "host_alloc,host_bytes_new,host_str_new\nZoë 7,8,9\n".to_string(),
        ),
        (
            "later",
            release,
            later,
            format!("{strings},settle,turn\nsoon!\n"),
        ),
    ] {
        let printed = prints(&work, name, more, source);
        // What of std reads strings of the host's with several threads follows from its checks.
        if name == "many" && !cfg!(debug_assertions) {
            assert!(printed.ends_with("\n4\n"), "{name}: {printed}");
            continue;
        }
        assert_eq!(printed, expected, "{name}");
    }
    // The executor is some 200 KB.
    let size = std::fs::metadata(work.join("state.wasm")).unwrap().len();
    assert!(size < 80_000, "{size} bytes");
    let _ = std::fs::remove_dir_all(&work);
}
