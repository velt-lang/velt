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

/// `velt build <args> --emit vir` in `dir`: the VIR.
fn build(dir: &Path, args: &[&str], check: &str) -> Vec<u8> {
    let home = test_dir::TestDir::new();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(dir)
        .arg("build")
        .args(args)
        .args(["--emit", "vir"])
        .env("VELT_LIVE_CHECK", check)
        .env("VELT_HOME", home.path())
        .env("VELT_REGISTRY", home.path().join("registry"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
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

/// The function converting an `any` to `(n: number) => unknown` is made for a cast in a package the
/// program depends on, whose definitions aren't live by themselves: lowering finds it by its type.
#[test]
fn a_function_type_in_a_cast_of_a_package_lowers_with_the_check_on() {
    let dir = test_dir::TestDir::new();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("create");
        std::fs::write(path, text).expect("write");
    };
    write(
        "app/package.velt",
        "export const pkg: Package = { name: \"app\", version: \"0.1.0\", \
         dependencies: { lib: { path: \"../lib\" } } };\n",
    );
    write(
        "app/src/main.velt",
        "import { handlers } from \"lib\";\n\
         function main(): void {\n  \
         const h = handlers({ on: (n?: any, more?: any) => `${n} ${more === undefined}` });\n  \
         console.log(`${h.on(2) as string}`);\n}\n",
    );
    write(
        "lib/package.velt",
        "export const pkg: Package = { name: \"lib\", version: \"0.1.0\" };\n",
    );
    write(
        "lib/src/lib.velt",
        "export type Handlers = { on: (n: number) => unknown };\n\
         export function handlers(v: any): Handlers {\n  return v as Handlers;\n}\n",
    );
    let app = dir.path().join("app");
    let args = ["src/main.velt"];
    assert!(build(&app, &args, "1") == build(&app, &args, "0"));
}
