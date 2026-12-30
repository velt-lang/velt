//! Programs whose only error is one that lowering writes by itself (a member of `undefined`, a value
//! that isn't of the type of its assertion, a record without a text): none has a `throw` the check
//! could go by when it leaves out std's code for errors (velt_sema `lazy_std`). Each is compiled for
//! this machine and for WebAssembly, on a host with files and in a browser.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

mod no_window;
mod test_dir;

/// A record without a prototype.
const BARE: &str = "const d: Record<string, number> = Object.create(null);\n";
/// An `any` that is an object, one that is no object, and one that is nothing.
const OBJECT: &str = "const a: any = { n: 1 };\n";
const NUMBER: &str = "const a: any = 5;\n";
const NOTHING: &str = "const a: any = undefined;\n";

const PROGRAMS: &[(&str, &str, &str)] = &[
    ("record_string", BARE, "console.log(String(d));"),
    ("record_template", BARE, "console.log(`<${d}>`);"),
    ("record_plus", BARE, "console.log(\"x\" + d);"),
    ("record_join", BARE, "console.log([d].join());"),
    (
        "record_generic",
        BARE,
        "function show<T>(x: T): string { return `${x}`; }\nconsole.log(show(d));",
    ),
    (
        "record_nested",
        BARE,
        "const m = [{ r: d }];\nconsole.log(String(m.map((x) => x.r)));",
    ),
    (
        "record_union",
        "interface S { a: number }\nconst d: Record<string, S> = Object.create(null);\n",
        "function f(x: S | Record<string, S>): string { return String(x); }\nconsole.log(f(d));",
    ),
    ("record_any", "const d: any = Object.create(null);\n", "console.log(`${d}`);"),
    (
        "symbol_generic",
        "function show<T>(x: T): string { return `${x}`; }\n",
        "console.log(show(Symbol(\"a\")));",
    ),
    ("symbol_join", "", "console.log([Symbol(\"a\")].join());"),
    ("symbol_any", "const s: any = Symbol(\"a\");\n", "console.log(`${s}`);"),
    ("call", OBJECT, "a.foo();"),
    ("new", NUMBER, "console.log(new a());"),
    ("read", NOTHING, "console.log(a.b);"),
    ("destructure", NOTHING, "const { x } = a;\nconsole.log(x);"),
    ("write", NOTHING, "a.b = 1;"),
    ("write_key", NOTHING, "const k = \"b\" + String(Date.now());\na[k] = 1;"),
    ("write_proto", OBJECT, "const k = Date.now() > 0 ? \"__proto__\" : \"n\";\na[k] = 5;"),
    ("in", NUMBER, "console.log(\"x\" in a);"),
    ("iterate", NUMBER, "for (const x of a) console.log(x);"),
    ("spread", NUMBER, "console.log([...a]);"),
    ("string_of_number", NUMBER, "const s: string = a;\nconsole.log(s.length);"),
    (
        "list_of_numbers",
        "const a: any = [1, \"x\"];\n",
        "const s: number[] = a;\nconsole.log(s[0] + s[1]);",
    ),
    (
        "union_member",
        "type A = { k: \"a\"; n: number };\ntype B = { k: \"b\"; s: string };\n",
        "function f(x: A | B): number { return (x as A).n; }\nconsole.log(f({ k: \"b\", s: \"q\" }));",
    ),
    (
        "subclass",
        "class P { n = 1; }\nclass Q extends P { m = 2; }\n",
        "const p: P = new P();\nconsole.log((p as Q).m);",
    ),
    (
        "frozen",
        "const o: any = Object.freeze({ x: 1 });\n",
        "o.x = 2;\nconsole.log(o.x);",
    ),
    (
        "read_only",
        "const o: any = {};\nObject.defineProperty(o, \"x\", { value: 1 });\n",
        "o.x = 2;\nconsole.log(o.x);",
    ),
    (
        "getter",
        "class P { get n(): number { return 1; } }\nconst p: any = new P();\n",
        "p.n = 2;\nconsole.log(p.n);",
    ),
    (
        "proxy_set",
        "const p = new Proxy({ x: 1 }, { set: () => false });\n",
        "p.x = 2;\nconsole.log(p.x);",
    ),
    (
        "view_field",
        "interface V { n: number; }\nconst a: any = { n: \"s\" };\n",
        "const v = a as V;\nconsole.log(v.n + 1);",
    ),
    (
        "view_call",
        "interface V { f(): number; }\nconst a: any = { n: 1 };\n",
        "const v = a as V;\nconsole.log(v.f());",
    ),
    (
        "not_null",
        "function f(x: string | undefined): number { return x!.length; }\n",
        "console.log(f(undefined));",
    ),
    (
        "to_primitive",
        "class P { [Symbol.toPrimitive](): any { return {}; } }\n",
        "console.log(`${new P() as any}`);",
    ),
    ("json_cycle", "const a: any = {};\na.a = a;\n", "console.log(JSON.stringify(a));"),
    ("repeat", "", "console.log(\"a\".repeat(-1));"),
    ("to_fixed", "", "console.log((1).toFixed(200));"),
    (
        "reduce",
        "const a: number[] = [];\n",
        "console.log(a.reduce((x, y) => x + y));",
    ),
];

const TARGETS: [Option<&str>; 3] = [None, Some("wasm32-wasip1"), Some("wasm32-unknown-unknown")];

/// Compiles program `file` for `target`: what it said where it didn't.
fn compile(dir: &Path, file: &Path, target: Option<&str>) -> Option<String> {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit=vir"])
        .args(target.map(|t| format!("--target={t}")))
        .arg(file)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    (!out.status.success()).then(|| format!("{}\n{said}", out.status))
}

#[test]
fn a_program_whose_only_error_is_lowering_s_own_compiles_for_every_target() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let mut todo = vec![];
    for (name, before, code) in PROGRAMS {
        let file = dir.join(format!("{name}.velt"));
        std::fs::write(&file, format!("{before}{code}\n")).unwrap();
        todo.extend(TARGETS.map(|t| (file.clone(), t)));
    }
    let (next, failed) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some((file, target)) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(said) = compile(dir, file, *target) {
                        let mut failed = failed.lock().unwrap();
                        failed.push(format!("{} {target:?}: {said}", file.display()));
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The two methods have different failure texts and locations, but the same return
/// and drop. The golden checks the path that runs, including the final release.
#[test]
fn failed_interface_assertions_share_their_exit() {
    shared_exit(
        include_str!("../../../tests/golden/lang/assertion_exit.velt"),
        "assertionFailed(",
    );
}

#[test]
fn failed_interface_assertions_share_their_exit_with_any() {
    shared_exit(
        include_str!("../../../tests/golden/lang/assertion_exit_any.velt"),
        "textTypeError(",
    );
}

fn shared_exit(source: &str, hook: &str) {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("assertion_exit.velt");
    std::fs::write(&file, source).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "--emit=vir"])
        .arg(file)
        .env("VELT_HOME", dir.path().join("home"))
        .env("VELT_BUILD_STAMP", "off")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let vir = String::from_utf8(out.stdout).unwrap();
    let calls = |name: &str| {
        vir.lines()
            .filter(|l| l.contains("call fn#") && l.contains(name))
            .count()
    };
    assert_eq!(calls("_Gcast_exit("), 2);
    assert_eq!(calls(hook), 1);
    if hook == "assertionFailed(" {
        assert_eq!(calls("_Greportmain_"), 1);
    }
}
