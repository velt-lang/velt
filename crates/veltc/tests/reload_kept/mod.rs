//! The next start of an unchanged program runs the version the last one ran
//! (docs/internals/design/hot-reload.md, "A version kept on disk").

use std::path::PathBuf;

use super::*;

const RUNS: &str = "velt dev: runs the version kept from the last start";
const BUILT: &str = "velt dev: the version kept from the last start is built here: ";
const KEPT: &str = "velt dev: kept this version for the next start";
const CHECKED: &str = "velt dev: the version handed over is checked";
const STARTED: &str = "velt dev: started";

/// A program in a directory of its own, and a build cache for it.
struct Place {
    dir: TestDir,
    cache: TestDir,
}

fn main_of(text: &str) -> String {
    format!(
        "import {{ part }} from \"./part\";\nasync function main() {{\n  const v = JSON.parseValue(\"1\");\n  v?.isNull();\n  console.log(\"{text}\");\n  while (true) {{\n    console.log(part());\n    await sleep(10);\n  }}\n}}\n"
    )
}

fn part(text: &str) -> String {
    format!("export function part(): string {{ return \"{text}\"; }}\n")
}

impl Place {
    fn new() -> Place {
        let place = Place {
            dir: TestDir::new(),
            cache: TestDir::new(),
        };
        place.save("part.velt", &part("part1"));
        place.save("main.velt", &main_of("one"));
        place
    }

    fn save(&self, name: &str, text: &str) {
        save(&self.dir.path().join(name), text);
    }

    /// `velt dev -v`, a version of which is written 100 ms after a save. (std's hooks are compiled in, so
    /// that the first start is as the next ones.)
    fn start(&self, env: &[(&str, &str)]) -> Dev {
        let cache = self.cache.path().to_string_lossy().into_owned();
        let own = [
            ("VELT_BUILD_CACHE", cache.as_str()),
            ("VELT_PREBUILT_HOOKS", "0"),
            ("VELT_DEV_KEEP", "100"),
        ];
        let env: Vec<_> = own.iter().chain(env).copied().collect();
        let dev = Dev::start_with_env(self.dir.path(), &["-v"], &env);
        says(&dev, Mark::default(), STARTED);
        dev
    }

    /// A first start, whose version is kept.
    fn started() -> Place {
        let place = Place::new();
        let dev = place.start(&[]);
        assert_eq!(count(&dev, RUNS), 0);
        says(&dev, Mark::default(), KEPT);
        place
    }

    /// The file the version is kept in.
    fn file(&self) -> PathBuf {
        fn files(dir: &Path, found: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                match path.is_dir() {
                    true => files(&path, found),
                    false if path.components().any(|c| c.as_os_str() == "dev-start") => {
                        found.push(path)
                    }
                    false => {}
                }
            }
        }
        let mut found = vec![];
        files(self.cache.path(), &mut found);
        // (The list of what it called lies beside it.)
        found.retain(|f| f.extension().is_none());
        assert_eq!(found.len(), 1, "{found:?}");
        found.remove(0)
    }

    /// The list of the functions `dev` called, once it is written (2 s after its start).
    fn list_of_calls(&self, dev: &Dev) -> PathBuf {
        let calls = self.file().with_extension("calls");
        // timing: a limit on a list that isn't written.
        let limit = std::time::Instant::now() + Duration::from_secs(30);
        while !calls.exists() {
            assert!(std::time::Instant::now() < limit, "{}", dev.transcript());
            std::thread::sleep(Duration::from_millis(20));
        }
        calls
    }

    /// The next start builds the program, for a reason with `why` in it, and it says `text`.
    fn is_built(&self, env: &[(&str, &str)], why: &str, text: &str) {
        let dev = self.start(env);
        prints(&dev, Mark::default(), text);
        let said = dev.transcript();
        assert_eq!(count(&dev, RUNS), 0, "{said}");
        assert!(said.contains(&format!("{BUILT}{why}")), "{why}: {said}");
    }
}

fn says(dev: &Dev, mark: Mark, line: &str) {
    dev.wait_stderr(mark, line)
        .unwrap_or_else(|e| panic!("{e}"));
}

fn prints(dev: &Dev, mark: Mark, line: &str) {
    if dev.wait_stdout(mark, line).is_err() {
        let (out, said) = (dev.stdout_since(mark), dev.stderr_since(Mark::default()));
        let last = &out[out.len().saturating_sub(5)..];
        panic!(
            "no `{line}`, last {last:?}; `velt dev`:\n{}",
            said.join("\n")
        );
    }
}

fn count(dev: &Dev, line: &str) -> usize {
    let said = dev.stderr_since(Mark::default());
    said.iter().filter(|l| l.contains(line)).count()
}

/// It says what it said, the warning too, is checked behind the program, and the next save goes on from that.
#[test]
fn an_unchanged_program_starts_from_the_version_kept() {
    let place = Place::started();
    for _ in 0..2 {
        let dev = place.start(&[]);
        prints(&dev, Mark::default(), "one");
        assert_eq!(count(&dev, RUNS), 1, "{}", dev.transcript());
        assert_eq!(count(&dev, "is never true"), 1, "{}", dev.transcript());
        says(&dev, Mark::default(), CHECKED);
        assert_eq!(count(&dev, KEPT), 0, "it is there");
    }
    let dev = place.start(&[]);
    says(&dev, Mark::default(), CHECKED);
    let mark = dev.mark();
    place.save("part.velt", &part("part2"));
    says(&dev, mark, "velt dev: hot-swapped 1 ");
    prints(&dev, mark, "part2");
    // And that version is the next start's.
    says(&dev, mark, KEPT);
    drop(dev);
    let dev = place.start(&[]);
    prints(&dev, Mark::default(), "part2");
    assert_eq!(count(&dev, RUNS), 1, "{}", dev.transcript());
    says(&dev, Mark::default(), CHECKED);
    // So is one that restarts, which the process it is handed to keeps.
    let mark = dev.mark();
    place.save("main.velt", &main_of("two"));
    says(&dev, mark, KEPT);
    drop(dev);
    let dev = place.start(&[]);
    prints(&dev, Mark::default(), "two");
    assert_eq!(count(&dev, RUNS), 1, "{}", dev.transcript());
}

/// What was edited between two starts is never shown as it was.
#[test]
fn an_edited_program_is_built() {
    let place = Place::started();
    place.save("part.velt", &part("part2"));
    let dev = place.start(&[]);
    prints(&dev, Mark::default(), "part2");
    let out = dev.stdout_since(Mark::default());
    assert!(!out.iter().any(|l| l == "part1"), "{out:?}");
    assert_eq!(count(&dev, RUNS), 0);
    assert_eq!(count(&dev, BUILT), 1);
    says(&dev, Mark::default(), KEPT);
    drop(dev);
    // A file that an import finds now, a manifest, another variable that a build reads.
    place.save("package.velt", "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"a\", version: \"0.1.0\" };\n");
    place.is_built(&[], "what it was built from or with changed", "part2");
}

/// A `package.local.velt` that appears, changes or goes between two starts, beside the package or anywhere
/// else where one is named, brings other packages: the version of those before isn't run.
#[test]
fn a_local_file_changes_what_is_started() {
    let place = Place::new();
    let write = |name: &str, text: &str| {
        let file = place.dir.path().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        // As old as a file nobody works on.
        let before = std::time::SystemTime::now() - Duration::from_secs(60);
        let file = std::fs::File::options().write(true).open(&file).unwrap();
        file.set_modified(before).unwrap();
    };
    for name in ["one", "two", "three"] {
        let pkg = "export const pkg: Package = { name: \"lib\", version: \"0.1.0\" };\n";
        write(&format!("{name}/package.velt"), pkg);
        let lib = format!("export function said(): string {{ return \"{name}\"; }}\n");
        write(&format!("{name}/src/lib.velt"), &lib);
    }
    write("app/package.velt", "export const pkg: Package = { name: \"app\", version: \"0.1.0\", dependencies: { lib: { path: \"../one\" } } };\n");
    write("app/main.velt", "import { said } from \"lib\";\nasync function main() {\n  console.log(`lib ${said()}`);\n  while (true) await sleep(10);\n}\n");
    let local = |file: &str, lib: &str| {
        let lib = format!("dependencies: {{ lib: {{ path: \"{lib}\" }} }}");
        write(
            file,
            &format!("export const local: LocalPackage = {{ {lib} }};\n"),
        );
    };
    let velt = velt_cli::program().to_string_lossy().into_owned();
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let (cache, home) = (
        text(place.cache.path().join("c")),
        text(place.cache.path().join("h")),
    );
    let elsewhere = text(place.dir.path().join("mine.velt"));
    let start = |lib: &str, named: bool| {
        let mut env = vec![
            ("VELT_BUILD_CACHE", cache.as_str()),
            ("VELT_HOME", home.as_str()),
            ("VELT_CLI", velt.as_str()),
            ("VELT_COMPILER", env!("CARGO_BIN_EXE_velt")),
            ("VELT_PREBUILT_HOOKS", "0"),
        ];
        env.extend(named.then_some(("VELT_LOCAL", elsewhere.as_str())));
        let dev = Dev::start_with_env(&place.dir.path().join("app"), &["-v"], &env);
        prints(&dev, Mark::default(), &format!("lib {lib}"));
        // Said after what is counted, on the same stream: what the program prints comes on another.
        says(&dev, Mark::default(), STARTED);
        dev
    };
    // Built where its packages are others than the last start's, then kept, once the lockfile is settled, and run
    // from there.
    let twice = |lib: &str, named: bool| {
        let dev = start(lib, named);
        assert_eq!(count(&dev, RUNS), 0, "{lib}: {}", dev.transcript());
        drop(dev);
        for lock in ["app/velt.lock.json", "app/package.velt"] {
            let text = std::fs::read_to_string(place.dir.path().join(lock)).unwrap();
            write(lock, &text);
        }
        // (The first may have kept its version already, if it ran for long enough.)
        let kept = start(lib, named).wait_stderr_any(Mark::default(), &[KEPT, RUNS]);
        kept.unwrap_or_else(|e| panic!("{e}"));
        let dev = start(lib, named);
        assert_eq!(count(&dev, RUNS), 1, "{lib}: {}", dev.transcript());
    };
    twice("one", false);
    local("app/package.local.velt", "../two");
    twice("two", false);
    local("app/package.local.velt", "../three");
    twice("three", false);
    std::fs::remove_file(place.dir.path().join("app/package.local.velt")).unwrap();
    twice("one", false);
    // (Installed anew: a file that is named then for the first time is a matter of the install's record.)
    std::fs::remove_dir_all(place.dir.path().join("app/target")).unwrap();
    local("mine.velt", "two");
    twice("two", true);
    local("mine.velt", "three");
    twice("three", true);
}

#[test]
fn a_start_with_other_surroundings_is_built() {
    let place = Place::started();
    let why = "what it was built from or with changed";
    place.is_built(&[("SDKROOT", "/elsewhere")], why, "one");
    let place = Place::started();
    place.is_built(&[("VELT_SHAPES", "off")], why, "one");
    // The same program from another directory, which its messages name its files from.
    let place = Place::started();
    let cache = place.cache.path().to_string_lossy().into_owned();
    let env = [
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_PREBUILT_HOOKS", "0"),
    ];
    // (macOS names its temporary directory by a link, and a process its own by where that leads.)
    let main = match cfg!(unix) {
        true => place.dir.path().canonicalize().unwrap().join("main.velt"),
        false => place.dir.path().join("main.velt"),
    };
    let dev = Dev::start_of(place.cache.path(), main.to_str().unwrap(), &["-v"], &env);
    says(&dev, Mark::default(), STARTED);
    assert_eq!(count(&dev, RUNS), 0, "{}", dev.transcript());
    assert_eq!(count(&dev, BUILT), 1, "{}", dev.transcript());
    drop(dev);
    let place = Place::started();
    let dev = place.start(&[("VELT_DEV_KEEP", "off")]);
    assert_eq!(count(&dev, RUNS) + count(&dev, BUILT), 0);
}

#[test]
fn a_damaged_file_is_thrown_away() {
    let place = Place::started();
    let file = place.file();
    let whole = std::fs::read(&file).unwrap();
    let mut bit = whole.clone();
    *bit.last_mut().unwrap() ^= 1;
    for (bytes, why) in [
        (&whole[..whole.len() / 2], "it is "),
        (&whole[..3], "it is damaged"),
        (&[][..], "it is damaged"),
        (&bit[..], "it is damaged"),
    ] {
        std::fs::write(&file, bytes).unwrap();
        let dev = place.start(&[]);
        prints(&dev, Mark::default(), "one");
        let said = dev.transcript();
        assert!(said.contains(&format!("{BUILT}{why}")), "{said}");
        assert!(!said.contains("error"), "{said}");
        says(&dev, Mark::default(), KEPT);
    }
    let dev = place.start(&[]);
    assert_eq!(count(&dev, RUNS), 1, "{}", dev.transcript());
}

/// A version that isn't what its sources give, which none should be, is kept no longer.
#[test]
fn a_version_unlike_its_sources_is_taken_away() {
    let place = Place::started();
    let gate = place.cache.path().join("go");
    std::fs::write(&gate, "another").unwrap();
    let gate = gate.to_string_lossy().into_owned();
    let dev = place.start(&[("VELT_DEV_BEHIND_AFTER", &gate)]);
    let mark = Mark::default();
    says(&dev, mark, "velt dev: started again from a build in ");
    assert_eq!(count(&dev, RUNS), 1, "{}", dev.transcript());
    drop(dev);
    let dev = place.start(&[]);
    prints(&dev, mark, "one");
    assert_eq!(count(&dev, RUNS), 0, "{}", dev.transcript());
}

/// The next start makes the code of what the last one called before the program runs, and the rest behind it. A
/// function that nothing called yet is there when it is called, and a save is taken meanwhile and after it.
#[test]
fn code_that_was_not_called_is_made_behind_the_program() {
    const MADE: &str = "functions behind the program in";
    let place = Place::new();
    // The program calls `other` once the test has written this file.
    let gate = place.cache.path().join("gate");
    let later = format!(
        "import {{ existsSync }} from \"velt/fs\";\nexport function part(): string {{ return existsSync({gate:?}) ? other() : \"part1\"; }}\nfunction other(): string {{ return \"other1\"; }}\n"
    );
    place.save("part.velt", &later);
    let dev = place.start(&[]);
    says(&dev, Mark::default(), KEPT);
    let calls = place.list_of_calls(&dev);
    drop(dev);
    for env in [&[][..], &[("VELT_DEV_LATE", "off")]] {
        let dev = place.start(env);
        assert_eq!(count(&dev, RUNS), 1, "{}", dev.transcript());
        prints(&dev, Mark::default(), "part1");
        std::fs::write(&gate, "").unwrap();
        prints(&dev, Mark::default(), "other1");
        says(&dev, Mark::default(), CHECKED);
        assert_eq!(count(&dev, MADE), usize::from(env.is_empty()));
        let mark = dev.mark();
        place.save("part.velt", &later.replace("other1", "other2"));
        says(&dev, mark, "velt dev: hot-swapped 1 ");
        prints(&dev, mark, "other2");
        says(&dev, mark, KEPT);
        drop(dev);
        std::fs::remove_file(&gate).unwrap();
        // As it was, and kept as that.
        place.save("part.velt", &later);
        let dev = place.start(env);
        says(&dev, Mark::default(), KEPT);
    }
    // A save as soon as the program runs.
    let dev = place.start(&[]);
    assert_eq!(count(&dev, RUNS), 1, "{}", dev.transcript());
    let mark = dev.mark();
    place.save("part.velt", &later.replace("part1", "part2"));
    prints(&dev, mark, "part2");
    // A damaged list is none.
    drop(dev);
    place.save("part.velt", &later);
    drop(place.start(&[]));
    std::fs::write(&calls, b"no list").unwrap();
    let dev = place.start(&[]);
    prints(&dev, Mark::default(), "part1");
    assert_eq!(count(&dev, MADE), 0, "{}", dev.transcript());
}

/// Two at once, and many in a row, some ended before their version is checked.
#[test]
fn starts_at_once_and_in_a_row() {
    let place = Place::started();
    let both = [place.start(&[]), place.start(&[])];
    for dev in &both {
        assert_eq!(count(dev, RUNS), 1, "{}", dev.transcript());
        says(dev, Mark::default(), CHECKED);
    }
    // Each saves for itself: one file is left, a whole one.
    place.save("part.velt", &part("part2"));
    for dev in &both {
        says(dev, Mark::default(), KEPT);
    }
    drop(both);
    place.file();
    for n in 0..50 {
        let dev = place.start(&[]);
        prints(&dev, Mark::default(), "part2");
        assert_eq!(count(&dev, RUNS), 1, "start {n}: {}", dev.transcript());
    }
}

/// Code that can't be made behind the program ends it, with the error, also where the program's own exit has
/// something to do, and also where the thread that makes it panics.
#[test]
fn a_program_whose_code_cannot_be_made_ends() {
    let place = Place::started();
    let dev = place.start(&[]);
    place.list_of_calls(&dev);
    drop(dev);
    for (how, why) in [
        (
            "fails",
            "code generation failed: asked for by VELT_DEV_LATE",
        ),
        (
            "panics",
            "code generation failed: the compiler had an internal error",
        ),
    ] {
        let dev = place.start(&[("VELT_DEV_LATE", how)]);
        says(&dev, Mark::default(), why);
        says(&dev, Mark::default(), "program exited with code 101");
    }
}

/// The stop request comes right after a start whose code is still being made: its handler, which no start calls,
/// is there, and the server ends as it does on one.
#[cfg(unix)]
#[test]
fn a_stop_right_after_the_start_is_heard() {
    let place = Place::new();
    apply(
        &root().join("tests/reload/hello_server/1"),
        place.dir.path(),
    );
    // Its lockfile is written by a start, and is then as old as a file nobody works on.
    drop(place.start(&[]));
    let before = std::time::SystemTime::now() - Duration::from_secs(60);
    for file in std::fs::read_dir(place.dir.path()).unwrap() {
        let file = file.unwrap().path();
        if file.is_file() {
            let file = std::fs::File::options().write(true).open(&file).unwrap();
            file.set_modified(before).unwrap();
        }
    }
    let dev = place.start(&[]);
    says(&dev, Mark::default(), KEPT);
    place.list_of_calls(&dev);
    drop(dev);
    for _ in 0..5 {
        let mut dev = place.start(&[]);
        assert_eq!(count(&dev, RUNS), 1, "{}", dev.transcript());
        dev.signal(libc::SIGTERM);
        let ended = dev.wait_exit(Duration::from_secs(30));
        assert_eq!(ended, Some(128 + libc::SIGTERM), "{}", dev.transcript());
    }
}
