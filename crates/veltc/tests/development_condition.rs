//! The import condition `development` (docs/internals/contracts/manifest.md `imports`): a package's
//! `#name` has one file in `velt dev`, `run`, `test`, `check` and a plain `velt build`, and another in
//! a `--release` build, also where both are built in one folder over one cache, one after the other.

use std::path::Path;
use std::process::Output;

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;
mod velt_cli;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `velt <args>` in `root/dir`, with a home and a registry of `root`'s.
fn velt(root: &Path, dir: &str, args: &[&str], envs: &[(&str, &str)]) -> Output {
    velt_cli::command()
        .args(args)
        .current_dir(root.join(dir))
        .env("VELT_HOME", root.join("home"))
        .env("VELT_REGISTRY", root.join("home/registry"))
        .env("VELT_BUILD_CACHE", root.join("cache"))
        .env("VELT_CACHE_WARM", "off")
        .env_remove("VELT_LAUNCHER")
        .envs(envs.iter().copied())
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    let both = [&o.stdout[..], &o.stderr[..]].concat();
    String::from_utf8_lossy(&both).replace("\r\n", "\n")
}

#[track_caller]
fn ok(o: Output) -> String {
    assert!(o.status.success(), "{}", text(&o));
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

const KIND: &str =
    "\"#kind\": { development: \"./src/kind/dev.velt\", default: \"./src/kind/other.velt\" }";

/// A package in `root/dir` whose `#kind` names `<name> development` or `<name> release`.
fn package(root: &Path, dir: &str, name: &str, more: &str) {
    write(
        root,
        &format!("{dir}/package.velt"),
        &format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"{name}\",\n  version: \"0.1.0\",\n  imports: {{ {KIND} }},\n{more}}};\n"),
    );
    for (file, kind) in [("dev", "development"), ("other", "release")] {
        let text = format!("export const KIND: string = \"{name} {kind}\";\n");
        write(root, &format!("{dir}/src/kind/{file}.velt"), &text);
    }
}

/// `app`, which depends on `near` by its path and on `far` from the registry: each has a `#kind`.
fn program(root: &Path) {
    for name in ["near", "far"] {
        package(root, name, name, "");
        let lib = "import { KIND } from \"#kind\";\n\nexport function kind(): string {\n  return KIND;\n}\n";
        write(root, &format!("{name}/src/lib.velt"), lib);
    }
    ok(velt(root, "far", &["publish"], &[]));
    package(
        root,
        "app",
        "app",
        "  dependencies: { near: { path: \"../near\" }, far: \"0.1.0\" },\n",
    );
    write(
        root,
        "app/src/kinds.velt",
        "import { KIND } from \"#kind\";\nimport { kind as near } from \"near\";\nimport { kind as far } from \"far\";\n\nexport function kinds(): string {\n  return [KIND, near(), far()].join(\", \");\n}\n",
    );
    write(
        root,
        "app/src/main.velt",
        "import { kinds } from \"./kinds\";\n\nconsole.log(kinds());\n",
    );
    write(
        root,
        "app/src/kinds.test.velt",
        "import { expect, test } from \"velt/test\";\nimport { kinds } from \"./kinds\";\n\ntest(\"the kind\", () => {\n  expect(kinds()).toBe(process.env.KINDS ?? \"\");\n});\n",
    );
}

const DEVELOPMENT: &str = "app development, near development, far development";
const RELEASE: &str = "app release, near release, far release";

/// Every command, `--release` or not, in turns over one cache: each has its own files, also where the
/// packages are in std's unit on disk and where nothing changed since.
#[test]
fn every_command_but_a_release_one_has_the_condition() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    program(root);
    let units = root.join("units").to_string_lossy().into_owned();
    let by_units = [
        ("VELT_UNITS", "2"),
        ("VELT_UNITS_PACKAGES", "all"),
        ("VELT_UNITS_DISK", units.as_str()),
        ("VELT_UNITS_MAKE", "1"),
    ];
    for envs in [&[][..], &by_units] {
        for _ in 0..2 {
            let run = |args: &[&str]| ok(velt(root, "app", args, envs));
            assert_eq!(run(&["run"]), format!("{DEVELOPMENT}\n"));
            assert_eq!(run(&["run", "--release"]), format!("{RELEASE}\n"));
            for (args, want) in [
                (&["build", "-o", "out/app"][..], DEVELOPMENT),
                (&["build", "--release", "-o", "out/app"], RELEASE),
            ] {
                run(args);
                let exe = root.join(format!("app/out/app{}", std::env::consts::EXE_SUFFIX));
                let o = no_window::command(exe).output().unwrap();
                assert_eq!(ok(o), format!("{want}\n"), "{args:?}");
            }
            for (args, want) in [
                (&["test"][..], DEVELOPMENT),
                (&["test", "--release"], RELEASE),
            ] {
                let envs = [envs, &[("KINDS", want)]].concat();
                ok(velt(root, "app", args, &envs));
            }
        }
    }
    // The units of both kinds of build are kept beside each other: a turn makes none again.
    let count = || {
        let files = std::fs::read_dir(&units).unwrap().flatten();
        let unit = |f: &std::fs::DirEntry| f.path().extension().is_some_and(|e| e == "unit");
        files.filter(unit).count()
    };
    let made = count();
    assert!(made >= 2, "{made} units");
    for args in [&["check"][..], &["build", "--release"], &["build"]] {
        ok(velt(root, "app", args, &by_units));
    }
    assert_eq!(count(), made);
}

/// A check reads the development file, and a release build is what reads the other one.
#[test]
fn a_check_is_of_the_development_file() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    package(root, "app", "app", "");
    write(
        root,
        "app/src/main.velt",
        "import { KIND } from \"#kind\";\n\nconsole.log(KIND);\n",
    );
    let wrong =
        "export const KIND: string = \"x\";\nconst n: number = \"no number\";\nconsole.log(n);\n";
    let right = std::fs::read_to_string(root.join("app/src/kind/dev.velt")).unwrap();
    write(root, "app/src/kind/other.velt", wrong);
    ok(velt(root, "app", &["check"], &[]));
    let o = velt(root, "app", &["build", "--release"], &[]);
    assert!(
        !o.status.success() && text(&o).contains("other.velt:2:19"),
        "{}",
        text(&o)
    );
    write(root, "app/src/kind/other.velt", &right);
    write(root, "app/src/kind/dev.velt", wrong);
    let o = velt(root, "app", &["check"], &[]);
    assert!(
        !o.status.success() && text(&o).contains("dev.velt:2:19"),
        "{}",
        text(&o)
    );
    ok(velt(root, "app", &["build", "--release"], &[]));
}

/// The first condition that the build has, in the order written, wins, whichever kind it is of.
#[test]
fn the_order_written_decides_beside_a_target_s_condition() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    for (order, dev, release) in [
        ("development: D, native: N, default: O", "D", "N"),
        ("native: N, development: D, default: O", "N", "N"),
        ("wasm: N, development: D, default: O", "D", "O"),
    ] {
        let files = ["D", "N", "O"].iter().fold(order.to_string(), |t, f| {
            t.replace(&format!(": {f}"), &format!(": \"./src/{f}.velt\""))
        });
        write(
            root,
            "app/package.velt",
            &format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"app\", version: \"0.1.0\", imports: {{ \"#x\": {{ {files} }} }} }};\n"),
        );
        for f in ["D", "N", "O"] {
            write(
                root,
                &format!("app/src/{f}.velt"),
                &format!("export const X: string = \"{f}\";\n"),
            );
        }
        write(
            root,
            "app/src/main.velt",
            "import { X } from \"#x\";\n\nconsole.log(X);\n",
        );
        assert_eq!(
            ok(velt(root, "app", &["run"], &[])),
            format!("{dev}\n"),
            "{order}"
        );
        let o = velt(root, "app", &["run", "--release"], &[]);
        assert_eq!(ok(o), format!("{release}\n"), "{order}");
    }
}

/// `velt build --js` and `velt dev`.
#[test]
fn a_page_s_script_and_velt_dev_have_it_too() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    package(root, "app", "app", "");
    write(
        root,
        "app/src/page.velt",
        "import { KIND } from \"#kind\";\n\nconsole.log(KIND);\n",
    );
    for (args, want, other) in [
        (
            &["build", "--js", "src/page.velt", "-o", "dist"][..],
            "app development",
            "app release",
        ),
        (
            &["build", "--js", "--release", "src/page.velt", "-o", "small"],
            "app release",
            "app development",
        ),
    ] {
        ok(velt(root, "app", args, &[]));
        let dir = root.join("app").join(args.last().unwrap());
        let files = std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path());
        let js = files.filter(|f| f.extension().is_some_and(|e| e == "js"));
        let all: String = js.map(|f| std::fs::read_to_string(f).unwrap()).collect();
        assert!(all.contains(want) && !all.contains(other), "{all}");
    }
    write(
        root,
        "app/src/main.velt",
        "import { KIND } from \"#kind\";\n\nasync function main() {\n  console.log(KIND);\n  while (true) {\n    await sleep(5);\n  }\n}\n",
    );
    let dev = reload_support::Dev::start_of(&root.join("app"), "src/main.velt", &[], &[]);
    dev.wait_stdout(Default::default(), "app development")
        .unwrap_or_else(|e| panic!("{e}\n{}", dev.transcript()));
}
