//! What a std body does that no live code reaches is no error: a package's function which the program
//! doesn't call has std's bodies checked for it, whose own calls stay unchecked, so that a std
//! constructor that keeps two closures counts as one that only calls them, and the closures as
//! clashing (velt_sema `ownership/exclusive`). A body that does run is judged as before, and so is the
//! package's own code, called or not.

use std::path::{Path, PathBuf};

mod no_window;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

/// Reads JSON, so that the check doesn't take std's ready answers.
const READS: &str = "export function j(s: string): string {\n  return JSON.parse<string>(s);\n}\n";

/// Functions that go over a map or a set by a view of its keys, each with what it prints for a map of
/// `x` and `y` when it is called.
const WALKS: &[(&str, &str)] = &[
    (
        "export function k(m: Map<string, number>, far: boolean): void {\n  \
         for (const id of far ? [] : m.keys()) {\n    console.log(id);\n  }\n}\n",
        "x\ny\n",
    ),
    (
        "export function k(m: Map<string, number>, far: boolean): void {\n  const s = new Set(m.keys());\n  \
         for (const id of far ? [] : s.values()) {\n    console.log(id);\n  }\n}\n",
        "x\ny\n",
    ),
    (
        "export function k(m: Map<string, number>, far: boolean): void {\n  \
         console.log(far, m.keys().map((k) => k + \"x\").take(3).drop(1).toArray().join());\n}\n",
        "false yx\n",
    ),
];

/// A call that changes what another of its arguments reads.
const CLASH: &str =
    "function put(xs: number[], ys: number[]): void {\n  xs.push(ys.length as number);\n}\n\n\
    export function clash(): number {\n  const c = [1];\n  put(c, c);\n  return c.length as number;\n}\n";
const REFUSED: &str = "cannot use `c` here: this call may modify it through another argument";

struct Project {
    dir: test_dir::TestDir,
    std: PathBuf,
}

impl Project {
    fn new(std: impl FnOnce(&Path) -> PathBuf) -> Project {
        let dir = test_dir::TestDir::new();
        let std = std(dir.path());
        let project = Project { dir, std };
        let manifest = |rest: &str| {
            format!(
                "import type {{ Package }} from \"velt/package\";\n\n\
                 export const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n"
            )
        };
        project.put("lib/package.velt", &manifest("name: \"lib\""));
        let depends = "name: \"app\", dependencies: { lib: { path: \"../lib\" } }";
        project.put("app/package.velt", &manifest(depends));
        project
    }

    fn put(&self, at: &str, text: &str) {
        let at = self.dir.path().join(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    /// `velt <command>` of the program `main` with the package `lib`, by units as the user has it (not
    /// asked for) or without: whether it succeeded, what it printed, and its errors.
    fn velt(
        &self,
        command: &str,
        lib: &str,
        main: &str,
        units: Option<&str>,
    ) -> (bool, String, String) {
        let a = "export function a(): number {\n  return 1;\n}\n\n";
        self.put("lib/src/lib.velt", &format!("{a}{lib}"));
        self.put("app/main.velt", main);
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args([command, "main.velt"])
            .current_dir(self.dir.path().join("app"))
            .env("VELT_STD", &self.std)
            .env("VELT_BUILD_CACHE", self.dir.path().join("cache"))
            .env_remove("VELT_UNITS")
            .envs(units.map(|u| ("VELT_UNITS", u)))
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        (out.status.success(), text(&out.stdout), text(&out.stderr))
    }
}

fn own_std(_: &Path) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std")
}

const UNCALLED: &str = "import { a } from \"lib\";\n\nconsole.log(a());\n";

#[test]
fn a_package_s_uncalled_walk_over_keys_is_accepted() {
    let p = Project::new(own_std);
    for (walk, _) in WALKS {
        let lib = format!("{READS}\n{walk}");
        for units in [None, Some("off")] {
            let (ok, _, err) = p.velt("check", &lib, UNCALLED, units);
            assert!(ok, "{units:?}: {walk}{err}");
        }
    }
}

#[test]
fn a_package_s_walk_over_keys_that_is_called_runs() {
    let p = Project::new(own_std);
    let main = "import { k } from \"lib\";\n\nk(new Map([[\"x\", 1], [\"y\", 2]]), false);\n";
    for (walk, prints) in WALKS {
        let lib = format!("{READS}\n{walk}");
        for command in ["check", "run"] {
            let (ok, out, err) = p.velt(command, &lib, main, None);
            assert!(ok, "{command}: {walk}{err}");
            if command == "run" {
                assert_eq!(out, *prints, "{walk}");
            }
        }
    }
}

#[test]
fn a_clash_in_a_package_is_refused_called_or_not() {
    let p = Project::new(own_std);
    let called = "import { clash } from \"lib\";\n\nconsole.log(clash());\n";
    for main in [UNCALLED, called] {
        let (ok, _, err) = p.velt("check", &format!("{READS}\n{CLASH}"), main, None);
        assert!(!ok && err.contains(REFUSED), "{main}{err}");
    }
}

/// A std module with a clash of its own: refused where the program reaches it, by a package or itself.
#[test]
fn a_clash_in_a_std_body_that_runs_is_refused() {
    let p = Project::new(|dir| {
        let std = dir.join("std");
        wasm_tools::copy_dir(&own_std(dir), &std);
        std::fs::write(std.join("path/clash.velt"), CLASH).unwrap();
        let index = std.join("path/index.velt");
        let exports = std::fs::read_to_string(&index).unwrap();
        let clash = "export { clash } from \"velt/path/clash\";\n";
        std::fs::write(index, exports + clash).unwrap();
        std
    });
    let through = "import { clash } from \"velt/path\";\n\nexport function k(): number {\n  return clash();\n}\n";
    let calls = "import { k } from \"lib\";\n\nconsole.log(k());\n";
    let itself = "import { clash } from \"velt/path\";\n\nconsole.log(clash());\n";
    for main in [calls, itself] {
        let (ok, _, err) = p.velt("check", &format!("{READS}\n{through}"), main, None);
        assert!(!ok && err.contains(REFUSED), "{main}{err}");
        assert!(err.contains("clash.velt"), "{err}");
    }
    let (ok, _, err) = p.velt("check", &format!("{READS}\n{through}"), UNCALLED, None);
    assert!(ok, "{err}");
}
