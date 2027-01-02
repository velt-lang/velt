//! A panic's message on WebAssembly goes to stderr in parts (std/lang/hooks/panic_parts.velt): it reads
//! as natively, and a program that builds no string has none of std's string building in its module for
//! its checks. Under node.

use std::path::Path;
use std::process::Output;

mod no_window;
#[allow(dead_code)]
mod wasm_tools;
mod work_dir;

use wasm_tools::{build_runtime, for_node, function_names, missing_tools, root};

const TARGET: &str = "wasm32-unknown-unknown";

fn velt(dir: &Path, args: &[&str]) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(dir)
        .arg("build")
        .args(args)
        .env("NO_COLOR", "1")
        // std compiled in, not linked from its objects, whose code a small program need not use.
        .env("VELT_PREBUILT_HOOKS", "0")
        .output()
        .expect("run velt");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {said}");
}

fn line(out: &Output, status: i32) -> String {
    assert_eq!(out.status.code(), Some(status), "{out:?}");
    String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n")
}

/// Each way a message has: a text, whole numbers of both signs, floats, a `bool`, a text of more than one
/// byte a character, the place alone; the last lines of a `switch` are what the numbers say. `repeat` throws: an
/// error nothing catches reads as natively too.
const SAYS: &str = r#"import { setEnv } from "velt/process";

// (A module of one thread asks its host for variables once it has set one.)
setEnv("ASKS", "1");
const which = Number(process.env.WHICH);
const xs: number[] = [1, 2, 3];
const typed = new Float32Array(4);
function at(i: number): number {
  return xs[i];
}
const zero: i32 = (xs[0] - 1) as i32;
if (which === 0) console.log(at(7));
if (which === 1) console.log(xs[(zero - 1) as i32]);
if (which === 2) console.log(typed[9]);
if (which === 3) console.log(typed[-3]);
if (which === 4) console.log(5 / zero);
if (which === 5) panic(`bad ${1.5 * xs[0]}, ${0.1 + 0.2}, ${-xs.length}, ${xs.length > 2} ${"é" + which}`);
if (which === 6) panic("plain");
if (which === 7) panic(`${1e21} ${NaN} ${-Infinity} ${-0.0} ${9007199254740993 as i64}`);
if (which === 8) console.log("abc".repeat(-1 * xs[0]));
if (which === 9) console.log(typed[1.5]);
"#;

#[test]
fn a_panic_reads_as_natively() {
    if let Some(missing) = missing_tools(TARGET, "node") {
        eprintln!("note: {missing} not available; skipping");
        return;
    }
    let root = root();
    build_runtime(&root, TARGET);
    let work = work_dir::work_dir(&root, "wasm-panic-parts").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("says.velt"), SAYS).unwrap();
    let glue = r#"import { readFileSync, writeSync } from "node:fs";
import * as one from "./velt_web.mjs";
import * as many from "./velt_threads.mjs";
const [name, which] = process.argv.slice(2);
let writes = 0;
const write = (stream, bytes) => {
  writes++;
  writeSync(stream, bytes);
};
const env = one.envHost();
env.set("WHICH", which);
const threads = name === "many.wasm";
const given = threads ? { env: { WHICH: which } } : { imports: { "velt:env": env } };
process.exitCode = await (threads ? many : one).runVelt(readFileSync(name), { write, ...given });
if (threads && writes !== 1) console.error(`${writes} writes`);
"#;
    std::fs::write(work.join("run.mjs"), glue).unwrap();
    let native = work.join(format!("says{}", std::env::consts::EXE_SUFFIX));
    velt(&work, &["says.velt", "-o", native.to_str().unwrap()]);
    velt(
        &work,
        &["--target", TARGET, "says.velt", "-o", "debug.wasm"],
    );
    let release = ["--release", "--target", TARGET, "says.velt", "-o"];
    velt(&work, &[&release[..], &["one.wasm"]].concat());
    velt(&work, &[&release[..], &["many.wasm", "--threads"]].concat());
    for which in 0..9 {
        let (status, starts) = match which {
            8 => (
                1,
                "Uncaught RangeError: Invalid count value: -1 at says.velt:",
            ),
            _ => (101, "panic: "),
        };
        let which = which.to_string();
        let expected = line(
            &no_window::command(&native)
                .env("WHICH", &which)
                .output()
                .unwrap(),
            status,
        );
        assert!(expected.starts_with(starts), "{expected}");
        for module in ["debug.wasm", "one.wasm", "many.wasm"] {
            let out = no_window::command("node")
                .current_dir(&work)
                .arg(for_node(&work.join("run.mjs")))
                .args([module, &which])
                .output()
                .expect("run node");
            assert_eq!(line(&out, status), expected, "{module} {which}");
        }
    }
    // The one line that differs: the digits of a fraction would bring float printing into each program
    // with a typed array.
    let out = no_window::command("node")
        .current_dir(&work)
        .arg(for_node(&work.join("run.mjs")))
        .args(["one.wasm", "9"])
        .output()
        .expect("run node");
    let said = line(&out, 101);
    let text = "panic: index out of bounds: the len is 4 but the index is not a whole number at says.velt:";
    assert!(said.starts_with(text), "{said}");
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn checks_bring_no_string_building() {
    if let Some(missing) = missing_tools(TARGET, "node") {
        eprintln!("note: {missing} not available; skipping");
        return;
    }
    let root = root();
    build_runtime(&root, TARGET);
    let work = work_dir::work_dir(&root, "wasm-panic-lean").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let lean = "const xs: i32[] = [1, 2, 3];\n\
        function at(i: i32): i32 {\n  return xs[i] / xs[i - 1];\n}\n\
        function main(): void {\n  let sum: i32 = 0;\n  for (let i: i32 = 1; i < 3; i++) {\n    xs.push(at(i));\n    sum += xs[i * 2];\n  }\n\
        \x20 if (sum === 9) {\n    panic(`nine of ${sum}`);\n  }\n  console.log(\"done\");\n}\nmain();\n";
    std::fs::write(work.join("lean.velt"), lean).unwrap();
    velt(
        &work,
        &[
            "--release",
            "-g",
            "--target",
            TARGET,
            "lean.velt",
            "-o",
            "lean.wasm",
        ],
    );
    let names = function_names(&std::fs::read(work.join("lean.wasm")).unwrap());
    let names = names.expect("-g keeps the names");
    let has = |name: &str| names.iter().any(|n| n.contains(name));
    assert!(has("panicWhole"), "{names:?}");
    for part in ["strConcat", "strAppend", "strbuf", "i64Text"] {
        assert!(!has(part), "the module has {part}: {names:?}");
    }
    let _ = std::fs::remove_dir_all(&work);
}
