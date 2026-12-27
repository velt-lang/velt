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

/// How often the successful build `out` lowered its program.
fn passes(out: &Output) -> usize {
    let err = String::from_utf8_lossy(&out.stderr);
    let pass = |l: &&str| l.starts_with("velt-lower: pass ") && l.contains(" blocks, ");
    err.lines().filter(pass).count()
}

/// The files of the cache's entries of `kind`.
fn files(root: &Path, kind: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    for e in std::fs::read_dir(root).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path, kind));
        } else if path.components().any(|c| c.as_os_str() == kind) {
            found.push(path);
        }
    }
    found
}

struct Machine {
    dir: test_dir::TestDir,
    /// `VELT_COUNTED_START=off`: every build is from nothing.
    from_nothing: bool,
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
        write(&root.join("packages/http-server/src/lib.velt"), SHELF);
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
        Machine {
            dir,
            from_nothing: false,
        }
    }

    fn velt(&self, args: &[&str]) -> Output {
        let root = self.dir.path();
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .envs(self.from_nothing.then_some(("VELT_COUNTED_START", "off")))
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

    /// The executable of a debug build (`release`: a `--release` one) of `src` as the app's program
    /// `name`, and the passes its lowering took.
    fn build(&self, name: &str, src: &str, release: bool) -> (Vec<u8>, usize) {
        let (file, exe) = (self.app(name), self.dir.path().join("built"));
        write(&file, src);
        let mut args = vec!["build", file.to_str().unwrap(), "-o", exe.to_str().unwrap()];
        args.extend(release.then_some("--release"));
        let out = self.velt(&args);
        (std::fs::read(&exe).unwrap(), passes(&out))
    }

    /// Runs `src` as the app's program `name`: what it printed, and the passes its lowering took.
    fn run(&self, name: &str, src: &str) -> (String, usize) {
        let file = self.app(name);
        write(&file, src);
        let out = self.velt(&["run", file.to_str().unwrap()]);
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            passes(&out),
        )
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
    // The build after it starts from its own, as after any first build.
    let edited = FIRST.replace("a.n += 1;", "a.n += 2;");
    assert_eq!(machine.run("first.velt", &edited), ("3 3\n".into(), 1));
    let more = WARMED.replace("m.v)", "m.v, \"more\")");
    assert_eq!(machine.run("first.velt", &more).0, "2 1 more\n");

    // Half of a start, or one that isn't what was written, is none.
    let starts = files(&machine.dir.path().join("cache"), "counted-start");
    assert!(!starts.is_empty(), "the warm-up left a start");
    for f in &starts {
        let bytes = std::fs::read(f).unwrap();
        std::fs::write(f, &bytes[..bytes.len() / 2]).unwrap();
    }
    assert_eq!(machine.run("damaged.velt", FIRST), (cold, passes));
}

/// A start would lack what a program uses of the package beyond the warm-up's servers: such a program is
/// built from nothing.
#[test]
fn a_program_that_uses_more_of_the_package_starts_from_nothing() {
    let machine = Machine::new();
    let more = "export function more(): number { return 1; }\n";
    let root = machine.dir.path();
    write(&root.join("packages/http-server/src/more/index.velt"), more);
    let uses = "import { more } from \"http-server/more\";\n".to_string() + FIRST;
    let uses = uses.replace("b.n);", "b.n, more());");
    machine.velt(&["cache", "warm"]);
    let (printed, passes) = machine.run("more.velt", &uses);
    assert_eq!(printed, "2 2 1\n");
    assert!(passes >= 2, "{passes}");
}

/// Its warm-up counts a class of the package that [`FIRST`] doesn't share. That is in the first build
/// alone: after an edit the program is the one a build from nothing gives.
#[test]
fn what_a_start_has_too_much_ends_with_the_first_build() {
    let spare = "export class Spare { n: number = 0; }
export function spare(): Spare[] {
  const s = new Spare();
  const bump = () => { s.n += 1; };
  bump();
  return [s, s];
}
export function alone(): number {
  const s = new Spare();
  return s.n;
}
";
    let first = FIRST.replace("{ pair }", "{ pair, alone }");
    let first = first.replace("b.n);", "b.n, alone());");
    let mut machine = Machine::new();
    let shelf = machine.dir.path().join("packages/http-server/src/lib.velt");
    write(&shelf, &format!("{SHELF}{spare}"));
    for (name, own) in [("one", "Mine"), ("two", "Other")] {
        let src = WARMED
            .replace("Mine", own)
            .replace("{ pair }", "{ pair, spare }");
        let src = src.replace("const m =", "console.log(spare()[0].n);\n  const m =");
        write(
            &machine
                .dir
                .path()
                .join(format!("share/velt/warm/server/src/{name}.velt")),
            &src,
        );
    }
    let edited = first.replace("a.n += 1;", "a.n += 2;");
    machine.velt(&["cache", "warm"]);
    let (warm, passes) = machine.build("main.velt", &first, false);
    assert_eq!(passes, 1);
    let (warm_edited, passes) = machine.build("main.velt", &edited, false);
    assert_eq!(passes, 1);

    machine.from_nothing = true;
    let (cold, passes) = machine.build("main.velt", &first, false);
    assert!(passes >= 2, "{passes}");
    assert!(
        warm != cold,
        "the start counts a class the program doesn't share"
    );
    let (cold_edited, _) = machine.build("main.velt", &edited, false);
    assert!(warm_edited == cold_edited, "the same program after an edit");
}

/// The toolchain's own warm-up servers, and a server that is none of them. After an edit it counts what
/// one built from nothing counts, and two types of arrays more, which it asks for only since they
/// are counted. Another one here is run time a server pays without need: look for what brings it.
#[test]
fn a_servers_first_build_lowers_it_once_and_leaves_two_types_too_many() {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .canonicalize()
        .unwrap();
    let dir = test_dir::TestDir::new();
    // Without the programs beside them, whose objects have no part in it.
    let share = dir.path().join("share/velt");
    let server = share.join("warm/server");
    for name in ["http", "socket", "text"] {
        let file = format!("src/{name}.velt");
        let text = std::fs::read_to_string(root.join("share/velt/warm/server").join(&file));
        write(&server.join(&file), &text.unwrap());
    }
    write(&dir.path().join("share/velt/warm/programs.txt"), "");
    let on = |up: &str| format!(" \"http-server\": {{ path: \"{up}packages/http-server\" }} ");
    write(
        &server.join("package.velt"),
        &package("warm", &on("../../../../")),
    );
    write(
        &dir.path().join("app/package.velt"),
        &package("app", &on("../")),
    );
    copy(
        &root.join("packages/http-server"),
        &dir.path().join("packages/http-server"),
    );
    let hello = std::fs::read_to_string(root.join("examples/http_hello.velt")).unwrap();
    let edited = hello.replacen("console.log(", "console.log(\"edited\"); console.log(", 1);
    let file = dir.path().join("app/src/hello.velt");
    let velt = |cache: &str, start: Option<&str>, args: &[&str]| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(dir.path())
            .env("VELT_SHARE", &share)
            .env("VELT_BUILD_CACHE", dir.path().join(cache))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_LOWER_PROFILE", "1")
            .env("VELT_DEBUG_COUNTED", "1")
            .envs(start.map(|s| ("VELT_COUNTED_START", s)))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    // What the build after an edit counts, and the passes of the first one.
    let build = |cache: &str, start: Option<&str>| {
        let args = ["build", file.to_str().unwrap(), "-o", "hello"];
        write(&file, &hello);
        let first = passes(&velt(cache, start, &args));
        write(&file, &edited);
        let out = velt(cache, None, &args);
        assert_eq!(passes(&out), 1);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        let line = err
            .lines()
            .find_map(|l| l.strip_prefix("velt: counted types: "));
        let names = line.unwrap().split(", ").map(str::to_string);
        (names.collect::<std::collections::BTreeSet<_>>(), first)
    };
    velt("warmed", None, &["cache", "warm"]);
    let (warm, first) = build("warmed", None);
    assert_eq!(first, 1);
    let (cold, first) = build("empty", Some("off"));
    assert!(first >= 2);
    assert!(cold.is_subset(&warm));
    let more: Vec<_> = warm.difference(&cold).collect();
    assert_eq!(more, ["u64[]", "usize[]"]);
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let path = e.unwrap().path();
        let to = to.join(path.file_name().unwrap());
        match path.is_dir() {
            true => copy(&path, &to),
            false => drop(std::fs::copy(&path, &to).unwrap()),
        }
    }
}

/// A release build is made from nothing, warmed or not.
#[test]
fn a_release_build_has_no_start() {
    let machine = Machine::new();
    let (_, passes) = machine.build("main.velt", FIRST, true);
    machine.velt(&["cache", "warm"]);
    assert_eq!(machine.build("main.velt", FIRST, true).1, passes);
    assert!(passes >= 2);
}
