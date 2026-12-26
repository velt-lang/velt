//! A program names the files it was made of (a panic's place) without saying where they were on the
//! machine that built it (#7636).

use std::path::{Path, PathBuf};
use std::process::Command;

mod no_window;
mod test_dir;

const WORKSPACE: &str = r#"import type { Workspace } from "velt/package";
export const workspace: Workspace = { members: ["levels", "app"] };
"#;
const LEVELS: &str = r#"import type { Package } from "velt/package";
export const pkg: Package = { name: "levels", version: "0.1.0" };
"#;
const APP: &str = r#"import type { Package } from "velt/package";
export const pkg: Package = {
  name: "app",
  version: "0.1.0",
  dependencies: { levels: "workspace", apart: { path: "../../apart" } },
};
"#;
const APART: &str = r#"import type { Package } from "velt/package";
export const pkg: Package = { name: "apart", version: "0.1.0" };
"#;
const NTH: &str =
    "export function nth(list: readonly number[], i: i64): number {\n  return list[i];\n}\n";
const MAIN: &str = r#"import { nth } from "levels";
import { nth as far } from "apart";

const own = [1.0, 2.0];
const at = process.argv.length as i64;
if (at === 2) console.log(own[at]);
if (at === 3) console.log(nth(own, at));
console.log(far(own, at));
"#;

/// The workspace in a folder `name` of its own; gives the app's folder.
fn project(root: &Path, name: &str) -> PathBuf {
    let files = [
        ("work/velt.workspace.velt", WORKSPACE),
        ("work/levels/package.velt", LEVELS),
        ("work/levels/src/lib.velt", NTH),
        ("work/app/package.velt", APP),
        ("work/app/src/main.velt", MAIN),
        ("apart/package.velt", APART),
        ("apart/src/lib.velt", NTH),
    ];
    for (rel, text) in files {
        let file = root.join(name).join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    root.join(name).join("work").join("app")
}

fn velt(cwd: &Path, home: &Path, args: &[&str]) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(cwd)
        .env("VELT_HOME", home)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "`velt {}`:\n{err}", args.join(" "));
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

/// The last line `exe` writes to standard error, called with `args`.
fn stops(exe: &Path, args: &[&str]) -> String {
    let mut command: Command = no_window::command(exe);
    let out = command.args(args).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    err.lines().last().unwrap_or_default().to_string()
}

const FOLDERS: [&str; 2] = ["zebra-one", "quokka-two"];

#[test]
fn a_release_program_does_not_say_where_it_was_built() {
    let tmp = test_dir::TestDir::new();
    let home = tmp.path().join("home");
    let mut builds = vec![];
    for name in FOLDERS {
        let app = project(tmp.path(), name);
        let exe = format!("out{}", std::env::consts::EXE_SUFFIX);
        velt(
            &app,
            &home,
            &[
                "build",
                "--release",
                "--backend",
                "cranelift",
                "-o",
                &exe,
                "src/main.velt",
            ],
        );
        let exe = app.join(exe);
        let bytes = std::fs::read(&exe).unwrap();
        assert!(
            !holds(&bytes, name),
            "the program holds the folder `{name}`"
        );
        let panics = |len: u32, args: &[&str], place: &str| {
            let said = stops(&exe, args);
            assert!(said.ends_with(&format!("is {len} at {place}")), "{said}");
        };
        panics(2, &[], "src/main.velt:6:27");
        panics(3, &["a"], "levels/src/lib.velt:2:10");
        panics(4, &["a", "b"], "apart/src/lib.velt:2:10");
        builds.push(bytes);
    }
    assert!(builds[0] == builds[1], "the two programs differ");
}

/// A build told of its root file by an absolute path, as an editor or a script does.
#[test]
fn a_debug_program_names_its_files_from_the_workspace() {
    let tmp = test_dir::TestDir::new();
    let app = project(tmp.path(), FOLDERS[0]);
    let exe = app.join(format!("out{}", std::env::consts::EXE_SUFFIX));
    let main = app.join("src").join("main.velt");
    let args = ["build", "-o", exe.to_str().unwrap(), main.to_str().unwrap()];
    velt(tmp.path(), &tmp.path().join("home"), &args);
    assert!(stops(&exe, &[]).ends_with("is 2 at app/src/main.velt:6:27"));
    assert!(stops(&exe, &["a"]).ends_with("is 3 at levels/src/lib.velt:2:10"));
}

/// Two installed versions of one npm package are called the same, and are two packages all the same:
/// a program with both runs the code of each, and names the place in it.
#[test]
fn two_versions_of_a_package_have_one_name_and_their_own_code() {
    let tmp = test_dir::TestDir::new();
    let put = |rel: &str, text: &str| {
        let file = tmp.path().join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    // Alike but for a number, so that each place in one is a place in the other.
    let ms = |factor: u32| {
        format!(
            "export function ms(list: number[], at: number): number {{\n  \
             if (at > 2) throw new RangeError(\"over {factor}\");\n  \
             return list[at]! * {factor};\n}}\n"
        )
    };
    let manifest = |name: &str, version: &str| {
        format!(
            "{{ \"name\": \"{name}\", \"version\": \"{version}\", \"exports\": \"./index.ts\" }}"
        )
    };
    put("package.json", "{ \"name\": \"demo\", \"private\": true }");
    put("node_modules/ms/package.json", &manifest("ms", "2.0.0"));
    put("node_modules/ms/index.ts", &ms(2));
    put(
        "node_modules/timer/package.json",
        &manifest("timer", "1.0.0"),
    );
    put(
        "node_modules/timer/index.ts",
        "import { ms } from \"ms\";\nexport function wait(list: number[], at: number): number {\n  return ms(list, at);\n}\n",
    );
    put(
        "node_modules/timer/node_modules/ms/package.json",
        &manifest("ms", "3.0.0"),
    );
    put("node_modules/timer/node_modules/ms/index.ts", &ms(3));
    put(
        "main.ts",
        "import { ms } from \"ms\";\nimport { wait } from \"timer\";\n\
         const at = process.argv.length - 2;\nconst list = [5, 7, 11, 13];\n\
         console.log(ms(list, at), wait(list, at));\n\
         try {\n  ms(list, at + 3);\n} catch (e) {\n  console.log(String(e));\n}\n\
         wait(list, at + 3);\n",
    );
    let home = tmp.path().join("home");
    let exe = format!("out{}", std::env::consts::EXE_SUFFIX);
    for release in [&[][..], &["--release", "--backend", "cranelift"]] {
        velt(
            tmp.path(),
            &home,
            &[&["build", "-o", &exe, "main.ts"], release].concat(),
        );
        let out = no_window::command(tmp.path().join(&exe)).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(said, "10 15\nRangeError: over 2\n", "{out:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("over 3") && err.contains("at ms/index.ts:2:"),
            "{err}"
        );
    }
}
