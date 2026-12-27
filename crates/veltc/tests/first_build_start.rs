//! The first debug build of a program that uses the server package starts lowering from what the
//! servers of `velt cache warm` count (crates/veltc/src/driver/last_counted.rs): the program is then
//! lowered once. One that doesn't use the package is built as before.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn package(name: &str, on: &str) -> String {
    format!(
        "import type {{ Package }} from \"velt/package\";
export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", dependencies: {{{on}}} }};\n"
    )
}

/// Stands in for the server package: a warm-up without it builds none of its servers. A `Shelf` is
/// shared by whoever takes one, and `RegExpMatch` by whoever asks for one.
const SHELF: &str = "export class Shelf { n: number = 0; next: Shelf | null = null; }
export function pair(): Shelf[] {
  const s = new Shelf();
  const bump = () => { s.n += 1; };
  bump();
  return [s, s];
}
";

/// A warm-up's program: `Mine` is counted in it too.
const WARMED: &str = "import { pair } from \"http-server\";
class Mine { v: number = 0; }
function main() {
  const [a, b] = pair();
  const m = new Mine();
  const other = m;
  const bump = () => { other.v += 1; };
  bump();
  console.log(a.n + b.n, m.v);
}
";

/// Another program of the package.
const FIRST: &str = "import { pair } from \"http-server\";
function main() {
  const [a, b] = pair();
  a.n += 1;
  console.log(a.n, b.n);
}
";

/// The same without the package.
const APART: &str = "class Shelf { n: number = 0; }
function main() {
  const a = new Shelf();
  const b = a;
  const bump = () => { b.n += 1; };
  bump();
  console.log(a.n, b.n);
}
";

struct Machine {
    dir: test_dir::TestDir,
}

impl Machine {
    /// A machine with two servers to warm with.
    fn new() -> Machine {
        let dir = test_dir::TestDir::new();
        let root = dir.path();
        write(
            &root.join("packages/http-server/package.velt"),
            &package("http-server", ""),
        );
        write(&root.join("packages/http-server/src/index.velt"), SHELF);
        let server = root.join("share/velt/warm/server");
        let on = |up: &str| format!(" \"http-server\": {{ path: \"{up}packages/http-server\" }} ");
        write(
            &server.join("package.velt"),
            &package("warm", &on("../../../../")),
        );
        write(&server.join("src/one.velt"), WARMED);
        write(
            &server.join("src/two.velt"),
            &WARMED.replace("Mine", "Other"),
        );
        write(&root.join("app/package.velt"), &package("app", &on("../")));
        Machine { dir }
    }

    fn velt(&self, args: &[&str]) -> Output {
        let root = self.dir.path();
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(root)
            .env("VELT_SHARE", root.join("share/velt"))
            .env("VELT_BUILD_CACHE", root.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_UNITS", "off")
            .env("VELT_LOWER_PROFILE", "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
        out
    }

    fn app(&self, name: &str) -> PathBuf {
        self.dir.path().join("app/src").join(name)
    }

    /// Runs `src` as the app's program `name`: what it printed, and the passes its lowering took.
    fn run(&self, name: &str, src: &str) -> (String, usize) {
        let file = self.app(name);
        write(&file, src);
        let out = self.velt(&["run", file.to_str().unwrap()]);
        let err = String::from_utf8_lossy(&out.stderr);
        let pass = |l: &&str| l.starts_with("velt-lower: pass ") && l.contains(" blocks, ");
        let passes = err.lines().filter(pass).count();
        (String::from_utf8_lossy(&out.stdout).into_owned(), passes)
    }
}

#[test]
fn a_first_build_starts_from_the_warm_ups_servers() {
    let machine = Machine::new();
    let (cold, passes) = machine.run("cold.velt", FIRST);
    assert_eq!(cold, "2 2\n");
    assert!(
        passes >= 2,
        "a first build finds the counted types: {passes}"
    );
    let (_, apart) = machine.run("apart_cold.velt", APART);
    assert!(apart >= 2, "{apart}");

    machine.velt(&["cache", "warm"]);
    assert_eq!(machine.run("first.velt", FIRST), (cold.clone(), 1));
    // Without the package there is nothing to start from.
    assert_eq!(machine.run("apart.velt", APART), ("1 1\n".into(), apart));
    // The build after it starts from its own, as after any first build, also when it counts more.
    let edited = FIRST.replace("a.n += 1;", "a.n += 2;");
    assert_eq!(machine.run("first.velt", &edited), ("3 3\n".into(), 1));
    let more = WARMED.replace("m.v)", "m.v, \"more\")");
    assert_eq!(machine.run("first.velt", &more).0, "2 1 more\n");
    assert_eq!(machine.run("first.velt", &more), ("2 1 more\n".into(), 1));
}
