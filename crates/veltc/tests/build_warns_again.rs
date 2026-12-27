//! A build that warned and is run again with nothing changed is not made again, and warns all the same
//! (src/driver/stamp_said.rs): the text, `--json` and `velt test` say what the first one said, and
//! what an edit changes is said anew.

use std::path::{Path, PathBuf};

mod no_window;
mod test_dir;

/// One warning: there is no `size` to leave out.
const WARNS: &str = "type Named = { name: string };
type Bare = Omit<Named, \"size\">;
export const bare: Bare = { name: \"é\" };
";

const USED: &str = "the program is as it was built last: used again";

#[derive(Debug, PartialEq, Eq)]
struct Said {
    code: Option<i32>,
    out: String,
    err: String,
}

struct Tree {
    tmp: test_dir::TestDir,
}

impl Tree {
    fn new(files: &[(&str, &str)]) -> Tree {
        let tree = Tree {
            tmp: test_dir::TestDir::new(),
        };
        files.iter().for_each(|(rel, text)| tree.write(rel, text));
        tree
    }

    fn package() -> Tree {
        Tree::new(&[
            (
                "app/package.velt",
                "export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n",
            ),
            ("app/src/bare.velt", WARNS),
            (
                "app/src/main.velt",
                "import { bare } from \"./bare\";\nconsole.log(bare.name);\n",
            ),
            (
                "app/tests/bare.test.velt",
                "import { bare } from \"../src/bare\";\nimport { expect } from \"velt/test\";\n\n\
                 export function test_named() {\n  expect(bare.name).toBe(\"é\");\n}\n",
            ),
        ])
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.tmp.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, text).expect("write");
    }

    /// `velt <args>` in `dir`: what it said, and whether a build of it was not made again.
    fn velt(&self, dir: &Path, args: &[&str]) -> (Said, bool) {
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(args).current_dir(dir);
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if text.starts_with("VELT_") && text != "VELT_ZIG" {
                cmd.env_remove(&name);
            }
        }
        let out = cmd
            .env("VELT_HOME", self.path("home"))
            .env("VELT_REGISTRY", self.path("home/registry"))
            .env("VELT_UNITS_SAY", "1")
            .output()
            .expect("velt");
        let err = String::from_utf8(out.stderr).expect("utf-8");
        let used = err.contains(USED);
        let err: Vec<&str> = (err.lines())
            .filter(|l| !l.starts_with("velt-units:"))
            .collect();
        let said = Said {
            code: out.status.code(),
            out: String::from_utf8(out.stdout).expect("utf-8"),
            err: err.join("\n"),
        };
        (said, used)
    }

    /// Asked twice: the second time nothing is built, and the same is said.
    fn twice(&self, dir: &str, args: &[&str]) -> Said {
        let dir = self.path(dir);
        let (first, _) = self.velt(&dir, args);
        let (again, used) = self.velt(&dir, args);
        assert!(used, "built again: {args:?}\n{again:?}");
        assert_eq!(again, first, "{args:?}");
        first
    }
}

fn warnings(text: &str) -> usize {
    text.matches("has no field `size`").count()
}

#[test]
fn a_program_that_warned_is_not_built_again_and_warns_again() {
    let tree = Tree::package();
    let said = tree.twice("app", &["run"]);
    assert_eq!((said.code, said.out.as_str()), (Some(0), "é\n"), "{said:?}");
    assert_eq!(warnings(&said.err), 1, "{said:?}");
    assert!(said.err.contains("bare.velt:2:"), "{said:?}");

    let said = tree.twice("app", &["build", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&said.out).expect("json");
    assert_eq!(json["warnings"], 1, "{said:?}");
    assert_eq!(json["diagnostics"][0]["location"]["line"], 2, "{said:?}");

    // The warning's file edited above it: built again, and said where it is now.
    tree.write("app/src/bare.velt", &format!("// A line more.\n{WARNS}"));
    let (moved, used) = tree.velt(&tree.path("app"), &["run"]);
    assert!(!used, "{moved:?}");
    assert!(moved.err.contains("bare.velt:3:"), "{moved:?}");
    // And mended: nothing is said, then and again.
    tree.write(
        "app/src/bare.velt",
        "export const bare = { name: \"b\" };\n",
    );
    let said = tree.twice("app", &["run"]);
    assert_eq!((said.out.as_str(), said.err.as_str()), ("b\n", ""));
}

/// A file named relative to the working directory is named so in the warning: from another directory
/// the text is another.
#[test]
fn a_build_from_another_directory_says_its_own_paths() {
    let main = format!("{WARNS}console.log(bare.name);\n");
    let tree = Tree::new(&[("one/main.velt", &main), ("one/sub/none", "")]);
    let here = tree.twice("one", &["build", "main.velt", "-o", "app"]);
    assert!(here.err.starts_with("main.velt:2:"), "{here:?}");
    let (there, _) = tree.velt(
        &tree.path("one/sub"),
        &["build", "../main.velt", "-o", "../app"],
    );
    assert_eq!(warnings(&there.err), 1, "{there:?}");
    assert!(!there.err.starts_with("main.velt:2:"), "{there:?}");
}

#[test]
fn tests_that_warned_warn_again() {
    let tree = Tree::package();
    let (first, _) = tree.velt(&tree.path("app"), &["test"]);
    let (again, used) = tree.velt(&tree.path("app"), &["test"]);
    assert!(used, "{again:?}");
    assert_eq!((first.code, again.code), (Some(0), Some(0)), "{again:?}");
    assert_eq!(
        (warnings(&first.err), warnings(&again.err)),
        (1, 1),
        "{again:?}"
    );
}
