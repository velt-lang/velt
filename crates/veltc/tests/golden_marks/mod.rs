//! The marks a golden's first lines may carry that the WebAssembly goldens skip it for
//! (tests/wasm_goldens.rs).

use std::path::Path;

/// Whether the golden's first lines say `// requires: unix` or `// requires: windows`, which
/// tests/golden.rs skips on the other OS: WebAssembly is neither (no unwinding, so no
/// `catchPanic`; no POSIX or Win32 functions).
pub fn needs_an_os(file: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    text.lines()
        .take(20)
        .filter_map(|l| l.trim().strip_prefix("// requires:"))
        .flat_map(str::split_whitespace)
        .any(|w| w == "unix" || w == "windows")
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
        ("plain.velt", "console.log(1);\n", false),
    ];
    for (name, text, skipped) in cases {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        assert_eq!(needs_an_os(&p), skipped, "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
