//! The marks a golden's first lines may carry that the WebAssembly goldens skip it for
//! (tests/wasm_goldens.rs).

use std::path::Path;

/// Whether the golden's first lines say `// requires: unix` or `// requires: windows`, which
/// tests/golden.rs skips on the other OS, or `// requires: unwinding` (cleanup pads in the
/// frames a caught panic unwinds): WebAssembly is neither OS and has no unwinding (no
/// `catchPanic`; no POSIX or Win32 functions).
pub fn needs_an_os(file: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    text.lines()
        .take(20)
        .filter_map(|l| l.trim().strip_prefix("// requires:"))
        .flat_map(str::split_whitespace)
        .any(|w| w == "unix" || w == "windows" || w == "unwinding")
}

#[test]
fn a_golden_that_needs_an_os_is_skipped() {
    let dir = std::env::temp_dir().join(format!("velt-wasm-requires-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cases = [
        ("unix.velt", "// requires: unix\nconsole.log(1);\n", true),
        (
            "windows.velt",
            "// requires: windows\nconsole.log(1);\n",
            true,
        ),
        (
            "crlf.velt",
            "// requires: unix\r\nconsole.log(1);\r\n",
            true,
        ),
        (
            "symlinks.velt",
            "// requires: symlinks\nconsole.log(1);\n",
            false,
        ),
        (
            "unwinding.velt",
            "// check: no leaks\n// requires: unwinding\nconsole.log(1);\n",
            true,
        ),
        ("plain.velt", "console.log(1);\n", false),
    ];
    for (name, text, skipped) in cases {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        assert_eq!(needs_an_os(&p), skipped, "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Goldens that call `catchPanic` and have no mark, with the reason.
const CATCHES_UNMARKED: &[&str] = &[
    // Nothing in it panics: it is about what a program that could catch a panic compiles to (#3180).
    "catch_panic_unstarted_inputs",
];

/// A golden of the directories run on WebAssembly that catches a panic says so
/// (`// requires: unwinding`, or the OS it is for): without the mark it stops there.
#[test]
fn a_golden_that_catches_a_panic_is_marked() {
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut missing = vec![];
    let mut seen = 0;
    for dir in crate::wasi_std::WASI_DIRS {
        for e in std::fs::read_dir(goldens.join(dir)).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "velt") {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            if !text.contains("catchPanic(") {
                continue;
            }
            seen += 1;
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            if !needs_an_os(&p) && !CATCHES_UNMARKED.contains(&name.as_str()) {
                missing.push(format!("{dir}/{name}.velt"));
            }
        }
    }
    assert!(seen > 0, "no golden calls `catchPanic`");
    assert!(
        missing.is_empty(),
        "these catch a panic, which WebAssembly can't: write `// requires: unwinding` in their first lines: {missing:?}"
    );
}
