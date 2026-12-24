//! `@gpu` functions whose helpers come from another package: a member of the same workspace, and
//! one installed from a registry (docs/internals/design/gpu.md "Helpers"). The helpers have no mark
//! and import from modules of their own.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod no_window;
mod test_dir;
mod velt_cli;

const LIB: &str = r#"import { mix } from "./mix";
import { gpu } from "velt/gpu";

export { mix } from "./mix";

const SOFT: f32 = 0.25;

export function fract(x: f32): f32 {
  return x - Math.floor(x);
}

export function ease(x: f32): f32 {
  return mix(fract(x), 1, SOFT);
}

export function add<T>(to: f32[], i: u32, x: f32, tag: T): void {
  to[i] += x;
}

export function wrong(x: f32): f32 {
  const k = 0.5;
  return x + (k as f32);
}

@gpu
export function fade(y: f32[]): void {
  for (let i = 0; i < y.length; i++) {
    y[i] = mix(y[i], 0, SOFT);
  }
}
"#;

const MIX: &str =
    "export function mix(a: f32, b: f32, t: f32): f32 {\n  return a * (1 - t) + b * t;\n}\n";

const MAIN: &str = r#"import { add, ease, fade, fract } from "easing";
import * as easing from "easing";
import { gpu, gpuCode } from "velt/gpu";

@gpu
function move(y: f32[], x: readonly f32[]): void {
  for (let i = 0; i < y.length; i++) {
    y[i] = ease(x[i]) + easing.mix(fract(x[i]), 0, 0.5);
    add(y, i as u32, 1, true);
  }
}

const y: f32[] = [0, 0];
move(y, [1.5, 2.25]);
fade(y);
console.log(y.join(" "));
for (const items of [gpuCode(move).items, gpuCode(fade).items]) {
  const file = (path: string) => path.replaceAll("\\", "/").split("/").at(-1);
  console.log(items.map((i) => `${i.name} ${file(i.file)}:${i.lines[0]}`).join(", "));
}
"#;

/// The two elements after both functions, and what is printed for the graphics card.
const PRINTED: &str = "1.40625 1.171875\n\
    mix mix.velt:1, fract lib.velt:8, SOFT lib.velt:6, ease lib.velt:12, add lib.velt:16, move main.velt:5\n\
    mix mix.velt:1, SOFT lib.velt:6, fade lib.velt:25\n";

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The package `easing`, and `scene`, which uses it as `dependency` says.
fn write_packages(easing: &Path, scene: &Path, dependency: &str) {
    let manifest = |name: &str, deps: &str| {
        format!("export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", dependencies: {{ {deps} }} }};\n")
    };
    write(easing, "package.velt", &manifest("easing", ""));
    write(easing, "src/lib.velt", LIB);
    write(easing, "src/mix.velt", MIX);
    let deps = format!("easing: \"{dependency}\"");
    write(scene, "package.velt", &manifest("scene", &deps));
    write(scene, "src/main.velt", MAIN);
    let wrong = MAIN.replace("ease(x[i])", "easing.wrong(x[i])");
    write(scene, "src/wrong.velt", &wrong);
}

fn run(mut velt: Command, home: &Path, cwd: &Path, args: &[&str]) -> Output {
    velt.args(args)
        .current_dir(cwd)
        .env("NO_COLOR", "1")
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .output()
        .unwrap()
}

/// `scene` runs, prints its code, and is told of a mistake in the package at its line.
fn check(velt: impl Fn() -> Command, home: &Path, scene: &Path) {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    let o = run(velt(), home, scene, &["run"]);
    assert!(o.status.success(), "{}{}", text(&o.stderr), text(&o.stdout));
    assert_eq!(text(&o.stdout), PRINTED);
    let o = run(velt(), home, scene, &["check", "src/wrong.velt"]);
    let err = text(&o.stderr) + &text(&o.stdout);
    assert!(!o.status.success(), "{err}");
    assert!(
        err.contains("lib.velt:21:9: error: `wrong` has a `number` in `k`"),
        "{err}"
    );
    assert!(err.contains("called from `move`, marked `@gpu`"), "{err}");
}

#[test]
fn helpers_of_another_member_of_the_workspace() {
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    let members = "export const workspace: Workspace = { members: [\"packages/*\"] };\n";
    write(root, "velt.workspace.velt", members);
    let (easing, scene) = (root.join("packages/easing"), root.join("packages/scene"));
    write_packages(&easing, &scene, "workspace");
    let compiler = || {
        let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
        velt.env_remove("VELT_LAUNCHER").env_remove("VELT_CLI");
        velt
    };
    check(compiler, &root.join("home"), &scene);
}

#[test]
fn helpers_of_an_installed_package() {
    let dir = test_dir::TestDir::new();
    let home: PathBuf = dir.path().join("home");
    let (easing, scene) = (dir.path().join("easing"), dir.path().join("scene"));
    write_packages(&easing, &scene, "0.1.0");
    let o = run(velt_cli::command(), &home, &easing, &["publish"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // What is used is the installed copy.
    std::fs::remove_dir_all(&easing).unwrap();
    check(velt_cli::command, &home, &scene);
}
