//! What the trace glue looks through (the closures a function value may be, the classes and the
//! implementations that have a table) is asked once every other function of a pass is built
//! (velt_vir `lower/late_answers/traces.rs`): an edit that adds a closure lowers the program once.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

/// How often the successful build `out` lowered its program (`VELT_LOWER_PROFILE`).
fn lowerings(out: &Output) -> usize {
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let pass = |l: &&str| l.starts_with("velt-lower: pass ") && l.contains(" blocks, ");
    err.lines().filter(pass).count()
}

/// Builds `src` as `file`, with a build cache in `dir`, and runs it: what it printed, and the
/// passes its lowering took.
fn build(dir: &Path, file: &str, src: &str) -> (String, usize) {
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
    // The checking allocator: a block used after its last reference ends the program.
    let ran = no_window::command(&exe)
        .env("VELT_DEBUG_ALLOC", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(
        ran.status.success(),
        "{file:?}, {passes} passes:\n{err}{src}"
    );
    (String::from_utf8(ran.stdout).unwrap(), passes)
}

/// The object [`build`] made: beside the executable, `main.exe.o`, on Windows `main.obj`.
fn object(dir: &Path, app: &str) -> Vec<u8> {
    let named = ["main.exe.o", "main.obj"].map(|n| dir.join(app).join(n));
    std::fs::read(named.iter().find(|p| p.exists()).unwrap()).unwrap()
}

/// Objects that form cycles, which a collection looks for through closures, through the classes below
/// `Item` and through an interface's implementations.
const TRACED: &str = r#"interface Seen { seen(): number; }
class Item {
  others: Item[] = [];
  on: (() => number)[] = [];
  by: Seen | null = null;
  n = 1;
}
class Large extends Item { more: Item | null = null; }
class Eye implements Seen {
  constructor(public of: Item) {}
  seen(): number { return this.of.n; }
}
function ring(n: number): Item {
  const a = new Item();
  const b = new Large();
  a.n = n;
  a.others.push(b);
  b.more = a;
  a.on.push(() => b.n + a.n);
  a.by = new Eye(a);
  return a;
}
function look(a: Item): number {
  let sum = 0;
  for (const f of a.on) sum += f();
  return sum + (a.by?.seen() ?? 0);
}
let total = 0;
for (let i = 0; i < 2000; i++) total += look(ring(i));
console.log("total", total);
"#;

/// What the trace glue looks through is asked once every other function of the pass is built, so an
/// edit that adds a closure or a class lowers the program once, as one of a text or a line does. An
/// implementation it adds is one more to count, which takes a pass. Each gives a first build's code, and
/// so does the build after it.
#[test]
fn an_edit_that_adds_a_closure_a_collection_looks_through_takes_one_pass() {
    let closure = (
        "  a.by = new",
        "  a.on.push(() => b.others.length + n);\n  a.by = new",
    );
    let class = (
        "function ring",
        "class Wide extends Large { also: Item[] = []; }\nfunction wide(a: Item): Item {\n  const w = new Wide();\n  w.also.push(a);\n  a.others.push(w);\n  return a;\n}\nfunction ring",
    );
    let implementation = (
        "function ring",
        "class Blind implements Seen {\n  constructor(public near: Item) {}\n  seen(): number { return this.near.others.length; }\n}\nfunction ring",
    );
    let edits: [(&str, &[(&str, &str)]); 5] = [
        ("a text", &[("\"total\"", "\"in all\"")]),
        ("a line", &[("  a.n = n;", "  a.n = n;\n  b.n = n * 3;")]),
        ("a closure", &[closure]),
        (
            "a class",
            &[class, ("look(ring(i))", "look(wide(ring(i)))")],
        ),
        (
            "an implementation",
            &[
                implementation,
                ("new Eye(a)", "n % 2 ? new Eye(a) : new Blind(b)"),
            ],
        ),
    ];
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    std::thread::scope(|s| {
        for (i, (what, edits)) in edits.into_iter().enumerate() {
            s.spawn(move || {
                // A cache of its own.
                let dir = &dir.join(i.to_string());
                let mut src = TRACED.to_string();
                for (from, to) in edits {
                    assert!(src.contains(from), "{from}");
                    src = src.replace(from, to);
                }
                let first = build(dir, "app", &src).0;
                let code = object(dir, "app");
                std::fs::remove_dir_all(dir.join("cache")).unwrap();
                assert!(build(dir, "app", TRACED).1 >= 2, "a first build");
                let (printed, passes) = build(dir, "app", &src);
                assert_eq!(printed, first, "{what}");
                assert!(object(dir, "app") == code, "{what}: another code");
                let counts_more = i == 4;
                assert_eq!(passes, 1 + usize::from(counts_more), "{what}");
                build(dir, "app", &src);
                assert!(
                    object(dir, "app") == code,
                    "{what}: another code, built again"
                );
            });
        }
    });
}

/// The first closure that holds an object makes a function value something the glue visits, which
/// code built earlier in the pass was told it is not: another pass follows.
#[test]
fn an_edit_that_adds_the_first_closure_holding_an_object_is_seen() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let before = TRACED.replace("() => b.n + a.n", "() => 1");
    build(dir, "app", &before);
    let (printed, ..) = build(dir, "app", TRACED);
    assert_eq!(printed, build(dir, "new", TRACED).0);
}

/// Building the glue makes closures here itself, the converters of an object's view that are functions:
/// it is built again with them, in the same pass. Each pass would find them anew else.
#[test]
fn glue_that_makes_closures_is_built_again_in_its_pass() {
    let golden = "../../tests/golden/lang/any_fn_members_proxy.velt";
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join(golden);
    let src = std::fs::read_to_string(src).unwrap();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let (printed, passes) = build(dir, "app", &src);
    assert_eq!(passes, 3);
    let code = object(dir, "app");
    assert_eq!(build(dir, "app", &src), (printed, 1));
    assert!(object(dir, "app") == code, "another code");
}

/// A server, whose classes are the package's and std's, checked whole and by std's unit.
#[test]
fn an_edited_server_is_lowered_once_also_by_the_unit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let hello = std::fs::read_to_string(root.join("examples/http_hello.velt")).unwrap();
    let main = "async function main() {";
    let closure = "\n  const three = [1, 2].map((n) => n * 3);\n  console.log(three.length);";
    let edits = [
        hello.replace("Hello", "Hallo"),
        hello.replace(main, &format!("{main}{closure}")),
    ];
    // Relative: the path of a package on Windows has backslashes.
    let package = r#"import type { Package } from "velt/package";
export const pkg: Package = {
  name: "edited", version: "0.0.0",
  dependencies: { "velt/net/http/server": { path: "./http-server" } },
};
"#;
    for units in ["off", "always"] {
        let dir = test_dir::TestDir::new();
        let dir = dir.path();
        copy(&root.join("packages/http-server"), &dir.join("http-server"));
        std::fs::write(dir.join("package.velt"), package).unwrap();
        let passes = |src: &str| {
            std::fs::write(dir.join("main.velt"), src).unwrap();
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .args(["build", "main.velt", "-o", "server"])
                .current_dir(dir)
                .env("VELT_UNITS", units)
                .env("VELT_BUILD_CACHE", dir.join("cache"))
                .env("VELT_BUILD_STAMP", "off")
                .env("VELT_LOWER_PROFILE", "1")
                .output()
                .unwrap();
            lowerings(&out)
        };
        assert!(passes(&hello) >= 2, "a first build");
        for (edit, src) in edits.iter().enumerate() {
            assert_eq!(passes(src), 1, "edit {edit}, units {units}");
        }
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        match e.file_type().unwrap().is_dir() {
            true => copy(&e.path(), &to.join(e.file_name())),
            false => _ = std::fs::copy(e.path(), to.join(e.file_name())).unwrap(),
        }
    }
}
