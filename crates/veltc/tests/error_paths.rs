//! Where an error goes, by rule (#7066): eight kinds of error, each thrown in thirteen places (a
//! function, a generator, an async function, a callback, a constructor, a module's top level, …)
//! and taken by nobody, a promise's handler, a `finally` or a `catch` (error_paths/cases.rs).
//! Every case prints what Node 22 prints, ends with its exit code and names the same error, in a
//! program without any other `catch` and in the same one with a `catch` that never runs: a call an
//! `any` refuses was once dropped in a generator only where the whole program had no `catch`.
//!
//! What Node does is in error_paths/node.txt. After a change of the cases, record it again with
//! `cargo test -p veltc --test error_paths -- --ignored record`, which needs Node 22.

#[path = "error_paths/cases.rs"]
mod cases;
mod no_window;
mod test_dir;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Output};

/// What Node did, a line a case under its program's name: `case | exit code | output | error`.
const NODE: &str = include_str!("error_paths/node.txt");

/// What a run did, as node.txt has it: `exit code | output | error`, the error (`name: message`)
/// only where the run failed.
fn did(out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stdout).replace('\r', "");
    let err = String::from_utf8_lossy(&out.stderr);
    let error = match out.status.success() {
        true => "",
        false => err.lines().find_map(error).unwrap_or("no error named"),
    };
    let code = (out.status.code()).map_or("a signal".to_string(), |c| c.to_string());
    format!("{code} | {} | {error}", text.replace('\n', "\\n"))
}

/// The error a line of a report names: `Uncaught TypeError: … at main.velt:1:2` by Velt,
/// `TypeError: …` by Node.
fn error(line: &str) -> Option<&str> {
    let line = line.trim_end();
    let line = line.strip_prefix("Uncaught ").unwrap_or(line);
    let (name, _) = line.split_once(": ")?;
    let named = name.ends_with("Error") && name.bytes().all(|b| b.is_ascii_alphabetic());
    let end = line.find(" at main.velt:").unwrap_or(line.len());
    named.then_some(&line[..end])
}

fn run(mut command: Command, case: &str) -> Output {
    (command.env("CASE", case).env("NO_COLOR", "1"))
        .env("VELT_DEBUG_ALLOC", "1")
        .output()
        .expect("runs")
}

/// What Node did in `program`, by case.
fn node_did(program: &str) -> BTreeMap<&'static str, &'static str> {
    (NODE.lines())
        .skip_while(|l| l.strip_prefix("## ") != Some(program))
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .filter_map(|l| l.split_once(" | "))
        .collect()
}

/// The program `src`, built in `dir`.
fn build(dir: &Path, src: &str) -> std::path::PathBuf {
    std::fs::write(dir.join("main.velt"), src).expect("writes the program");
    let exe = dir.join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o"])
        .arg(&exe)
        .current_dir(dir)
        .output()
        .expect("velt runs");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}\n{src}");
    exe
}

/// Every case of the error `what`, without and with a `catch` elsewhere in the program.
fn check(what: &str) {
    let mut wrong = vec![];
    let mut ran = 0;
    for p in cases::programs(what) {
        let node = node_did(&p.name());
        assert_eq!(
            node.len(),
            p.cases.len(),
            "error_paths/node.txt is not of these cases of `{}`: record it again",
            p.name()
        );
        for spare in [false, true] {
            let dir = test_dir::TestDir::new();
            let exe = build(dir.path(), &p.velt(spare));
            for case in &p.cases {
                let out = run(no_window::command(&exe), case);
                let (velt, node) = (did(&out), node.get(case.as_str()).copied());
                let err = String::from_utf8_lossy(&out.stderr);
                if Some(velt.as_str()) != node || err.contains("velt debug-alloc:") {
                    let with = ["no other catch", "a catch elsewhere"][usize::from(spare)];
                    let node = node.unwrap_or("not recorded");
                    wrong.push(format!(
                        "{case} ({with}):\n  Node {node}\n  Velt {velt}\n  {}",
                        err.trim_end()
                    ));
                }
                ran += 1;
            }
        }
    }
    assert!(ran > 0, "no case of `{what}`");
    assert!(
        wrong.is_empty(),
        "`{what}`: {} of {ran} cases differ from Node\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn a_method_an_any_does_not_have() {
    check("missing method");
}

#[test]
fn a_call_of_undefined() {
    check("call of undefined");
}

#[test]
fn a_member_of_null() {
    check("member of null");
}

#[test]
fn a_getter_that_throws() {
    check("getter");
}

#[test]
fn a_value_of_that_throws() {
    check("valueOf");
}

#[test]
fn a_trap_that_throws() {
    check("trap");
}

#[test]
fn a_throw() {
    check("throw");
}

#[test]
fn a_cast_that_fails() {
    check("cast");
}

#[test]
#[ignore = "records what Node does (needs Node 22)"]
fn record_what_node_does() {
    let mut text = String::new();
    for w in cases::WHATS {
        for p in cases::programs(w.name) {
            let dir = test_dir::TestDir::new();
            let main = dir.path().join("main.ts");
            std::fs::write(&main, p.node()).expect("writes the program");
            let _ = writeln!(text, "## {}", p.name());
            for case in &p.cases {
                let mut node = no_window::command("node");
                node.args(["--experimental-transform-types", "--no-warnings"]);
                node.arg(&main);
                let _ = writeln!(text, "{case} | {}", did(&run(node, case)));
            }
        }
    }
    let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/error_paths/node.txt");
    std::fs::write(to, text).expect("writes node.txt");
}
