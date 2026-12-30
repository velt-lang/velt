//! The first debug build of a program that uses a package starts lowering from what the programs the
//! compiler made up of the package count (`velt cache warm-packages`, crates/veltc/src/driver/last_counted.rs):
//! the program is then lowered once. One that doesn't use the package is built as before.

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

/// A `Shelf` is shared by whoever takes one.
const SHELF: &str = "export class Shelf { n: number = 0; next: Shelf | null = null; }
export function pair(): Shelf[] {
  const s = new Shelf();
  const bump = () => { s.n += 1; };
  bump();
  return [s, s];
}
";

/// A program of the package.
const FIRST: &str = "import { pair } from \"shelf\";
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

struct Built {
    /// The passes its lowering took.
    passes: usize,
    /// The types it counts in the end.
    counted: String,
    exe: Vec<u8>,
}

struct Machine {
    dir: test_dir::TestDir,
    /// `VELT_COUNTED_START`: `off`, every build is from nothing.
    start: Option<&'static str>,
}

impl Machine {
    /// A machine with a package and an app that depends on it.
    fn new() -> Machine {
        let dir = test_dir::TestDir::new();
        let root = dir.path();
        write(&root.join("shelf/package.velt"), &package("shelf", ""));
        write(&root.join("shelf/src/lib.velt"), SHELF);
        let on = " shelf: { path: \"../shelf\" } ";
        write(&root.join("app/package.velt"), &package("app", on));
        Machine { dir, start: None }
    }

    /// Has the package compiled ahead.
    fn warm(&self) {
        self.warm_names(&["shelf"]);
    }

    fn warm_names(&self, names: &[&str]) {
        let app = self.dir.path().join("app");
        let args = ["cache", "warm-packages", "--dir", app.to_str().unwrap()];
        let said = String::from_utf8(self.velt(&args).stderr).unwrap();
        for name in names {
            assert!(
                said.contains(&format!("compiling `{name}` ahead: done")),
                "{said}"
            );
        }
    }

    fn velt(&self, args: &[&str]) -> Output {
        let root = self.dir.path();
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .envs(self.start.map(|s| ("VELT_COUNTED_START", s)))
            .args(args)
            .current_dir(root)
            .env("VELT_SHARE", root.join("share"))
            // A package in a directory has contents that may change: taken for a fixed one.
            .env("VELT_UNITS_PACKAGES", "all")
            .env("VELT_BUILD_CACHE", root.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_UNITS", "off")
            .env("VELT_LOWER_PROFILE", "1")
            .env("VELT_DEBUG_COUNTED", "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
        out
    }

    fn app(&self, name: &str) -> PathBuf {
        self.dir.path().join("app/src").join(name)
    }

    /// A debug build (`release`: a `--release` one) of `src` as the app's program `name`.
    fn build(&self, name: &str, src: &str, release: bool) -> Built {
        let exe = format!("built{}", std::env::consts::EXE_SUFFIX);
        let (file, exe) = (self.app(name), self.dir.path().join(exe));
        write(&file, src);
        let mut args = vec!["build", file.to_str().unwrap(), "-o", exe.to_str().unwrap()];
        args.extend(release.then_some("--release"));
        let out = self.velt(&args);
        let err = String::from_utf8_lossy(&out.stderr);
        let mut counted: Vec<String> = (err.lines())
            .filter(|l| l.starts_with("velt: counted types:"))
            .map(str::to_string)
            .collect();
        Built {
            passes: passes(&out),
            counted: counted.pop().expect("the counted types"),
            exe: std::fs::read(&exe).unwrap(),
        }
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
fn a_first_build_starts_from_what_the_package_shares() {
    let machine = Machine::new();
    let (cold, passes) = machine.run("cold.velt", FIRST);
    assert_eq!(cold, "2 2\n");
    assert!(
        passes >= 2,
        "a first build finds the counted types: {passes}"
    );
    let (_, apart) = machine.run("apart_cold.velt", APART);
    assert!(apart >= 2, "{apart}");

    machine.warm();
    assert_eq!(machine.run("first.velt", FIRST), (cold.clone(), 1));
    // A relative import with the very same module path and code is not that package.
    write(&machine.app("shelf.velt"), SHELF);
    let local = FIRST.replace("\"shelf\"", "\"./shelf\"");
    assert_eq!(machine.run("local.velt", &local), (cold.clone(), passes));
    // Without the package there is nothing to start from.
    assert_eq!(machine.run("apart.velt", APART), ("1 1\n".into(), apart));
    // The build after it starts from its own, as after any first build.
    let edited = FIRST.replace("a.n += 1;", "a.n += 2;");
    assert_eq!(machine.run("first.velt", &edited), ("3 3\n".into(), 1));
    // A part of a start, or one that isn't what was written, is none. (A file has room for two.)
    let starts = files(&machine.dir.path().join("cache"), "counted-start");
    assert!(!starts.is_empty(), "the package left a start");
    for f in &starts {
        let bytes = std::fs::read(f).unwrap();
        std::fs::write(f, &bytes[..bytes.len() / 5]).unwrap();
    }
    assert_eq!(machine.run("damaged.velt", FIRST), (cold, passes));
}

#[test]
fn a_type_alias_alone_does_not_displace_a_package_with_code() {
    let m = Machine::new();
    let root = m.dir.path();
    write(&root.join("aaa/package.velt"), &package("aaa", ""));
    write(&root.join("aaa/src/lib.velt"), SHELF);
    write(
        &root.join("aaa/src/only.velt"),
        "export type Count = number;\n",
    );
    let deps = r#"aaa: { path: "../aaa" }, shelf: { path: "../shelf" }"#;
    write(&root.join("app/package.velt"), &package("app", deps));
    m.warm_names(&["aaa", "shelf"]);
    let src = "import type { Count } from \"aaa/only\";\n".to_string() + FIRST;
    let src = src.replace("a.n += 1;", "const one: Count = 1; a.n += one;");
    assert_eq!(m.run("typed.velt", &src), ("2 2\n".into(), 1));
}

#[test]
fn a_scoped_package_starts_with_its_own_types() {
    let m = Machine::new();
    let root = m.dir.path();
    write(&root.join("shelf/package.velt"), &package("@shop/bin", ""));
    let deps = r#""@shop/bin": { path: "../shelf" }"#;
    write(&root.join("app/package.velt"), &package("app", deps));
    m.warm_names(&["@shop/bin"]);
    let src = FIRST.replace("shelf", "@shop/bin");
    assert_eq!(m.run("scoped.velt", &src), ("2 2\n".into(), 1));
}

/// A start would lack what a program uses of the package beyond its main module: such a program is
/// built from nothing.
#[test]
fn a_program_that_uses_more_of_the_package_starts_from_nothing() {
    let machine = Machine::new();
    let more = "export function more(): number { return 1; }\n";
    let root = machine.dir.path();
    write(&root.join("shelf/src/more/index.velt"), more);
    let uses = "import { more } from \"shelf/more\";\n".to_string() + FIRST;
    let uses = uses.replace("b.n);", "b.n, more());");
    machine.warm();
    let (printed, passes) = machine.run("more.velt", &uses);
    assert_eq!(printed, "2 2 1\n");
    assert!(passes >= 2, "{passes}");
}

/// The package shares a class of its own that the program doesn't. That is in the first build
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
    let shelf = machine.dir.path().join("shelf/src/lib.velt");
    write(&shelf, &format!("{SHELF}{spare}"));
    let edited = first.replace("a.n += 1;", "a.n += 2;");
    machine.warm();
    let warm = machine.build("main.velt", &first, false);
    assert_eq!(warm.passes, 1);
    let warm_edited = machine.build("main.velt", &edited, false);
    assert_eq!(warm_edited.passes, 1);

    machine.start = Some("off");
    let cold = machine.build("main.velt", &first, false);
    assert!(cold.passes >= 2, "{}", cold.passes);
    assert_ne!(
        warm.counted, cold.counted,
        "the start counts a class the program doesn't share"
    );
    let cold_edited = machine.build("main.velt", &edited, false);
    assert_eq!(warm_edited.counted, cold_edited.counted);
    // Elsewhere two links of the same objects needn't be the same bytes: macOS gives each a build
    // id of its own.
    if cfg!(target_os = "linux") {
        assert!(
            warm_edited.exe == cold_edited.exe,
            "the same program after an edit"
        );
    }
}

/// A part of std that only another function of the package uses: the start names it, and its code would be asked
/// for of a program that hasn't loaded it. Such a program is built from nothing, also when it is told to start
/// from that.
#[test]
fn a_start_that_names_more_of_std_than_the_program_uses_is_none() {
    let stamp = "export function stamp(): string {
  const all: any[] = [new Date(0)];
  return `${all[0]}`;
}
";
    let mut machine = Machine::new();
    let shelf = machine.dir.path().join("shelf/src/lib.velt");
    write(&shelf, &format!("{SHELF}{stamp}"));
    machine.warm();
    let (printed, passes) = machine.run("plain.velt", FIRST);
    assert_eq!(printed, "2 2\n");
    assert!(passes >= 2, "{passes}");
    machine.start = Some("shelf");
    assert_eq!(machine.run("told.velt", FIRST), (printed, passes));
    machine.start = None;
    let uses = FIRST.replace("{ pair }", "{ pair, stamp }");
    let uses = uses.replace("b.n);", "b.n, stamp().length > 9);");
    // The passes, and what the first of them found shared.
    let start = |machine: &Machine, name: &str| {
        let file = machine.app(name);
        write(&file, &uses);
        let out = machine.velt(&["run", file.to_str().unwrap()]);
        assert_eq!(String::from_utf8_lossy(&out.stdout), "2 2 true\n");
        let err = String::from_utf8_lossy(&out.stderr);
        let mut lines = err.lines();
        let found = lines.find(|l| l.starts_with("velt-lower: pass 0 grew: "));
        (self::passes(&out), found.unwrap_or_default().to_string())
    };
    let (passes, found) = start(&machine, "uses.velt");
    machine.start = Some("off");
    let (cold, all) = start(&machine, "cold.velt");
    assert!(all.contains("roots") && !found.contains("roots"), "{found}");
    assert!(passes <= cold, "{passes} of {cold}");
}

/// A release build is made from nothing, warmed or not.
#[test]
fn a_release_build_has_no_start() {
    let machine = Machine::new();
    let passes = machine.build("main.velt", FIRST, true).passes;
    machine.warm();
    assert_eq!(machine.build("main.velt", FIRST, true).passes, passes);
    assert!(passes >= 2);
}
