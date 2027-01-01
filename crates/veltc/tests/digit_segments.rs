//! A package whose name has a segment that starts with a digit (`acme/3d`): in imports, in a C library's
//! package, in what a build is called and in symbols (docs/internals/contracts/manifest.md "Package names").

use std::process::Output;

mod no_window;
mod test_dir;

fn text(o: &Output) -> String {
    let (out, err) = (&o.stdout, &o.stderr);
    format!(
        "{}{}",
        String::from_utf8_lossy(out),
        String::from_utf8_lossy(err)
    )
}

/// A segment below the first may start with a digit: in imports, in what a build is called, in symbols,
/// and as a module's name, which then clashes with a package's as any other does.
#[test]
fn a_package_s_later_segment_may_start_with_a_digit() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    let velt = |args: &[&str]| {
        no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(dir.join("app"))
            .env("VELT_HOME", dir.join("home"))
            .env("NO_COLOR", "1")
            .env_remove("VELT_LAUNCHER")
            .env_remove("VELT_CLI")
            .output()
            .unwrap()
    };
    let package = |at: &str, name: &str, more: &str, file: &str, text: &str| {
        std::fs::create_dir_all(dir.join(at).join("src")).unwrap();
        write(
            &format!("{at}/package.velt"),
            &format!(
                "export const pkg: Package = {{ name: \"{name}\", version: \"1.0.0\"{more} }};\n"
            ),
        );
        write(&format!("{at}/src/{file}"), text);
    };
    package("x", "x", "", "2d.velt", "export const flat: i64 = 2;\n");
    package(
        "three",
        "x/3d",
        ", dependencies: { \"x/3d/physics\": { path: \"../physics\" } }",
        "lib.velt",
        "import { size } from \"x/3d/physics\";\n\nexport class Mesh {\n  sides(): i32 {\n    return size();\n  }\n}\n\nexport function broken(n: i64): void {\n  if (n > 0) {\n    panic(`no mesh ${n}`);\n  }\n}\n",
    );
    write("three/src/64bit.velt", "export const big: i64 = 64;\n");
    package(
        "physics",
        "x/3d/physics",
        ", native: { c: { c: { unchecked: true } } }",
        "lib.velt",
        "declare c(\"c\") function abs(n: i32): i32;\n\nexport function size(): i32 {\n  // SAFETY: abs reads its argument alone.\n  return unsafe { abs(-3) };\n}\n",
    );
    package(
        "app",
        "y/3d",
        ", allowNative: [\"x/3d/physics\"], dependencies: { x: { path: \"../x\" }, \"x/3d\": { path: \"../three\" }, \"x/3d/physics\": { path: \"../physics\" } }",
        "main.velt",
        "import { flat } from \"x/2d\";\nimport { broken, Mesh } from \"x/3d\";\nimport { big } from \"x/3d/64bit\";\nimport { size } from \"x/3d/physics\";\n\nfunction main() {\n  console.log(flat, new Mesh().sides(), big, size());\n  broken(process.argv.length - 2);\n}\n",
    );
    let o = velt(&["build"]);
    assert!(o.status.success(), "{}", text(&o));
    let exe = format!("app/target/velt/3d{}", std::env::consts::EXE_SUFFIX);
    let run = |args: &[&str]| {
        let mut built = no_window::command(dir.join(&exe));
        built.args(args).output().unwrap()
    };
    let o = run(&[]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim_end(), "2 3 64 3");
    let o = run(&["more"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("no mesh 1"), "{}", text(&o));

    write("x/src/3d.velt", "export const solid: i64 = 3;\n");
    let o = velt(&["check"]);
    assert!(!o.status.success(), "{}", text(&o));
    let err = text(&o);
    assert!(err.contains("the packages `x` and `x/3d` clash"), "{err}");
}
