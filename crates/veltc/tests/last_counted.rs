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
        // Its own `target/velt`: a program in no package is built below the current directory.
        .current_dir(dir)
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

/// The version before had no proxy of `Theme`, and left out the constant that reads a field of one: from what
/// it counted, the next one still finds that the handler is asked.
#[test]
fn a_constant_nothing_reads_is_made_once_its_class_has_a_proxy() {
    let of = |theme: &str| {
        format!(
            "class Theme {{ size: number = 1; }}
class Seen {{ n: number = 1; }}
function watched<T>(x: any): T {{
  return new Proxy(x, {{ get(t: any, k: any): any {{ console.log(\"asked for\", String(k)); return t[k]; }} }}) as T;
}}
const seen = watched<Seen>(new Seen());
const theme = {theme};
const unread = theme.size;
console.log(seen.n);
"
        )
    };
    let (plain, proxy) = (of("new Theme()"), of("watched<Theme>(new Theme())"));
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    for _ in 0..2 {
        assert_eq!(run(dir, &plain).0, "asked for n\n1\n");
        assert_eq!(run(dir, &proxy).0, "asked for size\nasked for n\n1\n");
    }
}

/// Nothing of it is counted, and nothing observes its `await` steps: a first build finds that in a
/// second pass.
#[test]
fn a_program_that_counts_nothing_starts_without_its_await_steps() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let src = "async function main(): Promise<void> {
  await sleep(0);
  console.log(\"done\");
}\n";
    assert_eq!(run(dir, src), ("done\n".into(), 2));
    assert_eq!(run(dir, src), ("done\n".into(), 1));
    // An edit that observes them: the program is lowered with the steps.
    let seen = src.replace(
        "await sleep(0);",
        "Promise.resolve().then(() => console.log(1)); await null;",
    );
    let first = run(test_dir::TestDir::new().path(), &seen).0;
    assert_eq!(run(dir, &seen).0, first);
    assert_eq!(run(dir, src).0, "done\n");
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
/// of a type and of the checker's twin of it): its second build finds each. In the second program a
/// cycle collection looks into `any` values and into no class.
#[test]
fn a_second_build_of_a_server_lowers_it_once() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    for program in [
        "examples/http_hello.velt",
        "tests/golden/std/http_server/http_server.velt",
    ] {
        let dir = test_dir::TestDir::new();
        let passes = || {
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .arg("build")
                .arg(Path::new(root).join(program))
                .arg("-o")
                .arg(dir.path().join("server"))
                .env("VELT_BUILD_CACHE", dir.path().join("cache"))
                .env("VELT_BUILD_STAMP", "off")
                .env("VELT_LOWER_PROFILE", "1")
                .output()
                .unwrap();
            lowerings(&out)
        };
        assert!(passes() >= 2, "a first build finds the counted types");
        assert_eq!(passes(), 1, "{program}");
    }
}

/// A program that makes a closure to watch in another task (velt_vir `glue/closure_left.rs`) and
/// has no cycle collector: what its trace glue looks into is taken from the last build too.
#[test]
fn a_second_build_of_a_program_with_watched_closures_lowers_it_once() {
    let program = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/std/promise_combinators_order_root.velt"
    );
    let src = std::fs::read_to_string(program).unwrap();
    let dir = test_dir::TestDir::new();
    let (printed, first) = run(dir.path(), &src);
    assert!(first >= 2, "a first build finds the closures: {first}");
    assert_eq!(run(dir.path(), &src), (printed, 1));
}

/// After an edit that leaves the program without a watched closure, nothing is kept for them: a class's
/// table would have a function nobody calls for as long as builds start from one another.
#[test]
fn a_program_that_left_its_watched_closures_keeps_nothing_for_them() {
    let program = |end: &str| {
        format!(
            "async function twice(f: () => Promise<void>): Promise<void> {{
  await Promise.all([f(), f()]);
}}
async function counts(): Promise<number> {{
  let n = 0;
  await twice(async () => {{ await yieldNow(); n += 1; }});
  return n;
}}
class Leaf {{ v = 1; }}
class Base {{ say(): number {{ return 1; }} }}
class Sub extends Base {{
  constructor(public leaf: Leaf) {{ super(); }}
  override say(): number {{ return this.leaf.v; }}
}}
async function main() {{
  const leaf = new Leaf();
  const all: Base[] = [new Base(), new Sub(leaf), new Sub(leaf)];
  const same = all[1];
  leaf.v = 3;
  for (const b of all) console.log(b.say());
  console.log(same.say());
  console.log({end});
}}
"
        )
    };
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let (with, without) = (program("await counts()"), program("\"end\""));
    assert_eq!(run(dir, &with).0, "1\n3\n3\n3\n2\n");
    // The pass after the edit finds that nothing is watched, which is another program.
    assert_eq!(run(dir, &without), ("1\n3\n3\n3\nend\n".into(), 2));
    assert_eq!(run(dir, &without).1, 1);
}

/// The second build of a program gives the code of its first, byte for byte: its functions in one order
/// (std's instances that are looked for by a list), and no type counted that the first build held in
/// place (accessors in object literals, in a program with weak references to any object).
#[test]
fn a_second_build_gives_the_code_of_the_first() {
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    for program in [
        "any_array_pattern_iterates",
        "literal_accessor_contexts",
        "literal_accessors_as_data",
    ] {
        let dir = test_dir::TestDir::new();
        let object = || {
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .arg("build")
                .arg(goldens.join(program).with_extension("velt"))
                .arg("-o")
                .arg(dir.path().join("out"))
                .env("VELT_BUILD_CACHE", dir.path().join("cache"))
                .env("VELT_BUILD_STAMP", "off")
                .env("VELT_LOWER_PROFILE", "1")
                .output()
                .unwrap();
            lowerings(&out);
            let object = if cfg!(windows) { "out.obj" } else { "out.o" };
            std::fs::read(dir.path().join(object)).unwrap()
        };
        let first = object();
        assert!(object() == first, "{program}: another code");
    }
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
        // In bytes: how large the rest is depends on the support library's debug information. The
        // code the edits leave is 580,000, 140,000 and 31,000 bytes, and on Windows the program
        // grows by the code alone: its symbols and debug information stand beside it.
        assert!(large > size + 20_000, "{large} for {size}: nothing to end");
        assert_eq!(build(dir, &app, to), (first.clone(), size, passes));
        // And that build leaves a start again.
        assert_eq!(build(dir, &app, to), (first, size, 1));
    }
}

/// Programs that hold a value of std's as `any`, and what each prints. Std's code for one (`stdUsed`) calls
/// more of std than a program without it has.
const HELD_OF_STD: &[(&str, &str)] = &[
    ("7", "7"),
    ("new Date(NaN)", "Invalid Date"),
    ("new Map([[1, 2]])", "[object Map]"),
    ("/a+/g", "/a+/g"),
    ("BigInt(1)", "1"),
];

/// An edit takes the last use of a part of std out, which the last build said is used: the check left the part's
/// code out, and no code of the program is made from it. The compiler checks here what a released one does
/// (`VELT_LIVE_CHECK`), which built that code, whose calls had nothing to link to.
#[test]
fn a_program_that_left_a_part_of_std_starts_without_it() {
    std::thread::scope(|s| {
        for (part, printed) in &HELD_OF_STD[1..] {
            s.spawn(move || {
                let dir = test_dir::TestDir::new();
                let file = dir.path().join("main.velt");
                for (value, prints) in [(*part, *printed), HELD_OF_STD[0], (*part, *printed)] {
                    let src = format!("const x: any = {value};\nconsole.log(`${{x}}`);\n");
                    std::fs::write(&file, src).unwrap();
                    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                        .arg("run")
                        .arg(&file)
                        // Its own `target/velt`: the programs of the other threads are `main` too.
                        .current_dir(dir.path())
                        .env("VELT_BUILD_CACHE", dir.path().join("cache"))
                        .env("VELT_BUILD_STAMP", "off")
                        .env("VELT_LOWER_PROFILE", "1")
                        .env("VELT_LIVE_CHECK", "0")
                        // As a program of this size is built, in a debug compiler too.
                        .env("VELT_UNITS", "0")
                        .output()
                        .unwrap();
                    let err = String::from_utf8_lossy(&out.stderr);
                    assert!(out.status.success(), "{part}, now {value}: {err}");
                    assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), prints);
                    assert!(!err.contains("without its start"), "{part}, now {value}");
                }
            });
        }
    });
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

/// An object literal seen through `Partial`, whose method's code is `body`: a struct where it doesn't
/// use `this`, a class where it does, and both are "a `Ctx` literal".
fn literal(name: &str, body: &str) -> String {
    format!(
        "const {name}: Ctx = {{ n: 1, locals: {{ a: 1 }}, status(code) {{ {body} }} }};
console.log(use({name}), seen === {name}, {name}.n);\n"
    )
}

/// What [`literal`] needs, and what follows it: the cycle collector goes through what it left.
fn with_literals(literals: &[String]) -> String {
    format!(
        "import {{ cycles }} from \"velt/mem\";
interface Ctx {{ n: number; readonly locals: Record<string, unknown>; status(code: number): number; }}
let seen: unknown = null;
function use(p: Partial<Ctx>): number {{ seen = p; return p.status?.(3) ?? -1; }}
function run(): void {{
{}}}
for (let i = 0; i < 3; i++) {{ run(); cycles.collect(); }}\n",
        literals.concat()
    )
}

const PLAIN: &str = "return code * 2;";
const OWN: &str = "this.n += code; return this.n;";

/// Two literals of one interface, a struct and a class: the second build counts each as the first
/// did, and lowers the program once.
#[test]
fn literals_of_one_interface_are_counted_each_as_its_kind() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    for (app, bodies) in [("ab", [PLAIN, OWN]), ("ba", [OWN, PLAIN])] {
        let src = with_literals(&[literal("one", bodies[0]), literal("two", bodies[1])]);
        let first = build(dir, app, &src);
        assert!(
            first.0.contains("true 4") && first.0.contains("true 1"),
            "{}",
            first.0
        );
        for _ in 0..2 {
            assert_eq!(
                build(dir, app, &src),
                (first.0.clone(), first.1, 1),
                "{app}"
            );
        }
    }
}

/// An edit after which the literal is a class, and the edit back: what the build before counted
/// under its name is of the other kind.
#[test]
fn an_edit_that_changes_what_a_literal_is_prints_what_a_first_build_prints() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let versions = [PLAIN, OWN].map(|body| with_literals(&[literal("one", body)]));
    let first: Vec<String> = (versions.iter().enumerate())
        .map(|(i, src)| build(dir, &format!("first{i}"), src).0)
        .collect();
    for i in [0, 1, 0, 1, 1, 0, 0] {
        assert_eq!(build(dir, "app", &versions[i]).0, first[i]);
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

/// The object [`build`] made: beside the executable, `main.exe.o`, on Windows `main.obj`.
fn object(dir: &Path, app: &str) -> Vec<u8> {
    let named = ["main.exe.o", "main.obj"].map(|n| dir.join(app).join(n));
    std::fs::read(named.iter().find(|p| p.exists()).unwrap()).unwrap()
}

/// What the version before had more: a cycle a closure is on, functions and objects held as `any`, a
/// record, a map in a lock.
const MORE: &str = r#"
class Extra {
  n = 1;
  next: Extra | null = null;
  on: (() => number)[] = [];
  held = new Map<string, any>();
}
function extra(): void {
  const a = new Extra();
  const b = a;
  b.next = a;
  a.on.push(() => b.n + a.n);
  const h: Record<string, any> = { f: (x: number) => x + 1, l: [1, { k: 2 }] };
  h["a"] = a;
  a.held.set("x", h);
  const w: any = a;
  w.n = 3;
  const lock = new RwLock(new Map<string, number>());
  lock.write((s) => { s.set("a", 1); });
  console.log(h["f"](2), w.next.n, lock.read((s) => s.get("a") ?? 0), JSON.stringify(h["l"]), a.on[0]());
}
if (process.argv.length > 100) extra();
"#;

/// Programs built with the counted types of another version, which had more ([`MORE`]): each prints what
/// its first build prints, and the build after that is a first build's code.
#[test]
fn programs_built_after_another_version_print_what_first_builds_print() {
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let programs = [
        "lang/as_generic_member",
        "lang/object_accessor_run_time_key",
        "lang/promise_settled_borrowed_values",
        "lang/recursive_alias_cycles",
        "lang/symbols",
        "std/any_string_patterns",
        "std/url_dotdot_empty_path",
    ];
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    std::thread::scope(|s| {
        for (i, program) in programs.into_iter().enumerate() {
            let src =
                std::fs::read_to_string(goldens.join(program).with_extension("velt")).unwrap();
            s.spawn(move || {
                // At one path, which the code has.
                let app = format!("app{i}");
                let first = build(dir, &app, &src).0;
                let code = object(dir, &app);
                build(dir, &app, &format!("{src}{MORE}"));
                assert_eq!(build(dir, &app, &src).0, first, "{program}");
                assert_eq!(build(dir, &app, &src).0, first, "{program}");
                assert!(object(dir, &app) == code, "{program}: another code");
            });
        }
    });
}
