//! The regular expressions of a release module for WebAssembly, compiled by the build (veltc
//! `generate/regex.rs`): what std's pattern compiler makes of them is in the module, and the compiler isn't.

use std::path::Path;

mod no_window;
#[allow(dead_code)]
mod wasm_tools;
mod work_dir;

use wasm_tools::{build_runtime, for_node, missing_tools, root};

const TARGET: &str = "wasm32-unknown-unknown";

const RUN: &str = r#"import { readFileSync, writeSync } from "node:fs";
import { runVelt } from "./velt_web.mjs";
const write = (stream, bytes) => writeSync(stream, bytes);
process.exitCode = await runVelt(readFileSync(process.argv[2]), { write });
"#;

/// Patterns of each kind, a wrong one, names, a copy and every method that takes one.
const KNOWN: &str = r#"const m = /(?<n>\d+)-([a-z]+)/.exec("x 12-ab y");
console.log(m?.index, m?.groups?.n, m?.[2], /é+$/iu.test("aÉ"), /\p{Lu}/u.test("ß"));
console.log("a1b22c".replace(/\d+/g, (d) => `<${d}>`), "a, b;c".split(/[,;]\s*/).join("|"));
console.log([..."k1=v1&k2=v2".matchAll(/(\w+)=(\w+)/g)].map((x) => x[1]).join());
const re = new RegExp("^gr[ae]y|cat$", "i");
console.log(re.test("GREY"), structuredClone(re).test("a Cat"), String(re), re.flags);
function wrong(): RegExp { return new RegExp("(a", "g"); }
try { wrong(); } catch (e) { console.log(e.name, e.message); }
try { console.log(new RegExp("a\u{1}:b", "\u{1}g")); } catch (e) { console.log(e.name); }
console.log(new RegExp("3:\u{1}x", "g").test("3:\u{1}x"));
"#;

/// The same and one that is made when it runs.
const MADE: &str =
    "const text = [\"b\", \"+\"].join(\"\");\nconsole.log(new RegExp(text).exec(\"abbb\")?.[0]);\n";

fn built(work: &Path, source: &str, images: &str) -> (u64, String) {
    std::fs::write(work.join("page.velt"), source).unwrap();
    let made = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(work)
        .args([
            "build",
            "--release",
            "--target",
            TARGET,
            "page.velt",
            "-o",
            "page.wasm",
        ])
        .env("VELT_REGEX_IMAGES", images)
        .output()
        .expect("run velt");
    let said = String::from_utf8_lossy(&made.stderr).into_owned();
    assert!(made.status.success(), "{said}");
    let out = no_window::command("node")
        .current_dir(work)
        .arg(for_node(&work.join("run.mjs")))
        .arg("page.wasm")
        .output()
        .expect("run node");
    assert!(out.status.success(), "{out:?}");
    let size = std::fs::metadata(work.join("page.wasm")).unwrap().len();
    (
        size,
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
    )
}

#[test]
fn a_release_module_has_its_patterns_programs_and_not_what_compiles_them() {
    if let Some(missing) = missing_tools(TARGET, "node") {
        eprintln!("note: {missing} not available; skipping");
        return;
    }
    let root = root();
    build_runtime(&root, TARGET);
    let work = work_dir::work_dir(&root, "regex-images").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("run.mjs"), RUN).unwrap();
    let (whole, when_run) = built(&work, KNOWN, "0");
    let (small, by_build) = built(&work, KNOWN, "1");
    assert_eq!(by_build, when_run);
    assert!(small + 80_000 < whole, "{small} and {whole} bytes");
    // One pattern that isn't known: the module compiles all of them.
    let both = format!("{KNOWN}{MADE}");
    assert_eq!(built(&work, &both, "1").1, format!("{when_run}bbb\n"));
    // Counts that come to more than what compiles them: the module is the one that does.
    let counted = |n: u32| format!("console.log(/^[a-z]{{0,{n}}}$/.test(\"abc\"));\n");
    for (count, built_ahead) in [(7000, true), (8000, false)] {
        let module = ["1", "0"].map(|images| {
            assert_eq!(built(&work, &counted(count), images).1, "true\n");
            std::fs::read(work.join("page.wasm")).unwrap()
        });
        assert_eq!(module[0] != module[1], built_ahead, "{count}");
    }
    let _ = std::fs::remove_dir_all(&work);
}
