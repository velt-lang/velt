//! `VELT_LIVE_CHECK` works the live set out in full for lowering to check against (velt_sema
//! `body/lazy_std/live.rs`) and changes nothing else: a compiler with it on, and one with it off,
//! as a release compiler is by default, give the same bytes. The walk runs to the end either way;
//! on, it also walks the forwarders lowering makes, so this says that they reach nothing more.

mod no_window;
mod test_dir;

use std::path::Path;

fn vir(golden: &str, check: &str) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    build(&root, &[golden], check)
}

/// `velt build <args> --emit vir` in `dir`, with `home` for its caches.
fn velt(dir: &Path, args: &[&str], check: &str, home: &Path) -> std::process::Command {
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.current_dir(dir)
        .arg("build")
        .args(args)
        .args(["--emit", "vir"])
        .env("VELT_LIVE_CHECK", check)
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off");
    velt
}

/// The VIR [`velt`] prints.
fn build(dir: &Path, args: &[&str], check: &str) -> Vec<u8> {
    let home = test_dir::TestDir::new();
    let out = velt(dir, args, check, home.path())
        .output()
        .expect("velt runs");
    assert!(
        out.status.success(),
        "{args:?} with VELT_LIVE_CHECK={check}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[test]
fn the_check_changes_no_vir() {
    for golden in [
        "tests/golden/m1/hello.velt",
        "tests/golden/lang/any_array_view_args.velt",
        "tests/golden/lang/any_call_order.velt",
        "tests/golden/lang/generator_iface_to_thread_panics.velt",
        "tests/golden/lang/iface_any_args_optional_array_field.velt",
        "tests/golden/lang/hook_shapes.velt",
        "tests/golden/lang/interface_upcast_write.velt",
        // The record hooks, found needed with no `Record` value in live code: without them live,
        // what they call stays a stub. A unit test can't show it: its loader loads their module
        // up front.
        "tests/golden/lang/string_of_object_union.velt",
        // What a program throws that is no `Error`, and none does before: whether lowering makes the
        // error that carries it is a fact of the program, not whether std's function for it is live.
        "tests/golden/lang/caught_value_decides.velt",
        // One that may give std such a value and never throws one itself.
        "tests/golden/lang/any_arg_error_type.velt",
    ] {
        assert!(vir(golden, "0") == vir(golden, "1"), "{golden}");
    }
}

/// No golden is built for a host target: lowering awaits this call through `hostAwait`, which only
/// the rule for `HostSettled` makes live.
#[test]
fn an_async_host_function_lowers_with_the_check_on() {
    let dir = test_dir::TestDir::new();
    std::fs::write(
        dir.path().join("main.velt"),
        "declare host(\"env\") async function f(): Promise<i64>;\n\
         function main(): void {\n  spawn(f());\n  console.log(\"ok\");\n}\n",
    )
    .expect("write");
    let args = ["main.velt", "--target", "wasm32-unknown-unknown"];
    assert!(build(dir.path(), &args, "1") == build(dir.path(), &args, "0"));
}

/// An app of `main` that depends on the package `lib`: the app's directory.
fn app_and_package(dir: &Path, main: &str, lib: &str) -> std::path::PathBuf {
    let write = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("create");
        std::fs::write(path, text).expect("write");
    };
    write(
        "app/package.velt",
        "export const pkg: Package = { name: \"app\", version: \"0.1.0\", \
         dependencies: { lib: { path: \"../lib\" } } };\n",
    );
    write("app/src/main.velt", main);
    write(
        "lib/package.velt",
        "export const pkg: Package = { name: \"lib\", version: \"0.1.0\" };\n",
    );
    write("lib/src/lib.velt", lib);
    dir.join("app")
}

/// The functions converting an `any` to `(n: number) => unknown` and the like are made for casts in
/// a package the program depends on, whose definitions aren't live by themselves: lowering finds
/// each by its type. What the one that gives a generator calls stays unchecked when it isn't live,
/// with the check off too.
#[test]
fn a_function_type_in_a_cast_of_a_package_lowers_with_the_check_on() {
    let dir = test_dir::TestDir::new();
    let app = app_and_package(
        dir.path(),
        "import { handlers, generators } from \"lib\";\n\
         function main(): void {\n  \
         const h = handlers({ on: (n?: any, more?: any) => `${n} ${more === undefined}` });\n  \
         console.log(`${h.on(2) as string}`);\n  \
         const g = generators({ it: function* (n?: any, more?: any): Generator<number> {\n    \
         yield 1;\n    yield n;\n  } });\n  \
         console.log([...g.it(5)].join());\n}\n",
        "export type Handlers = { on: (n: number) => unknown };\n\
         export function handlers(v: any): Handlers {\n  return v as Handlers;\n}\n\
         export type Generators = { it: (n: number) => Generator<number> };\n\
         export function generators(v: any): Generators {\n  return v as Generators;\n}\n",
    );
    let args = ["src/main.velt"];
    assert!(build(&app, &args, "1") == build(&app, &args, "0"));
}

/// Such a function is made after the bodies are checked. One for a cast nothing calls isn't live, so
/// what it demands doesn't have the whole program checked again, and that it calls its value through
/// `any` is known when the cast is checked. The cast alone, live or not, takes up to `more` rounds
/// more than a package without it.
#[test]
fn a_cast_nothing_calls_in_a_package_adds_no_round() {
    let rounds = |lib: &str| {
        let dir = test_dir::TestDir::new();
        let app = app_and_package(
            dir.path(),
            "import { add } from \"lib\";\nconsole.log(add(1, 2));\n",
            &format!(
                "export function add(a: number, b: number): number {{\n  return a + b;\n}}\n{lib}"
            ),
        );
        let out = velt(&app, &["src/main.velt"], "0", &dir.path().join("home"))
            .arg("--timings")
            .output()
            .expect("velt runs");
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        let rounds = said.lines().find(|l| l.ends_with(" sema rounds"));
        let n = rounds.and_then(|l| l.split(' ').nth(1)?.parse::<usize>().ok());
        n.expect("the number of rounds")
    };
    let without = rounds("");
    for (to, more) in [
        ("unknown", 0),
        ("Date", 0),
        ("Promise<number>", 1),
        ("RegExp", 0),
    ] {
        let lib = format!(
            "export type H = {{ on: (n: number) => {to} }};\n\
             export function handlers(v: any): H {{\n  return v as H;\n}}\n"
        );
        let with = rounds(&lib);
        assert!(with <= without + more, "{to}: {with}, {without} without it");
    }
}
