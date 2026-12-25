//! A debug build starts lowering from the counted types its last build left in the build cache
//! (crates/veltc/src/driver/last_counted.rs): the program is then lowered once. An entry that
//! doesn't fit costs a pass, never a wrong program or an error.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

/// `Node` is shared by a closure and a second binding: counted, which a first build finds in its
/// first pass.
const SHARED: &str = "class Node { v: number = 0; next: Node | null = null; }
const a = new Node();
const b = a;
const bump = () => { b.v += 1; };
bump();
a.next = new Node();
console.log(a.v, b.v);
";

/// [`SHARED`] after an edit: nothing shares a `Node`.
const ALONE: &str = "class Node { v: number = 0; next: Node | null = null; }
const a = new Node();
a.v += 2;
console.log(a.v);
";

/// Builds and runs `src` as `dir`'s program: what it printed, and the passes its lowering took.
fn run(dir: &Path, src: &str) -> (String, usize) {
    let file = dir.join("main.velt");
    std::fs::write(&file, src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("run")
        .arg(&file)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        // The build of an unchanged program is what is asked about.
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_LOWER_PROFILE", "1")
        .output()
        .unwrap();
    let passes = lowerings(&out);
    (String::from_utf8_lossy(&out.stdout).into_owned(), passes)
}

/// How often the successful build `out` lowered its program (`VELT_LOWER_PROFILE`).
fn lowerings(out: &Output) -> usize {
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let pass = |l: &&str| l.starts_with("velt-lower: pass ") && l.contains(" blocks, ");
    err.lines().filter(pass).count()
}

/// The files of the cache's `counted` entries.
fn entries(root: &Path) -> Vec<std::path::PathBuf> {
    let mut dirs = vec![root.to_path_buf()];
    let mut found = vec![];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let path = e.unwrap().path();
            match path.is_dir() {
                true => dirs.push(path),
                false if d.components().any(|c| c.as_os_str() == "counted") => found.push(path),
                false => {}
            }
        }
    }
    found
}

#[test]
fn a_second_debug_build_lowers_the_program_once() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let (printed, first) = run(dir, SHARED);
    assert_eq!(printed, "1 1\n");
    assert!(first >= 2, "a first build finds the counted types: {first}");
    assert_eq!(run(dir, SHARED), ("1 1\n".into(), 1));
    // An edit that counts less: the pass tells, and the program is lowered as a first build's.
    let (printed, passes) = run(dir, ALONE);
    assert_eq!(printed, "2\n");
    assert!(passes >= 2, "Node is no longer counted: {passes}");
    // And one that counts more: the first pass finds it.
    let (printed, passes) = run(dir, SHARED);
    assert_eq!(printed, "1 1\n");
    assert!(passes >= 2, "Node is counted: {passes}");
    assert_eq!(run(dir, SHARED).1, 1);
}

#[test]
fn a_damaged_entry_costs_a_pass_and_is_replaced() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let (_, first) = run(dir, SHARED);
    assert_eq!(run(dir, SHARED).1, 1);
    let files = entries(&dir.join("cache"));
    assert!(!files.is_empty(), "the build left its counted types");
    for f in files {
        let mut bytes = std::fs::read(&f).unwrap();
        bytes.iter_mut().for_each(|b| *b ^= 0x55);
        std::fs::write(&f, bytes).unwrap();
    }
    assert_eq!(run(dir, SHARED), ("1 1\n".into(), first));
    assert_eq!(run(dir, SHARED), ("1 1\n".into(), 1));
}

/// A server's program has types that only lowering makes, and several with one name (an `Option`
/// of a type and of the checker's twin of it): its second build finds each.
#[test]
fn a_second_build_of_a_server_lowers_it_once() {
    let dir = test_dir::TestDir::new();
    let hello = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/http_hello.velt"
    );
    let passes = || {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", hello, "-o"])
            .arg(dir.path().join("hello"))
            .env("VELT_BUILD_CACHE", dir.path().join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_LOWER_PROFILE", "1")
            .output()
            .unwrap();
        lowerings(&out)
    };
    assert!(passes() >= 2, "a first build finds the counted types");
    assert_eq!(passes(), 1);
}
