//! A module for a JS host of one thread asks the host for no variable unless the program reads or sets
//! one: std's own settings alone are no reason (std/process/env_js.velt), and the strings such a question
//! passes bring code for strings of the host's into the module. What the program reads is what its
//! page gives, in `process.env` as in `envAll()`. Under node.

use std::path::Path;

mod no_window;
#[allow(dead_code)]
mod wasm_tools;
mod work_dir;

use wasm_tools::{build_runtime, for_node, missing_tools, root};

const TARGET: &str = "wasm32-unknown-unknown";

const TASKS: &str = r#"async function f(n: number): Promise<number> {
  await sleep(1);
  return n * 2;
}
const all = await Promise.all([f(1), f(2)]);
console.log(all.length);
await new Promise<void>(() => {});
"#;

const SETS: &str = r#"import { envAll, removeEnv, setEnv } from "velt/process";

console.log(process.env.A ?? "none", Object.keys(envAll()).length);
setEnv("A", "x");
console.log(process.env.A ?? "none", Object.keys(envAll()).join());
removeEnv("A");
console.log(process.env.A ?? "gone");
"#;

const READS: &str = r#"const name = ["B", "C"][Date.now() > 0 ? 0 : 1];
console.log(process.env.A ?? "none", process.env[name] ?? "none", process.env.C ?? "none");
"#;

/// With the list, which the page was always asked for.
const LISTS: &str = r#"import { envAll } from "velt/process";

console.log(process.env.A ?? "none", JSON.stringify(envAll()));
"#;

const RUN: &str = r#"import { readFileSync, writeSync } from "node:fs";
import { runVelt } from "./velt_web.mjs";
const module = await WebAssembly.compile(readFileSync(process.argv[2]));
const asks = WebAssembly.Module.imports(module).some((i) => i.module === "velt:env");
console.log(asks ? "asks" : "asks nothing");
const vars = [["A", "page"], ["B", "its own"]];
const env = {
  has: (name) => vars.some(([n]) => n === name),
  get: (name) => vars.find(([n]) => n === name)?.[1] ?? "",
  snapshot: () => vars.flat().length,
  entry: (i) => vars.flat()[i],
};
const imports = process.argv[3] === "gives" ? { "velt:env": env } : {};
const write = (stream, bytes) => writeSync(stream, bytes);
process.exitCode = await runVelt(module, { write, imports });
"#;

fn prints(work: &Path, name: &str, source: &str, env: &str) -> (Option<i32>, String, String) {
    std::fs::write(work.join(format!("{name}.velt")), source).unwrap();
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(work)
        .args(["build", "--release", "--target", TARGET])
        .args([&format!("{name}.velt"), "-o", &format!("{name}.wasm")])
        .output()
        .expect("run velt");
    let said = String::from_utf8_lossy(&built.stderr).into_owned();
    assert!(built.status.success(), "{said}");
    let out = no_window::command("node")
        .current_dir(work)
        .arg(for_node(&work.join("run.mjs")))
        .arg(format!("{name}.wasm"))
        .arg(env)
        .output()
        .expect("run node");
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

#[test]
fn a_module_asks_for_variables_only_where_the_program_has_some() {
    if let Some(missing) = missing_tools(TARGET, "node") {
        eprintln!("note: {missing} not available; skipping");
        return;
    }
    let root = root();
    build_runtime(&root, TARGET);
    let work = work_dir::work_dir(&root, "wasm-environment").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("run.mjs"), RUN).unwrap();
    // `main` never ends: the executor's start and its last words are in it too.
    let (code, out, err) = prints(&work, "tasks", TASKS, "");
    assert_eq!(
        (code, out.as_str()),
        (Some(13), "asks nothing\n2\n"),
        "{err}"
    );
    let warning = "Warning: Detected unsettled top-level await at tasks.velt:7\n";
    assert!(err.ends_with(warning), "{err}");
    let (code, out, err) = prints(&work, "sets", SETS, "");
    let expected = "asks\nnone 0\nx A\ngone\n";
    assert_eq!((code, out.as_str()), (Some(0), expected), "{err}");
    for (name, source, env, expected) in [
        ("reads", READS, "", "asks\nnone none none\n"),
        ("reads", READS, "gives", "asks\npage its own none\n"),
        (
            "lists",
            LISTS,
            "gives",
            "asks\npage {\"A\":\"page\",\"B\":\"its own\"}\n",
        ),
    ] {
        let (code, out, err) = prints(&work, name, source, env);
        assert_eq!((code, out.as_str()), (Some(0), expected), "{name}: {err}");
    }
    let _ = std::fs::remove_dir_all(&work);
}
