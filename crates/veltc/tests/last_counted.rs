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

/// Builds `src` as `file`, with a build cache in `dir`, and runs it: what it printed, the size of
/// its executable, and the passes its lowering took.
fn build(dir: &Path, file: &str, src: &str) -> (String, u64, usize) {
    let file = dir.join(file).join("main.velt");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, src).unwrap();
    let exe = file.with_extension("exe");
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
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
}

/// A class behind a `Proxy`, then functions held as `any` beside an object written through one,
/// which bring much of std's code for `any`.
const HELD: &str = r#"class Pt { v = 1; }
const pt = new Proxy(new Pt(), { get(t, k) { return k === "v" ? 5 : undefined; } });
console.log("proxy", pt.v);
const hs: Record<string, any> = {};
function reg(n: string, f: any): void { hs[n] = f; }
reg("a", (x: number) => x + 1);
reg("b", { k: [1], self: null });
hs.b.self = hs.b;
console.log("any", hs.a(2), hs.b.self.k.length);
"#;

/// A method called through `any`, whose code then calls the class's others so too.
const CALLED: &str = r#"class C {
  o: any = null;
  n = 0;
  foo(k: number): number { return k > 0 ? (this.o.bar(k - 1) as number) + 1 : 0; }
  bar(k: number): number { return k > 0 ? (this.o.foo(k - 1) as number) + 2 : 0; }
}
const c = new C();
const a: any = c;
c.o = a.n === 0 ? c : null;
console.log(a.n, a.foo(3));
"#;

/// Without the lock nothing asks for the copies of the functions its readers call.
const LOCKED: &str = r#"class Bx { xs = [1]; }
const kept: Bx[] = [];
function keep(b: Bx): Bx { kept.push(b); return b; }
const kb = keep(new Bx());
kb.xs.push(2);
console.log("share", kept[0].xs.length, kept[0] === kb);
class Rw { v = 9; m = new Map<string, number>(); }
const rwl = new RwLock(new Rw());
rwl.write((s) => { s.m.set("a", s.v); });
console.log("rw", rwl.read((s) => s.v + (s.m.get("a") ?? 0)));
"#;

/// An edit that takes the last use of a part of std out leaves the part in one build. The next one
/// starts from nothing: it is what a first build is.
#[test]
fn a_part_of_std_the_program_has_left_stays_for_one_build() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let held = &HELD[..HELD.find("const hs").unwrap()];
    let called = CALLED.replace(", a.foo(3)", "");
    let unlocked = &LOCKED[..LOCKED.find("class Rw").unwrap()];
    let edits = [(HELD, held), (CALLED, &called), (LOCKED, unlocked)];
    for (i, (from, to)) in edits.into_iter().enumerate() {
        let app = format!("app{i}");
        build(dir, &app, from);
        assert_eq!(build(dir, &app, from).2, 1, "it keeps its own start");
        let (printed, large, _) = build(dir, &app, to);
        let (first, size, passes) = build(dir, &format!("new{i}"), to);
        assert_eq!(printed, first);
        // In bytes: how large the rest is depends on the support library's debug information.
        assert!(large > size + 50_000, "{large} for {size}: nothing to end");
        assert_eq!(build(dir, &app, to), (first.clone(), size, passes));
        // And that build leaves a start again.
        assert_eq!(build(dir, &app, to), (first, size, 1));
    }
}

/// Another name read, written and called through `any` is no part of std: the start stays.
#[test]
fn an_edit_that_uses_any_as_before_keeps_the_start() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    build(dir, "app", HELD);
    for name in ["other", "third"] {
        let edited = HELD.replace("self", name);
        build(dir, "app", &edited);
        assert_eq!(build(dir, "app", &edited).2, 1, "{name}");
    }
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
    let mut shared = [false; CLASSES];
    let mut once = 0;
    for step in 0..60 {
        // Each class in turn, in an order that mixes giving and taking away.
        let i = step * 5 % CLASSES;
        shared[i] = !shared[i];
        let src = edited(&shared, step);
        let (edit, first) = std::thread::scope(|s| {
            let edit = s.spawn(|| build(dir, "app", &src));
            // A program of its own for the cache.
            let first = build(dir, &format!("first{step}"), &src);
            (edit.join().unwrap(), first)
        });
        assert_eq!(edit.0, first.0, "step {step}:\n{src}");
        let (size, least) = (edit.1, first.1);
        assert!(size * 100 <= least * 105, "step {step}: {size} for {least}");
        once += usize::from(edit.2 == 1);
    }
    assert!(once >= 30, "{once} of 60 builds lowered the program once");
}
