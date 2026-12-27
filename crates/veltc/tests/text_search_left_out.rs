//! A program that awaits, or reads a file, and searches no text itself holds no code of std's text
//! search (std/lang/string/search.velt, two_way.velt, half_needle.velt) nor of `split`: some 15,000
//! to 55,000 lines of release IR that nothing in it uses (#7066). What std looks for there, a colon, a
//! 0, a `/`, it finds by the string's bytes: std/lang/hooks/source_site.velt, std/fs/path_arg.velt,
//! std/fs/errors.velt, std/fs/whole/pseudo_path.velt.

mod no_window;
mod test_dir;

const TARGETS: [&str; 4] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

/// Parts of the names of the search's functions, forwards and backwards, and of `split`'s.
const SEARCH: [&str; 7] = [
    "P8two__way",
    "P12half__needle",
    "P12needle__scan",
    "N9unitsFind",
    "N10unitsRfind",
    "N11indexOf",
    "P5split",
];

const AWAITS: &str = "await sleep(1);\nconsole.log(\"slept\");\n";
const READS: &str =
    "import { readFile } from \"velt/fs\";\nconsole.log(await readFile(\"a.txt\"));\n";
const READS_SYNC: &str =
    "import { readFileSync } from \"velt/fs\";\nconsole.log(readFileSync(\"a.txt\"));\n";
/// What the test would see if one of them did search.
const SEARCHES: &str = "console.log(process.argv[0].indexOf(process.argv[1]));\n";

/// The functions of the search that a release build of `src` for `target` compiles.
fn found(src: &str, target: &str) -> Vec<String> {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--release", "--emit", "llvm"])
        .args(["--target", target])
        .current_dir(dir.path())
        .env("VELT_PREBUILT_HOOKS", "0")
        .env_remove("VELT_CPU")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{target}: {err}");
    let ir = String::from_utf8_lossy(&out.stdout);
    let defines = ir.lines().filter(|l| l.starts_with("define "));
    (defines.filter_map(|l| l.split('@').nth(1)?.split('(').next()))
        .filter(|f| SEARCH.iter().any(|s| f.contains(s)))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_program_that_searches_no_text_has_no_search() {
    for target in TARGETS {
        for (what, src) in [
            ("await", AWAITS),
            ("readFile", READS),
            ("readFileSync", READS_SYNC),
        ] {
            assert_eq!(found(src, target), Vec::<String>::new(), "{target}: {what}");
        }
    }
    assert!(
        !found(SEARCHES, TARGETS[0]).is_empty(),
        "the names are the search's"
    );
}

/// The warning of a top-level `await` nothing settles names the file and the line, not the column,
/// whatever the file is called: std takes the column off by the site's bytes.
#[test]
fn the_unsettled_await_is_named_in_any_file() {
    let dir = test_dir::TestDir::new();
    // No file name on Windows holds a colon.
    let file = if cfg!(windows) {
        "é漢 12.velt"
    } else {
        "é漢:12.velt"
    };
    let src = "const { promise } = Promise.withResolvers<void>();\nawait promise;\n";
    std::fs::write(dir.path().join(file), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", file])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let line = err.lines().find(|l| l.starts_with("Warning: Detected"));
    let line = line.unwrap_or_else(|| panic!("no warning: {err}"));
    assert!(line.ends_with(&format!(" {file}:2")), "{line}");
    assert_eq!(out.status.code(), Some(13));
}
