//! `velt check` run again with nothing changed gives the last check's answer without checking, and
//! checks again after anything that could change it (src/commands/check_kept.rs). What a check
//! says after each change is compared with what one with an empty build cache says.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

mod no_window;
mod test_dir;

/// What `velt check` gave: exit code, stdout, stderr without what `VELT_UNITS_SAY` adds, and
/// whether it was the last check's answer.
#[derive(Debug, PartialEq, Eq)]
struct Said {
    code: Option<i32>,
    out: String,
    err: String,
    again: bool,
}

struct Tree {
    tmp: test_dir::TestDir,
}

const USED: &str = "its answer is used again";

impl Tree {
    fn new(files: &[(&str, &str)]) -> Tree {
        let tree = Tree {
            tmp: test_dir::TestDir::new(),
        };
        files.iter().for_each(|(rel, text)| tree.write(rel, text));
        // The setup files are settled (an hour old), so the first check keeps its answer: a manifest
        // written this instant isn't kept until it is settled (`check_kept::project_settled`).
        let old = SystemTime::now() - Duration::from_secs(3600);
        for (rel, _) in files {
            set_time(&tree.path(rel), old);
        }
        tree
    }

    /// A package `app` with a module and a test.
    fn package() -> Tree {
        Tree::new(&[
            (
                "app/package.velt",
                "export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n",
            ),
            (
                "app/src/main.velt",
                "import { twice } from \"./twice\";\nconsole.log(twice(4));\n",
            ),
            (
                "app/src/twice.velt",
                "export function twice(n: number): number { return n * 2; }\n",
            ),
            (
                "app/tests/twice.test.velt",
                "import { twice } from \"../src/twice\";\nexport const four = twice(2);\n",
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

    fn command(&self, cache: &str, ask: &Ask) -> std::process::Command {
        let exe = ask.velt.clone();
        let exe = exe.unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_velt")));
        let mut cmd = no_window::command(exe);
        cmd.arg("check").args(&ask.args);
        cmd.current_dir(self.path(ask.dir));
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if text.starts_with("VELT_") && text != "VELT_ZIG" {
                cmd.env_remove(&name);
            }
        }
        cmd.env("VELT_HOME", self.path("home"))
            .env("VELT_REGISTRY", self.path("home/registry"))
            .env("VELT_BUILD_CACHE", self.path(cache))
            .env("VELT_UNITS_SAY", "1")
            .env("VELT_CHECK_KEEP", "always")
            .envs(ask.env.iter().cloned());
        cmd
    }

    fn ask(&self, cache: &str, ask: &Ask) -> Said {
        said(self.command(cache, ask).output().expect("velt check"))
    }

    /// What a check says that has no earlier one's answer.
    fn fresh(&self, ask: &Ask) -> Said {
        let _ = std::fs::remove_dir_all(self.path("empty"));
        self.ask("empty", ask)
    }

    /// Asked twice, the second answer is the first.
    fn kept(&self, ask: &Ask) -> Said {
        self.ask("cache", ask);
        let second = self.ask("cache", ask);
        assert!(second.again, "checked again: {ask:?}\n{second:?}");
        assert_eq!(told(&second), told(&self.fresh(ask)), "{ask:?}");
        second
    }

    /// After `change` a check of `ask` runs, and says what one with an empty cache does.
    fn changed(&self, ask: &Ask, what: &str, change: impl FnOnce()) {
        self.kept(ask);
        change();
        let third = self.ask("cache", ask);
        assert!(!third.again, "{what}: the last answer was used\n{third:?}");
        assert_eq!(told(&third), told(&self.fresh(ask)), "{what}");
    }
}

/// How `velt check` is asked.
#[derive(Clone, Debug)]
struct Ask {
    dir: &'static str,
    args: Vec<&'static str>,
    env: Vec<(&'static str, std::ffi::OsString)>,
    velt: Option<PathBuf>,
}

fn ask(args: &[&'static str]) -> Ask {
    Ask {
        dir: "app",
        args: args.to_vec(),
        env: vec![],
        velt: None,
    }
}

impl Ask {
    fn with(mut self, name: &'static str, value: impl Into<std::ffi::OsString>) -> Ask {
        self.env.push((name, value.into()));
        self
    }
}

fn said(out: std::process::Output) -> Said {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let all = text(&out.stderr);
    let mut err = String::new();
    for line in all.lines().filter(|l| !l.starts_with("velt-units: ")) {
        err.push_str(line);
        err.push('\n');
    }
    Said {
        code: out.status.code(),
        out: text(&out.stdout),
        err,
        again: all.contains(USED),
    }
}

/// What a user sees of `said`.
fn told(said: &Said) -> (Option<i32>, &str, &str) {
    (said.code, &said.out, &said.err)
}

const ERROR: &str = "export function twice(n: number): string { return n * 2; }\n";
const WARNED: &str = "const doc = JSON.parseValue('{\"n\":null}');\n\
     export function twice(n: number): number {\n\
     \x20 return doc.get(\"n\")?.isNull() ? 0 : n * 2;\n}\n";

#[test]
fn an_unchanged_program_is_checked_once() {
    let t = Tree::package();
    let clean = t.kept(&ask(&[]));
    assert_eq!(clean.code, Some(0), "{clean:?}");
    // Each question has its own answer, and a file alone is one.
    for args in [
        &["--json"][..],
        &["src/main.velt"],
        &["--target", "aarch64-unknown-linux-gnu"],
    ] {
        assert_eq!(t.kept(&ask(args)).code, Some(0), "{args:?}");
    }
    let warned = Tree::package();
    warned.write("app/src/twice.velt", WARNED);
    let said = warned.kept(&ask(&[]));
    assert!(
        said.code == Some(0) && said.err.contains("warning"),
        "{said:?}"
    );
    let wrong = Tree::package();
    wrong.write("app/src/twice.velt", ERROR);
    let said = wrong.kept(&ask(&[]));
    assert!(
        said.code == Some(1) && said.err.contains("error"),
        "{said:?}"
    );
    let json = wrong.kept(&ask(&["--json"]));
    assert!(
        json.code == Some(1) && json.out.contains("\"error\""),
        "{json:?}"
    );
    // A syntax error's other findings too.
    wrong.write(
        "app/src/twice.velt",
        "export function twice( { return 1; }\n",
    );
    assert_eq!(wrong.kept(&ask(&[])).code, Some(1));
}

#[test]
fn the_paths_and_the_colors_are_those_asked_for() {
    let t = Tree::package();
    t.write("app/src/twice.velt", ERROR);
    let here = t.kept(&ask(&["src/main.velt"]));
    let mut up = ask(&["app/src/main.velt"]);
    up.dir = ".";
    let above = t.ask("cache", &up);
    assert!(!above.again && above.err != here.err, "{above:?}");
    assert_eq!(told(&above), told(&t.fresh(&up)));
    let colored = ask(&["src/main.velt"]).with("CLICOLOR_FORCE", "1");
    assert_eq!(told(&t.ask("cache", &colored)), told(&t.fresh(&colored)));
    t.kept(&colored);
}

#[test]
fn a_changed_source_or_a_new_one_is_checked() {
    let t = Tree::package();
    let all = ask(&[]);
    t.changed(&all, "an edit", || t.write("app/src/twice.velt", ERROR));
    t.changed(&all, "the edit taken back", || {
        t.write(
            "app/src/twice.velt",
            "export function twice(n: number): number { return n + n; }\n",
        );
    });
    t.changed(&all, "an edited test", || {
        t.write(
            "app/tests/twice.test.velt",
            "export const four: string = 4;\n",
        );
    });
    t.changed(&all, "a test removed", || {
        std::fs::remove_file(t.path("app/tests/twice.test.velt")).expect("remove");
    });
    t.changed(&all, "a new module", || {
        t.write("app/src/deep/new.velt", "const a: string = 1;\n")
    });
    // In a directory no import looks in.
    t.changed(&all, "another beside it", || {
        t.write("app/src/deep/more.velt", ERROR)
    });
    std::fs::remove_file(t.path("app/src/deep/more.velt")).expect("remove");
    t.changed(&all, "a module removed", || {
        std::fs::remove_file(t.path("app/src/deep/new.velt")).expect("remove");
    });
    let file = ask(&["src/main.velt"]);
    t.changed(&file, "a file the import finds as well", || {
        t.write("app/src/twice.ts", "export const twice = 1;\n");
    });
    std::fs::remove_file(t.path("app/src/twice.ts")).expect("remove");
    // Of the same size, and with the same time as before.
    let path = t.path("app/src/twice.velt");
    let time = SystemTime::now() - Duration::from_secs(3600);
    set_time(&path, time);
    t.changed(&file, "an edit of the same size", || {
        let text = std::fs::read_to_string(&path).expect("read");
        std::fs::write(&path, text.replace("n + n", "n + m")).expect("write");
    });
    // Touched, not changed.
    t.write(
        "app/src/twice.velt",
        "export function twice(n: number): number { return n; }\n",
    );
    t.kept(&file);
    set_time(&path, time);
    assert!(t.ask("cache", &file).again, "a new time alone is no change");
}

fn set_time(path: &Path, time: SystemTime) {
    let file = std::fs::File::options().write(true).open(path);
    file.and_then(|f| f.set_modified(time))
        .expect("set the time");
}

#[test]
fn a_changed_manifest_lockfile_or_setting_is_checked() {
    let t = Tree::package();
    let all = ask(&[]);
    t.changed(&all, "the manifest", || {
        t.write(
            "app/package.velt",
            "export const pkg: Package = { name: \"app\", version: \"0.1.0\", \
             lint: { perf: \"warn\" } };\n",
        );
    });
    let t = Tree::package();
    t.changed(&all, "a lockfile", || t.write("app/velt.lock.json", "{}\n"));
    let t = Tree::package();
    t.changed(&all, "a workspace around it", || {
        t.write(
            "velt.workspace.velt",
            "export const workspace: Workspace = { members: [\"app\"] };\n",
        );
    });
    let t = Tree::package();
    t.kept(&all);
    for other in [
        ask(&["--target", "x86_64-pc-windows-msvc"]),
        all.clone().with("VELT_SUPPORT_LIB", "elsewhere"),
    ] {
        assert!(!t.ask("cache", &other).again, "{other:?}");
    }
    // Where the packages are checked, with std or with the program: each has an answer of its own.
    for (name, value) in [
        ("VELT_UNITS_PACKAGES", "off"),
        ("VELT_UNITS_PACKAGES", "all"),
        ("VELT_UNITS_RELEASE", "v0.6.0"),
    ] {
        let other = all.clone().with(name, value);
        assert!(!t.ask("cache", &other).again, "{name}={value}");
        assert!(t.ask("cache", &other).again, "{name}={value}");
    }
    // Settings that print or try something, and the ways of asking that are never kept.
    for other in [
        all.clone().with("VELT_SEMA_TIMINGS", "1"),
        all.clone().with("VELT_BUILD_STAMP", "off"),
        ask(&["--perf"]),
        ask(&["--ts-compat"]),
        ask(&["--fix"]),
        ask(&["--no-generators"]),
        ask(&["--verbose"]),
    ] {
        t.ask("cache", &other);
        assert!(!t.ask("cache", &other).again, "{other:?}");
    }
}

/// The variables the launcher sets for the velt it runs, as its source has them: one it sets newly is
/// here too, and has to be known to `stamp::CHOOSES_VELT` or to be asked for.
fn set_by_the_launcher() -> Vec<&'static str> {
    const RUNS: &str = include_str!("../../../packages/velt-launcher/src/run_toolchain.velt");
    const CONTEXT: &str = include_str!("../../../packages/velt-launcher/src/context.velt");
    let of = |constant: &str| -> &'static str {
        let line = (RUNS.lines().chain(CONTEXT.lines()))
            .find(|l| l.contains("const ") && l.contains(constant) && l.contains('='));
        let value = line.and_then(|l| l.split('"').nth(1));
        value.unwrap_or_else(|| panic!("no value of {constant}"))
    };
    let calls = RUNS.split("setEnv(").skip(1);
    let names = calls.map(|c| c.split([',', ')']).next().unwrap_or_default().trim());
    names
        .map(|n| {
            n.strip_prefix('"')
                .map_or_else(|| of(n), |n| n.trim_end_matches('"'))
        })
        .collect()
}

/// `tests/launcher_answers.rs` asks through the launcher itself.
#[test]
fn how_velt_was_started_is_no_part_of_the_question() {
    let mut names = set_by_the_launcher();
    // Which `velt` the compiler asks, as that one says itself where it starts the compiler.
    names.retain(|name| *name != "VELT_CLI");
    assert!(names.contains(&"VELT_TOOLCHAIN_SELECTED"), "{names:?}");
    for name in &names {
        let t = Tree::package();
        let plain = ask(&[]);
        let started = plain.clone().with(name, "0.6.0 (the default)");
        t.kept(&started);
        // The same answer for every value, and for a velt started directly.
        let other = plain.clone().with(name, "0.6.0 (+0.6.0)");
        assert!(t.ask("cache", &other).again, "{name}");
        assert!(t.ask("cache", &plain).again, "{name}");
    }
}

/// std copied to `rel`, its files an hour old.
fn std_at(t: &Tree, rel: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let to = t.path(rel);
    let mut work = vec![from.clone()];
    let time = SystemTime::now() - Duration::from_secs(3600);
    while let Some(dir) = work.pop() {
        let into = to.join(dir.strip_prefix(&from).expect("below std"));
        std::fs::create_dir_all(&into).expect("dir");
        for e in std::fs::read_dir(&dir).expect("std").flatten() {
            let path = e.path();
            if path.is_dir() {
                work.push(path);
            } else {
                let copy = into.join(e.file_name());
                std::fs::copy(&path, &copy).expect("copy");
                set_time(&copy, time);
            }
        }
    }
    to
}

#[test]
fn another_std_or_compiler_is_asked_again() {
    let t = Tree::package();
    let std = std_at(&t, "std");
    let all = ask(&[]).with("VELT_STD", &std);
    t.changed(&all, "an edited file of std", || {
        let file = std.join("prelude/array.velt");
        let text = std::fs::read_to_string(&file).expect("std/prelude");
        std::fs::write(&file, format!("{text}// more\n")).expect("write");
        set_time(&file, SystemTime::now() - Duration::from_secs(1800));
    });
    // By std's unit (tests/units_auto.rs) a check reads none of these.
    let unit = (all.clone())
        .with("VELT_UNITS", "2")
        .with("VELT_UNITS_DISK", t.path("units"));
    let make = || {
        let made = t.ask("cache", &unit.clone().with("VELT_UNITS_MAKE", "1"));
        assert_eq!(made.code, Some(0), "{made:?}");
        let units = std::fs::read_dir(t.path("units")).expect("units");
        assert!(units.count() > 0, "no unit was made");
    };
    make();
    t.changed(&unit, "an edited file of std's unit", || {
        let file = std.join("half/index.velt");
        let text = std::fs::read_to_string(&file).expect("std/half");
        std::fs::write(&file, format!("{text}// more\n")).expect("write");
        set_time(&file, SystemTime::now() - Duration::from_secs(1800));
    });
    make();
    t.changed(&unit, "a new file of std", || {
        std::fs::write(std.join("half/new.velt"), "").expect("write");
        set_time(
            &std.join("half/new.velt"),
            SystemTime::now() - Duration::from_secs(1800),
        );
    });
    let velt = t.path(if cfg!(windows) { "velt2.exe" } else { "velt2" });
    let own = env!("CARGO_BIN_EXE_velt");
    if std::fs::hard_link(own, &velt).is_err() {
        std::fs::copy(own, &velt).expect("copy velt");
    }
    let mut other = all.clone();
    other.velt = Some(velt);
    t.kept(&all);
    assert!(!t.ask("cache", &other).again, "another velt");
}

#[test]
fn a_changed_generator_is_run_again() {
    let gen = |sep: &str| {
        format!(
            "import {{ InstanceRequest, Output }} from \"velt/generate\";\n\
             import {{ sep }} from \"./sep\";\n\
             export function fields(req: InstanceRequest, out: Output): void {{\n\
             \x20 out.line(`return ${{out.literal(sep + \"{sep}\")}};`);\n}}\n"
        )
    };
    let t = Tree::package();
    t.write("app/src/gen.velt", &gen("a"));
    t.write("app/src/sep.velt", "export const sep = \",\";\n");
    t.write(
        "app/src/main.velt",
        "declare generated(\"./gen\") function fields<T>(): string;\n\
         class User { name = \"\"; }\nconsole.log(fields<User>());\n",
    );
    let file = ask(&["src/main.velt"]);
    let first = t.kept(&file);
    assert_eq!(first.code, Some(0), "{first:?}");
    t.changed(&file, "the generator", || {
        t.write("app/src/gen.velt", &gen("b"))
    });
    t.changed(&file, "what it imports", || {
        t.write("app/src/sep.velt", "export const other = 1;\n");
    });
    // It ends with an error now, whose generator's inputs aren't known: never kept.
    t.ask("cache", &file);
    let again = t.ask("cache", &file);
    assert!(again.code == Some(1) && !again.again, "{again:?}");
}

/// A generator that failed for want of something outside the program is run again once it is there.
#[test]
fn a_generator_that_failed_is_run_again() {
    let t = Tree::package();
    t.write(
        "app/src/main.velt",
        "interface User { name: string; }\nconst u: User = { name: \"a\" };\n\
         console.log(JSON.stringify(u));\n",
    );
    let lib = t.path("lib.a");
    let file = ask(&["src/main.velt"]).with("VELT_SUPPORT_LIB", &lib);
    let first = t.ask("cache", &file);
    let again = t.ask("cache", &file);
    assert!(first.code == again.code && !again.again, "{again:?}");
    assert!(again.code == Some(1), "nothing failed: {again:?}");
}

#[test]
fn a_program_with_c_libraries_keeps_nothing() {
    // A C library's headers are searched by the compiler, not read through `vpm::probe`, and the
    // directories searched aren't in the key, so a program with C libraries keeps no answer and is
    // checked every time (#7066). An unchecked library needs no header toolchain to show it.
    let t = Tree::new(&[
        (
            "app/package.velt",
            "export const pkg: Package = { name: \"app\", version: \"0.1.0\", \
             native: { c: { m: { unchecked: true } } }, allowNative: [\"app\"] };\n",
        ),
        ("app/src/main.velt", "console.log(1);\n"),
    ]);
    let all = ask(&[]);
    let first = t.ask("cache", &all);
    assert_eq!(first.code, Some(0), "{first:?}");
    assert!(!first.again, "the first check used an answer: {first:?}");
    // Asked again with the same cache: still checked, never the kept answer.
    let second = t.ask("cache", &all);
    assert!(
        !second.again,
        "a C-library program's answer was kept: {second:?}"
    );
    assert_eq!(told(&second), told(&t.fresh(&all)), "{all:?}");
}

#[test]
fn a_manifest_fresh_at_the_start_is_not_kept() {
    // A manifest changed at or near the run's start may have changed between resolve() reading it to
    // build the graph and the stamp being made; so while it is that fresh, the answer isn't kept —
    // the graph could be of what the file was before (src/commands/check_kept.rs `project_settled`).
    let all = ask(&[]);
    // A settled package keeps its answer (the control).
    Tree::package().kept(&all);
    // The same package whose `package.velt` was just written: its answer is not kept while fresh.
    let t = Tree::package();
    let manifest = std::fs::read_to_string(t.path("app/package.velt")).expect("read");
    t.write("app/package.velt", &manifest); // rewrites it with the current time
    let first = t.ask("cache", &all);
    assert_eq!(first.code, Some(0), "{first:?}");
    let second = t.ask("cache", &all);
    assert!(
        !second.again,
        "a manifest fresh at the start was kept: {second:?}"
    );
    assert_eq!(told(&second), told(&t.fresh(&all)), "{all:?}");
    // Once it is settled, the answer is kept again.
    set_time(
        &t.path("app/package.velt"),
        SystemTime::now() - Duration::from_secs(3600),
    );
    t.kept(&all);
}

#[test]
fn a_damaged_answer_is_none() {
    let t = Tree::package();
    t.write("app/src/twice.velt", ERROR);
    let all = ask(&[]);
    let first = t.kept(&all);
    let mut packs = vec![];
    let mut work = vec![t.path("cache")];
    while let Some(dir) = work.pop() {
        for e in std::fs::read_dir(dir).expect("cache").flatten() {
            let path = e.path();
            if path.is_dir() {
                work.push(path);
            } else if path
                .components()
                .any(|c| c.as_os_str().to_string_lossy().starts_with("check"))
            {
                packs.push(path);
            }
        }
    }
    let bytes: Vec<Vec<u8>> = packs
        .iter()
        .map(|p| std::fs::read(p).expect("read"))
        .collect();
    assert!(bytes.iter().any(|b| b.len() > 1000), "{packs:?}");
    type Damage = fn(&[u8]) -> Vec<u8>;
    let damages: [Damage; 3] = [
        |b| b[..b.len() / 2].to_vec(),
        |b| b.iter().map(|b| b.wrapping_add(1)).collect(),
        |b| {
            let mut b = b.to_vec();
            if let Some(x) = b.iter_mut().rev().nth(20) {
                *x ^= 1;
            }
            b
        },
    ];
    for (i, damage) in damages.iter().enumerate() {
        for (path, bytes) in packs.iter().zip(&bytes) {
            std::fs::write(path, damage(bytes)).expect("write");
        }
        let said = t.ask("cache", &all);
        assert_eq!(told(&said), told(&first), "damage {i}");
        assert!(!said.again, "damage {i}");
        for (path, bytes) in packs.iter().zip(&bytes) {
            std::fs::write(path, bytes).expect("write");
        }
    }
}

#[test]
fn checks_at_once_and_a_file_written_meanwhile_leave_a_right_answer() {
    let t = Tree::package();
    let all = ask(&[]);
    let good = "export function twice(n: number): number { return n * 2; }\n";
    for round in 0..4 {
        let _ = std::fs::remove_dir_all(t.path("cache"));
        let start = |_| {
            let mut cmd = t.command("cache", &all);
            cmd.stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            cmd.spawn().expect("velt check")
        };
        let mut running: Vec<_> = (0..3).map(start).collect();
        // Written over and over until they end, each time as an error or as none.
        let mut writes = round;
        while running
            .iter_mut()
            .any(|c| c.try_wait().expect("wait").is_none())
        {
            writes += 1;
            t.write(
                "app/src/twice.velt",
                if writes % 2 == 0 { good } else { ERROR },
            );
        }
        for child in running {
            let said = said(child.wait_with_output().expect("velt check"));
            assert!(matches!(said.code, Some(0 | 1)), "{said:?}");
        }
        let after = t.ask("cache", &all);
        assert_eq!(told(&after), told(&t.fresh(&all)), "round {round}");
    }
    t.kept(&all);
}
