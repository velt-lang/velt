//! The first `velt check` in a second checkout of a repository gives the answer of the first one's, when it
//! reads the same (src/commands/check_kept/elsewhere.rs). What each check says is compared with what one with
//! an empty build cache says there.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

mod no_window;
mod test_dir;

const USED: &str = "its answer is used again";

const MANIFEST: &str = "export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n";
const TWICE: &str = "export function twice(n: number): number { return n * 2; }\n";
const ERROR: &str = "export function twice(n: number): string { return n * 2; }\n";
const WARNED: &str = "const doc = JSON.parseValue('{\"n\":null}');\n\
     export function twice(n: number): number {\n\
     \x20 return doc.get(\"n\")?.isNull() ? 0 : n * 2;\n}\n";

/// What `velt check` gave: exit code, stdout, and stderr without what `VELT_UNITS_SAY` adds.
type Said = (Option<i32>, String, String);

/// What `velt check` says, and whether it was a kept answer.
fn said(cmd: &mut Command) -> (Said, bool) {
    let out = cmd.output().expect("velt check");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let all = text(&out.stderr);
    // Why none was kept, for a test that fails.
    let (said, lines): (Vec<_>, Vec<_>) = all.lines().partition(|l| l.starts_with("velt-units: "));
    println!("{}", said.join("\n"));
    let err = lines.iter().map(|l| format!("{l}\n")).collect();
    let said = (out.status.code(), text(&out.stdout), err);
    (said, all.contains(USED))
}

struct Repository {
    tmp: test_dir::TestDir,
}

impl Repository {
    /// The checkouts `names`, with the package `app` in each.
    fn new(names: &[&str]) -> Repository {
        let tmp = test_dir::TestDir::new();
        let repository = Repository { tmp };
        for name in names {
            std::fs::create_dir_all(repository.path(name).join(".git")).unwrap();
            for (file, text) in [
                ("app/package.velt", MANIFEST),
                (
                    "app/src/main.velt",
                    "import { twice } from \"./twice\";\nconsole.log(twice(4));\n",
                ),
                ("app/src/twice.velt", TWICE),
            ] {
                repository.write(&format!("{name}/{file}"), text);
            }
        }
        repository
    }

    fn path(&self, rel: &str) -> PathBuf {
        // With one kind of slash, as a shell gives it.
        self.tmp.path().join(rel.split('/').collect::<PathBuf>())
    }

    /// Writes a file an hour ago: an answer that goes by one written this moment isn't kept.
    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        file.set_modified(old).unwrap();
    }

    fn check(&self, dir: &str, args: &[&str], cache: &str, keep: &str) -> (Said, bool) {
        said(&mut self.command(env!("CARGO_BIN_EXE_velt").as_ref(), dir, args, cache, keep))
    }

    fn command(&self, velt: &Path, dir: &str, args: &[&str], cache: &str, keep: &str) -> Command {
        let mut cmd = no_window::command(velt);
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if text.starts_with("VELT_") && text != "VELT_ZIG" {
                cmd.env_remove(&name);
            }
        }
        cmd.arg("check")
            .args(args)
            .current_dir(self.path(dir))
            .env("VELT_HOME", self.path("home"))
            .env("VELT_REGISTRY", self.path("home/registry"))
            .env("VELT_BUILD_CACHE", self.path(cache))
            .env(
                "VELT_STD",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
            )
            .env("VELT_UNITS_SAY", "1")
            .env("VELT_CHECK_KEEP", keep);
        cmd
    }

    /// Checks the package in checkout `name`: whether a kept answer was given. What it says is what a check
    /// with nothing kept says.
    fn is_kept(&self, name: &str) -> bool {
        self.is_kept_for(&format!("{name}/app"), &[])
    }

    fn is_kept_for(&self, dir: &str, args: &[&str]) -> bool {
        let (said, kept) = self.check(dir, args, "cache", "always");
        let _ = std::fs::remove_dir_all(self.path("empty"));
        let (fresh, _) = self.check(dir, args, "empty", "always");
        assert_eq!(said, fresh, "{dir} {args:?}, kept: {kept}");
        kept
    }
}

#[test]
fn another_checkout_has_the_answer_of_the_first() {
    // Without errors, with a warning, and with an error: the places in the texts are the same.
    for text in [TWICE, WARNED, ERROR] {
        let r = Repository::new(&["first", "deeper/down/second"]);
        for name in ["first", "deeper/down/second"] {
            r.write(&format!("{name}/app/src/twice.velt"), text);
        }
        assert!(!r.is_kept("first"));
        assert!(r.is_kept("deeper/down/second"), "{text}");
        // From here on it has its own.
        assert!(r.is_kept("deeper/down/second") && r.is_kept("first"));
        // Another question, and the same from another directory.
        assert!(!r.is_kept_for("first/app", &["--json"]));
        assert!(r.is_kept_for("deeper/down/second/app", &["--json"]));
        assert!(!r.is_kept_for("deeper/down/second", &["app/src/main.velt"]));
        assert!(r.is_kept_for("first", &["app/src/main.velt"]));
    }
}

#[test]
fn a_checkout_that_differs_is_checked() {
    let r = Repository::new(&["first", "second", "third"]);
    assert!(!r.is_kept("first"));
    r.write("second/app/src/twice.velt", ERROR);
    assert!(!r.is_kept("second"), "an edit");
    // Two versions, wherever they are.
    r.write("third/app/src/twice.velt", ERROR);
    assert!(r.is_kept("third"));
    r.write("third/app/src/twice.velt", TWICE);
    assert!(r.is_kept("third"), "the edit taken back");
    // A module more, one less, another manifest.
    let r = Repository::new(&["first", "second", "third", "fourth"]);
    assert!(!r.is_kept("first"));
    r.write("second/app/src/more.velt", "const a: string = 1;\n");
    assert!(!r.is_kept("second"), "a new module");
    std::fs::remove_file(r.path("third/app/src/twice.velt")).unwrap();
    assert!(!r.is_kept("third"), "a module less");
    r.write(
        "fourth/app/package.velt",
        &MANIFEST.replace("0.1.0", "0.2.0"),
    );
    assert!(!r.is_kept("fourth"), "another manifest");
}

/// What is looked for above a checkout may be there above the other one.
#[test]
fn what_lies_above_the_other_checkout_counts() {
    let r = Repository::new(&["first", "around/second"]);
    assert!(!r.is_kept("first"));
    r.write(
        "around/velt.workspace.velt",
        "export const workspace: Workspace = { members: [\"second/app\"] };\n",
    );
    assert!(!r.is_kept("around/second"), "a workspace around it");
    let r = Repository::new(&["first", "around/second"]);
    assert!(!r.is_kept("first"));
    r.write(
        "around/package.local.velt",
        "export const local: Local = {};\n",
    );
    assert!(!r.is_kept("around/second"), "a local file above it");
}

/// An answer that read something by where the checkout lies says nothing of another one.
#[test]
fn what_names_a_place_is_of_that_place() {
    // A package outside the checkouts.
    let r = Repository::new(&["first", "second"]);
    r.write(
        "lib/package.velt",
        "export const pkg: Package = { name: \"lib\", version: \"0.1.0\" };\n",
    );
    r.write("lib/src/lib.velt", "export const one: number = 1;\n");
    for name in ["first", "second"] {
        let on = MANIFEST.replace(" };", ", dependencies: { lib: { path: \"../../lib\" } } };");
        r.write(&format!("{name}/app/package.velt"), &on);
        let main = "import { one } from \"lib\";\nconsole.log(one);\n";
        r.write(&format!("{name}/app/src/main.velt"), main);
    }
    assert!(!r.is_kept("first"));
    assert!(!r.is_kept("second"), "it read a package outside");
    assert!(r.is_kept("second"), "in its own place it is kept");
    // One inside is of the checkout.
    let r = Repository::new(&["first", "second"]);
    for name in ["first", "second"] {
        r.write(
            &format!("{name}/lib/package.velt"),
            "export const pkg: Package = { name: \"lib\", version: \"0.1.0\" };\n",
        );
        let lib = "export const one: number = 1;\n";
        r.write(&format!("{name}/lib/src/lib.velt"), lib);
        let on = MANIFEST.replace(" };", ", dependencies: { lib: { path: \"../lib\" } } };");
        r.write(&format!("{name}/app/package.velt"), &on);
        let main = "import { one } from \"lib\";\nconsole.log(one);\n";
        r.write(&format!("{name}/app/src/main.velt"), main);
    }
    assert!(!r.is_kept("first"));
    assert!(r.is_kept("second"));
    r.write("second/lib/src/lib.velt", "export const one: string = 1;\n");
    assert!(!r.is_kept("second"), "an edit in the package beside");

    // A source that has the first one's path in it.
    let r = Repository::new(&["first", "second"]);
    let text = format!("// {}\n{TWICE}", r.path("first").display());
    for name in ["first", "second"] {
        r.write(&format!("{name}/app/src/twice.velt"), &text);
    }
    assert!(!r.is_kept("first"));
    assert!(!r.is_kept("second"));
}

/// The last versions stay, and those used last.
#[test]
fn many_versions_have_their_answers() {
    let r = Repository::new(&["first", "second"]);
    let version = |name: &str, n: usize| {
        let text = format!("{TWICE}export const version = {n};\n");
        r.write(&format!("{name}/app/src/twice.velt"), &text);
    };
    for n in 0..8 {
        version("first", n);
        assert!(!r.is_kept("first"), "version {n}");
    }
    version("second", 0);
    assert!(r.is_kept("second"), "the oldest");
    version("first", 8);
    assert!(!r.is_kept("first"));
    version("second", 1);
    assert!(!r.is_kept("second"), "the one used least recently went");
    version("first", 0);
    assert!(r.is_kept("first"));
}

/// `VELT_CHECK_KEEP=compare` checks as well, and says when a kept answer is another.
#[test]
fn a_kept_answer_can_be_compared() {
    let r = Repository::new(&["first", "second"]);
    let (first, _) = r.check("first/app", &[], "cache", "compare");
    let (second, kept) = r.check("second/app", &[], "cache", "compare");
    assert!(kept && first == second, "{second:?}");
}

/// Files of the same name and place under another name of the package.
#[test]
fn another_package_is_another_program() {
    let r = Repository::new(&["first", "second"]);
    assert!(!r.is_kept("first"));
    r.write(
        "second/app/package.velt",
        &MANIFEST.replace("\"app\"", "\"other\""),
    );
    assert!(!r.is_kept("second"));
    assert!(Path::new(&r.path("second/app/package.velt")).is_file());
}

/// A file in no package is found by its place in the repository; in none it is of its own place alone.
#[test]
fn a_file_without_a_package_has_a_place_in_its_repository() {
    let r = Repository::new(&["first", "second", "plain"]);
    std::fs::remove_dir_all(r.path("plain/.git")).unwrap();
    for name in ["first", "second", "plain"] {
        std::fs::remove_file(r.path(name).join("app/package.velt")).unwrap();
    }
    let main = ["src/main.velt"];
    assert!(!r.is_kept_for("first/app", &main));
    assert!(r.is_kept_for("second/app", &main));
    r.write("second/app/src/twice.velt", ERROR);
    assert!(!r.is_kept_for("second/app", &main));
    assert!(!r.is_kept_for("plain/app", &main));
    assert!(r.is_kept_for("plain/app", &main));
}

/// A worktree of git's has a file `.git`, and velt has written nothing in it yet: a listing of its first
/// directory is as the one of the repository, which was built in.
#[test]
fn a_new_worktree_is_as_the_repository_that_was_built_in() {
    let r = Repository::new(&["first", "second", "third"]);
    for name in ["first", "second", "third"] {
        std::fs::remove_dir(r.path(name).join(".git")).unwrap();
        // The program beside `.git`, so the directory with it is listed.
        for file in ["main.velt", "twice.velt"] {
            let (from, to) = (format!("{name}/app/src/{file}"), format!("{name}/{file}"));
            let text = std::fs::read_to_string(r.path(&from)).unwrap();
            r.write(&to, &text);
        }
        std::fs::remove_dir_all(r.path(name).join("app")).unwrap();
        r.write(&format!("{name}/package.velt"), MANIFEST);
    }
    std::fs::create_dir_all(r.path("first/.git")).unwrap();
    std::fs::create_dir_all(r.path("first/target/velt")).unwrap();
    r.write("second/.git", "gitdir: ../first/.git/worktrees/second\n");
    r.write("third/.git", "gitdir: ../first/.git/worktrees/third\n");
    let main = ["main.velt"];
    assert!(!r.is_kept_for("first", &main));
    assert!(r.is_kept_for("second", &main));
    std::fs::rename(r.path("third/twice.velt"), r.path("third/thrice.velt")).unwrap();
    assert!(!r.is_kept_for("third", &main), "a file renamed");
}

/// A `package.local.velt` is one checkout's own, in the package or above it.
#[test]
fn a_local_manifest_counts() {
    let local = "export const local: PackageLocal = {};\n";
    for place in ["second/app", "second", "."] {
        let r = Repository::new(&["first", "second", "third"]);
        assert!(!r.is_kept("first"));
        r.write(&format!("{place}/package.local.velt"), local);
        assert!(!r.is_kept("second"), "{place}");
        if place != "." {
            assert!(r.is_kept("third"), "{place}");
        }
    }
}

/// Checks in many checkouts at once say what each one alone does.
#[test]
fn checkouts_checked_at_once_have_their_own_answers() {
    let names = ["a", "b", "c", "d", "e", "f"];
    let r = Repository::new(&names);
    for (i, name) in names.iter().enumerate() {
        let text = [TWICE, ERROR, WARNED][i % 3];
        r.write(&format!("{name}/app/src/twice.velt"), text);
    }
    let ask = |name: &str, cache: &str| r.check(&format!("{name}/app"), &[], cache, "always");
    let alone = names.map(|name| ask(name, &format!("alone-{name}")).0);
    for round in 0..3 {
        std::thread::scope(|s| {
            let checks = names.map(|name| s.spawn(move || ask(name, "cache").0));
            for (check, alone) in checks.into_iter().zip(&alone) {
                assert_eq!(&check.join().unwrap(), alone, "round {round}");
            }
        });
    }
}

/// What a program reads beside its checkout isn't beside another one.
#[test]
fn a_file_outside_the_checkout_is_of_that_checkout() {
    let r = Repository::new(&["first", "deeper/second"]);
    r.write("outside.velt", TWICE);
    let main = "import { twice } from \"../outside\";\nconsole.log(twice(4));\n";
    r.write("first/main.velt", main);
    r.write("deeper/second/main.velt", main);
    assert!(!r.is_kept_for("first", &["main.velt"]));
    assert!(!r.is_kept_for("deeper/second", &["main.velt"]));
}

/// Velt's own directories say nothing of what lies beside them: with `velt` in a `bin`, or `VELT_HOME`, beside
/// the checkouts, what a program finds outside its checkout is no more another one's than elsewhere.
#[test]
fn a_file_beside_velt_itself_is_of_the_checkout_that_finds_it() {
    let beside = "import { twice } from \"../../../lib/l\";\nconsole.log(twice(4));\n";
    let npm = "import { v } from \"left\";\nconsole.log(v + 1);\n";
    let left: [(&str, &str); 3] = [
        ("x/node_modules/left/package.json", "{\"name\":\"left\",\"version\":\"1.0.0\",\"main\":\"index.js\",\"types\":\"index.d.ts\"}"),
        ("x/node_modules/left/index.js", "exports.v = 1;\n"),
        ("x/node_modules/left/index.d.ts", "export declare const v: number;\n"),
    ];
    // Where the second checkout looks is another file, one where the first one had none, or none.
    let cases: [(&str, &[(&str, &str)]); 4] = [
        (beside, &[("lib/l.velt", TWICE), ("x/lib/l.velt", ERROR)]),
        (beside, &[("x/lib/l.velt", TWICE)]),
        (beside, &[("lib/l.velt", TWICE)]),
        (npm, &left),
    ];
    for (main, files) in cases {
        for home in [false, true] {
            let r = Repository::new(&["a", "x/b"]);
            files.iter().for_each(|(file, text)| r.write(file, text));
            for name in ["a", "x/b"] {
                r.write(&format!("{name}/app/src/main.velt"), main);
            }
            let own = Path::new(env!("CARGO_BIN_EXE_velt"));
            let velt = r.path("bin").join(own.file_name().unwrap());
            std::fs::create_dir(r.path("bin")).unwrap();
            let copied = |_| std::fs::copy(own, &velt).map(drop);
            std::fs::hard_link(own, &velt).or_else(copied).unwrap();
            let ask = |name: &str, cache: &str| {
                let velt = if home { own } else { &velt };
                let mut cmd = r.command(velt, &format!("{name}/app"), &[], cache, "always");
                if home {
                    cmd.env("VELT_HOME", r.path("."));
                }
                said(&mut cmd)
            };
            ask("a", "cache");
            let (given, kept) = ask("x/b", "cache");
            assert_eq!(
                given,
                ask("x/b", "empty").0,
                "{files:?} {home}, kept: {kept}"
            );
            assert!(!kept, "{files:?} {home}");
        }
    }
}

/// A program may name a file in velt's cache by the way there, which another checkout has another place at.
#[test]
fn a_way_out_of_the_checkout_is_of_that_checkout() {
    let r = Repository::new(&["first", "deeper/second"]);
    r.write("home/cache/l.velt", TWICE);
    let main = "import { twice } from \"../../../home/cache/l\";\nconsole.log(twice(4));\n";
    for name in ["first", "deeper/second"] {
        r.write(&format!("{name}/app/src/main.velt"), main);
    }
    assert!(!r.is_kept("first"));
    assert!(!r.is_kept("deeper/second"));
    // None at the first one's.
    let r = Repository::new(&["first", "deeper/second"]);
    r.write("home/cache/other.velt", TWICE);
    r.write("deeper/home/cache/l.velt", TWICE);
    for name in ["first", "deeper/second"] {
        r.write(&format!("{name}/app/src/main.velt"), main);
    }
    assert!(!r.is_kept("first"));
    assert!(!r.is_kept("deeper/second"));
    // Up and down in the checkout is no way out.
    let r = Repository::new(&["first", "deeper/second"]);
    for name in ["first", "deeper/second"] {
        let main =
            "import { twice } from \"../../app/src/../src/twice\";\nconsole.log(twice(4));\n";
        r.write(&format!("{name}/app/src/main.velt"), main);
    }
    assert!(!r.is_kept("first"));
    assert!(r.is_kept("deeper/second"));
}

/// A path with a character that JSON and the texts of the compiler's own keys escape, as every one of Windows has.
#[cfg(unix)]
#[test]
fn a_path_that_is_written_in_more_than_one_way_is_a_place_too() {
    let r = Repository::new(&["fir\"st", "sec\\ond", "third"]);
    for name in ["fir\"st", "sec\\ond", "third"] {
        r.write(&format!("{name}/app/src/twice.velt"), ERROR);
    }
    assert!(!r.is_kept("fir\"st"));
    // Which spelling a text from there means can't be told where they are other ones.
    assert!(!r.is_kept("sec\\ond"));
    assert!(!r.is_kept("third"));
    for (first, second) in [("fir\"st", "a\"b"), ("sec\\ond", "c\\d")] {
        let r = Repository::new(&[first, second]);
        for name in [first, second] {
            r.write(&format!("{name}/app/src/twice.velt"), ERROR);
        }
        assert!(!r.is_kept(first));
        assert!(r.is_kept(second), "{second}");
        assert!(!r.is_kept_for(&format!("{first}/app"), &["--json"]));
        assert!(
            r.is_kept_for(&format!("{second}/app"), &["--json"]),
            "{second}"
        );
    }
}

/// A checkout given by another way than its own path, a link here, a short name on Windows: what was read is
/// known by either.
#[cfg(unix)]
#[test]
fn a_checkout_given_by_a_link_has_the_answer_too() {
    let r = Repository::new(&["real/first", "real/second", "real/third"]);
    std::os::unix::fs::symlink(r.path("real"), r.path("link")).unwrap();
    let ask = |way: &str, name: &str| {
        let file = r.path(&format!("{way}/{name}/app/src/main.velt"));
        let args = [file.to_str().unwrap()];
        // Asked from the package, so the question is the same.
        r.is_kept_for(&format!("real/{name}/app"), &args)
    };
    assert!(!ask("link", "first"));
    assert!(ask("link", "second"));
    r.write("real/third/app/src/twice.velt", ERROR);
    assert!(!ask("link", "third"));
}

/// A directory with both kinds of slashes in its name, as programs on Windows give one.
#[test]
fn a_checkout_named_with_both_slashes_has_the_answer_too() {
    let r = Repository::new(&["first", "deeper/second"]);
    let ask = |name: &str, cache: &str| {
        let velt = env!("CARGO_BIN_EXE_velt").as_ref();
        let mut cmd = r.command(velt, name, &[], cache, "always");
        said(cmd.current_dir(r.tmp.path().join(format!("{name}/app"))))
    };
    assert!(!ask("first", "cache").1);
    let (given, kept) = ask("deeper/second", "cache");
    assert!(kept);
    assert_eq!(given, ask("deeper/second", "empty").0);
}
