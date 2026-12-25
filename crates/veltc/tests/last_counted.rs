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
    // Edits that share nothing new: what the version before counted stays counted.
    assert_eq!(run(dir, ALONE), ("2\n".into(), 1));
    assert_eq!(run(dir, SHARED), ("1 1\n".into(), 1));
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

/// How many classes the program of [`edited`] has.
const CLASSES: usize = 12;

/// A program in which each class of `shared` is shared by a closure, and one in three by an interface
/// value too; the others are used in place. `Ring` always is, so that every step has std's cycle
/// collector: an edit that takes the last use of it leaves about 70 KB that a first build doesn't
/// have, whatever the program's size (dev-warm-front-end.md), and [`a_chain_of_edits_prints_what_first_builds_print`]
/// asks about the program's own code. `step` is printed.
fn edited(shared: &[bool], step: usize) -> String {
    let mut src = String::from(
        "interface Shape { area(): number; next: Shape | null; }
class Ring implements Shape { next: Shape | null = null; area(): number { return 1; } }\n",
    );
    let mut calls = String::from(
        "const ring = new Ring(); const same: Shape = ring; ring.next = same;
total += ring.next?.area() ?? 0; ring.next = null;\n",
    );
    for (i, &shared) in shared.iter().enumerate() {
        src += &format!(
            "class C{i} implements Shape {{ n: number = {i}; next: Shape | null = null; list: number[] = [{i}];
  area(): number {{ return this.n + this.list.length; }} }}\n"
        );
        calls += &format!("const c{i} = new C{i}();\n");
        calls += &match shared {
            true if i % 3 == 0 => format!(
                "const d{i} = c{i}; const f{i} = () => {{ d{i}.n += 1; }}; f{i}(); c{i}.next = d{i};
const s{i}: Shape = d{i}; total += s{i}.area() + (s{i}.next?.area() ?? 0); c{i}.next = null;\n"
            ),
            true => format!(
                "const d{i} = c{i}; const f{i} = () => {{ d{i}.n += 1; }}; f{i}(); total += c{i}.area();\n"
            ),
            false => format!("c{i}.n += 2; total += c{i}.area();\n"),
        };
    }
    format!("{src}let total = 0;\n{calls}console.log({step}, total);\n")
}

/// Sixty edits, each of which shares a class or no longer does: every build prints what a first
/// build of the same program prints, and its executable stays near that one's size. (The bound is this
/// program's: see [`edited`].)
#[test]
fn a_chain_of_edits_prints_what_first_builds_print() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let build = |file: &Path, src: &str| {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, src).unwrap();
        let exe = file.with_extension("exe");
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("build")
            .arg(file)
            .arg("-o")
            .arg(&exe)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_LOWER_PROFILE", "1")
            .output()
            .unwrap();
        let passes = lowerings(&out);
        let ran = no_window::command(&exe).output().unwrap();
        assert!(ran.status.success(), "{src}");
        let size = std::fs::metadata(&exe).unwrap().len();
        (String::from_utf8(ran.stdout).unwrap(), size, passes)
    };
    let mut shared = [false; CLASSES];
    let mut once = 0;
    for step in 0..60 {
        // Each class in turn, in an order that mixes giving and taking away.
        let i = step * 5 % CLASSES;
        shared[i] = !shared[i];
        let src = edited(&shared, step);
        let (edit, first) = std::thread::scope(|s| {
            let edit = s.spawn(|| build(&dir.join("app/main.velt"), &src));
            // A program of its own for the cache.
            let first = build(&dir.join(format!("first{step}/main.velt")), &src);
            (edit.join().unwrap(), first)
        });
        assert_eq!(edit.0, first.0, "step {step}:\n{src}");
        let (size, least) = (edit.1, first.1);
        assert!(size * 100 <= least * 105, "step {step}: {size} for {least}");
        once += usize::from(edit.2 == 1);
    }
    assert!(once >= 30, "{once} of 60 builds lowered the program once");
}
