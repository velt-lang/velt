//! What is written runs in Node as it should: `node/programs.txt` are small programs with what
//! TypeScript 5.9's own output of each prints, and `node/goldens.txt` names programs of
//! tests/golden, whose `.out` files hold what `velt run` prints.
//!
//! Each runs twice: as written with its lines kept, and small, as it is shipped (`How::small`).
//!
//! Without Node 22 or newer both are skipped with a message; `VELT_TSC_ORACLE=1` (the nightly
//! run) makes that a failure.

use std::path::{Path, PathBuf};
use std::process::Command;

use velt_common::FileId;
use velt_js::{written, How, Tsx};
use velt_syntax::{parse_with, token_ranges_as, ParseOptions};

struct Program {
    name: String,
    source: String,
    plain_ts: bool,
    prints: String,
}

/// The major version of the Node on PATH, where that is 22 or newer.
fn node_ready() -> Option<u32> {
    let out = Command::new("node").arg("--version").output();
    let version = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let major = version.ok().and_then(|v| {
        let number = v.trim().trim_start_matches('v').split('.').next()?;
        number.parse::<u32>().ok()
    });
    let ready = major.filter(|&m| m >= 22);
    if ready.is_none() {
        let why = format!("no Node 22 or newer on PATH (found {major:?})");
        assert!(std::env::var_os("VELT_TSC_ORACLE").is_none(), "{why}");
        eprintln!("skipped: {why}");
    }
    ready
}

fn js(p: &Program, small: bool) -> String {
    let options = ParseOptions {
        plain_ts: p.plain_ts,
        tsx: !p.plain_ts,
        for_js: true,
        ..Default::default()
    };
    let parsed = parse_with(FileId(0), &p.source, &options);
    let errors: Vec<_> = parsed.diags.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{}: {errors:?}", p.name);
    let tokens = token_ranges_as(&p.source, &options);
    let how = How {
        tsx: Tsx::Calls("./jsx-runtime.mjs"),
        specifier: &|s| s.to_string(),
        small: small.then_some(&tokens),
    };
    match written(&parsed.module, &p.source, &how) {
        Ok(w) => w.text,
        Err(e) => panic!("{}: {e:?}", p.name),
    }
}

/// Runs every program, in both forms, and holds what it prints against what it should.
fn check(folder: &str, programs: &[Program]) {
    check_form(folder, programs, false);
    check_form(&format!("{folder}-small"), programs, true);
}

fn check_form(folder: &str, programs: &[Program], small: bool) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let runtime = "export const jsx = (t, p, k) => JSON.stringify([typeof t == \"function\" ? t(p) : t, p, k]);\n\
                   export const jsxs = jsx;\nexport const Fragment = \"F\";\n";
    std::fs::write(dir.join("jsx-runtime.mjs"), runtime).unwrap();
    let mut files: Vec<PathBuf> = vec![];
    for (i, p) in programs.iter().enumerate() {
        let file = dir.join(format!("p{i}.mjs"));
        std::fs::write(&file, js(p, small)).unwrap();
        files.push(file);
    }
    let run = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/node/run.mjs");
    let out = Command::new("node").arg(run).args(&files).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let printed: Vec<String> = serde_json::from_slice(&out.stdout).expect("JSON");
    let mut wrong = String::new();
    for ((p, got), file) in programs.iter().zip(&printed).zip(&files) {
        if *got != p.prints {
            let (name, want, file) = (&p.name, &p.prints, file.display());
            wrong += &format!("== {name} ({file})\nwant:\n{want}got:\n{got}");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn small_programs_print_what_typescripts_print() {
    let Some(node) = node_ready() else {
        return;
    };
    let text = include_str!("node/programs.txt").replace("\r\n", "\n");
    let programs = text.split("=== ").skip(1).filter_map(|part| {
        let (kind, rest) = part.split_once('\n').expect("a kind");
        // `ts from 24`: what it is written in is JavaScript since that Node.
        let (kind, from) = kind.split_once(" from ").unwrap_or((kind, "22"));
        if node < from.parse().expect("a version of Node") {
            return None;
        }
        let (source, prints) = rest.split_once("\n--- prints\n").expect("what it prints");
        Some(Program {
            name: source.to_string(),
            source: source.to_string(),
            plain_ts: kind == "ts",
            prints: prints.to_string(),
        })
    });
    check("programs", &programs.collect::<Vec<_>>());
}

#[test]
fn goldens_print_what_velt_prints() {
    if node_ready().is_none() {
        return;
    }
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let read = |path: PathBuf| {
        let text = std::fs::read_to_string(&path);
        text.unwrap_or_else(|e| panic!("{}: {e}", path.display()))
            .replace("\r\n", "\n")
    };
    let programs = include_str!("node/goldens.txt").lines().map(|name| {
        let file = goldens.join(name);
        let mut source = read(file.clone());
        // Velt calls the `main` of a file that doesn't.
        let calls = |l: &str| l.starts_with("main()") || l.starts_with("await main()");
        if source.contains("function main(") && !source.lines().any(calls) {
            source += "\nexport { main };\n";
        }
        Program {
            name: name.to_string(),
            source,
            plain_ts: false,
            prints: read(file.with_extension("out")),
        }
    });
    check("goldens", &programs.collect::<Vec<_>>());
}
