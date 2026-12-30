//! `velt dev` starts lowering from the counted types its last start left in the build cache, or the
//! last debug build where there is none (crates/veltc/src/driver/last_counted.rs): the program is
//! lowered once. An entry that doesn't fit costs a pass, never a wrong program or an error.

use std::path::{Path, PathBuf};

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};

/// `Node` is counted for a closure and a second binding, functions are held as `any`, and a map keeps
/// what a `WeakRef` points at: a start from nothing finds these in passes of their own.
const SHARED: &str = r#"class Node { v = 0; next: Node | null = null; on: (() => number)[] = []; }
const a = new Node();
const b = a;
a.on.push(() => { b.v += 1; return b.v; });
b.next = a;
const h: Record<string, any> = { f: (x: number) => x + 1, l: [1, { k: 2 }] };
h["a"] = a;
const w = new WeakRef(a);
const m = new Map<string, any>([["x", h]]);
console.log(a.on[0](), w.deref()?.next?.v, h["f"](2), JSON.stringify(h["l"]), m.get("x").a.v);
"#;

/// [`SHARED`] after an edit: nothing of it is left but `Node`.
const ALONE: &str = "class Node { v = 0; next: Node | null = null; on: (() => number)[] = []; }
const a = new Node();
a.v += 2;
console.log(a.v);
";

/// Another program.
const OTHER: &str = r#"type Item = { id: number; tags: string[] };
class Store { items: Item[] = []; first(): Item | undefined { return this.items[0]; } }
const s = new Store();
s.items.push({ id: 1, tags: ["a"] });
const kept = s.first();
kept?.tags.push("b");
const all: unknown[] = [s, kept, "end"];
console.log(s.items[0].tags.join(), all.length, all[2]);
"#;

/// Runs `velt <args> main.velt` in `dir`, whose program is `src`: what it printed, and how often each
/// passed over the program.
fn run(dir: &Path, args: &[&str], src: &str) -> (String, usize) {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .arg("main.velt")
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_LOWER_PROFILE", "1")
        // The program's lowering alone, not that of std's hooks.
        .env("VELT_PREBUILT_HOOKS", "0")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let pass = |l: &&str| l.starts_with("velt-lower: pass ") && l.contains(" blocks, ");
    let passes = err.lines().filter(pass).count();
    (String::from_utf8_lossy(&out.stdout).into_owned(), passes)
}

/// `velt dev`'s process of one version, without the one that watches: it ends with the program.
const DEV: &[&str] = &["dev", "--host"];

fn dev(dir: &Path, src: &str) -> (String, usize) {
    run(dir, DEV, src)
}

/// The contents of the files of the cache's `counted` entries, by path.
fn entries(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut dirs = vec![root.to_path_buf()];
    let mut found = vec![];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let path = e.unwrap().path();
            match path.is_dir() {
                true => dirs.push(path),
                false if d.components().any(|c| c.as_os_str() == "counted") => {
                    let text = std::fs::read(&path).unwrap();
                    // (A lock is empty.)
                    if !text.is_empty() {
                        found.push((path, text));
                    }
                }
                false => {}
            }
        }
    }
    found.sort();
    found
}

const SHARED_SAYS: &str = "1 1 3 [1,{\"k\":2}] 1\n";

#[test]
fn a_second_start_lowers_the_program_once() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let (printed, first) = dev(dir, SHARED);
    assert_eq!(printed, SHARED_SAYS);
    assert!(first >= 2, "a first start finds the counted types: {first}");
    assert_eq!(dev(dir, SHARED), (SHARED_SAYS.into(), 1));
    // From an older version's: what that counted stays counted.
    assert_eq!(dev(dir, ALONE).0, "2\n");
    assert_eq!(dev(dir, SHARED).0, SHARED_SAYS);
    assert_eq!(dev(dir, SHARED), (SHARED_SAYS.into(), 1));
    // From another program's, in the same file.
    let other = dev(dir, OTHER).0;
    assert_eq!(other, "a,b 3 end\n");
    assert_eq!(dev(dir, SHARED).0, SHARED_SAYS);
}

#[test]
fn a_start_from_a_damaged_entry_is_a_first_start() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let first = dev(dir, SHARED);
    for (path, text) in entries(&dir.join("cache")) {
        for cut in [0, text.len() / 2, text.len() - 1] {
            std::fs::write(&path, &text[..cut]).unwrap();
            let again = dev(dir, SHARED);
            assert_eq!(again.0, SHARED_SAYS, "{} cut at {cut}", path.display());
            assert!(again.1 <= first.1);
        }
    }
}

/// The first start begins with what a build left. A build takes nothing of what `velt dev` left,
/// which counts more: its program is that of a build in a project where nobody ran `velt dev`.
#[test]
fn a_build_and_velt_dev_have_an_entry_each() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    const BUILD: &[&str] = &["run"];
    let from_nothing = dev(dir, SHARED).1;
    let (printed, first) = run(dir, BUILD, SHARED);
    assert_eq!(printed, SHARED_SAYS);
    assert!(first >= 2, "a first build all the same: {first}");
    assert_eq!(run(dir, BUILD, SHARED), (SHARED_SAYS.into(), 1));
    assert_eq!(dev(dir, SHARED), (SHARED_SAYS.into(), 1));

    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    run(dir, BUILD, SHARED);
    let (printed, passes) = dev(dir, SHARED);
    assert_eq!(printed, SHARED_SAYS);
    assert!(passes < from_nothing, "{passes} for {from_nothing}");
    assert_eq!(dev(dir, SHARED), (SHARED_SAYS.into(), 1));
}

/// A class that only the version before held weakly stays weak-capable, as its live objects are: an
/// edit that drops one of two `WeakRef`s is swapped in where it lowers the whole program too, as a new
/// function has it do.
#[test]
fn an_edit_that_drops_a_weak_ref_is_swapped_in() {
    let program = |body: &str, more: &str| {
        format!(
            "class Config {{ n = 1; }}
class Other {{ n = 2; }}
const c = new Config();
const o = new Other();
function held(): string {{ {body} }}
async function main() {{
  let last = \"\";
  while (true) {{
    const now = held();
    if (now !== last) console.log(now);
    last = now;
    await sleep(1);
  }}
}}
{more}"
        )
    };
    let both = "const a = new WeakRef(c); const b = new WeakRef(o); return `a${a.deref()?.n}${b.deref()?.n}`;";
    let one = "const b = new WeakRef(o); return `b${b.deref()?.n}${c.n}`;";
    let dir = test_dir::TestDir::new();
    let one = program(one, "function added(): number { return 1; }\n");
    let said = edited(dir.path(), (&program(both, ""), "a12"), (&one, "b21"));
    let bad = ["restarted", "is not the cold one"];
    let bad = said.iter().find(|l| bad.iter().any(|b| l.contains(b)));
    assert!(bad.is_none(), "{bad:?}:\n{}", said.join("\n"));
}

/// Runs the first of two versions of `dir`'s program in `velt dev`, each with the line it prints, then
/// the other in its place: what was said of the edit.
fn edited(dir: &Path, first: (&str, &str), then: (&str, &str)) -> Vec<String> {
    let main = dir.join("main.velt");
    std::fs::write(&main, first.0).unwrap();
    let cache = dir.join("cache").to_string_lossy().into_owned();
    let env = [
        ("VELT_DEV_VERIFY", "1"),
        ("VELT_PREBUILT_HOOKS", "0"),
        ("VELT_BUILD_CACHE", cache.as_str()),
    ];
    let dev = Dev::start_with_env(dir, &["-v"], &env);
    dev.wait_stdout(Mark::default(), first.1)
        .unwrap_or_else(|e| panic!("{e}"));
    let mark = dev.mark();
    let beside = main.with_extension("tmp");
    std::fs::write(&beside, then.0).unwrap();
    std::fs::rename(&beside, &main).unwrap();
    dev.wait_stdout(mark, then.1)
        .unwrap_or_else(|e| panic!("{e}"));
    // The program prints before what became of the edit is told.
    dev.wait_stderr_any(mark, &["velt dev: hot-swapped", "velt dev: restarted"])
        .unwrap_or_else(|e| panic!("{e}"));
    dev.stderr_since(mark)
}

/// The first start in a checkout begins with what the program counted in another one, here a class that this
/// version doesn't share. A restart after it hands its version over: that is the one the sources give.
#[test]
fn a_start_from_another_checkout_hands_a_right_version_over() {
    let program = |shared: &str, text: &str| {
        format!(
            "class Spare {{ n: number = 0; }}
class Node {{ v = 0; }}
async function main() {{
  const a = new Node();
  const b = a;
  const bump = () => {{ b.v += 1; }};
  bump();
{shared}  console.log(\"{text}\", a.v, new Spare().n);
  while (true) await sleep(10);
}}
main();
"
        )
    };
    let shared = "  const s = new Spare();\n  const more = () => { s.n += 1; };\n  more();
  console.log([s, s].length);\n";
    let dir = test_dir::TestDir::new();
    let cache = dir.path().join("cache").to_string_lossy().into_owned();
    let env = [
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_PREBUILT_HOOKS", "0"),
        ("VELT_LOWER_PROFILE", "1"),
    ];
    let start = |name: &str, text: &str| {
        let at = dir.path().join(name);
        std::fs::create_dir_all(at.join("src")).unwrap();
        let manifest = "export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n";
        std::fs::write(at.join("package.velt"), manifest).unwrap();
        std::fs::write(at.join("src/main.velt"), text).unwrap();
        let dev = Dev::start_of(&at, "src/main.velt", &["-v"], &env);
        let started = dev.wait_stderr(Mark::default(), "velt dev: started");
        started.unwrap_or_else(|e| panic!("{e}"));
        let said = dev.stderr_since(Mark::default());
        let pass = |l: &&String| l.starts_with("velt-lower: pass ") && l.contains(" blocks, ");
        (dev, said.iter().filter(pass).count())
    };
    let (first, passes) = start("first", &program(shared, "one"));
    assert!(
        passes >= 2,
        "a first start finds the counted types: {passes}"
    );
    drop(first);
    let (dev, passes) = start("second", &program("", "one"));
    assert_eq!(passes, 1, "it starts from the other checkout's");
    for text in ["two", "three"] {
        let mark = dev.mark();
        let main = dir.path().join("second/src/main.velt");
        let beside = main.with_extension("tmp");
        std::fs::write(&beside, program("", text)).unwrap();
        std::fs::rename(&beside, &main).unwrap();
        let checked = dev.wait_stderr(mark, "velt dev: the version handed over is checked");
        checked.unwrap_or_else(|e| panic!("{e}"));
        dev.wait_stdout(mark, &format!("{text} 1 0"))
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let said = dev.stderr_since(Mark::default());
    let unlike = "did not match its sources";
    assert!(!said.iter().any(|l| l.contains(unlike)), "{said:?}");
}
