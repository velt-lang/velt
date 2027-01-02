//! A debug build with nothing set, and any with `VELT_UNITS=auto`: a program with `async` code outside std
//! that loads enough of std (`driver::units_pay`) starts from std's checked unit where one is on
//! disk, one without is built as without the unit, however much of std it uses (#5249). Whichever build runs, the program does the same, and
//! nothing is said about units. With `VELT_UNITS=off` every build and check is whole-program, also
//! with a unit on disk, and so is a release build with nothing set.

mod no_window;
mod std_copy;
mod test_dir;
mod unit_makers;

use std::path::{Path, PathBuf};

fn velt(args: &[&str], dir: &Path, disk: &Path) -> std::process::Command {
    let mut cmd = no_window::command(Path::new(env!("CARGO_BIN_EXE_velt")));
    cmd.args(args)
        .current_dir(dir)
        .env(
            "VELT_STD",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        )
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_BUILD_CACHE", "off");
    for v in [
        "VELT_UNITS",
        "VELT_UNITS_MAKE",
        "VELT_UNITS_SAY",
        "VELT_STD_SUMMARY_EAGER",
    ] {
        cmd.env_remove(v);
    }
    cmd
}

/// Does `velt run` of `src` start from std's unit in `disk`? The same with nothing set and with
/// `VELT_UNITS=auto`, and after comparing it with a run without the unit, which must print `prints`.
fn served(src: &str, prints: &str, disk: &Path) -> bool {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let run = |env: &[(&str, &str)]| {
        let mut cmd = velt(&["run", "main.velt"], dir.path(), disk);
        let out = cmd.envs(env.iter().copied()).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    let whole = run(&[("VELT_UNITS", "off")]);
    assert_eq!(
        (whole.0, whole.1.trim_end()),
        (Some(0), prints),
        "{whole:?}"
    );
    let served = |env: &[(&str, &str)]| {
        assert_eq!(whole, run(env), "{src}");
        let (_, _, said) = run(&[env, &[("VELT_UNITS_SAY", "1")]].concat());
        let refused = said.contains("can't serve") || said.contains("whole-program");
        assert!(!refused, "{src}: {said}");
        said.contains(LOADED)
    };
    let with_nothing_set = served(&[]);
    assert_eq!(with_nothing_set, served(&[("VELT_UNITS", "auto")]), "{src}");
    with_nothing_set
}

/// What a build or check that starts from std's unit says with `VELT_UNITS_SAY`.
const LOADED: &str = "std's unit loaded from disk";

/// A small program without `async` code.
const PLAIN: &[(&str, &str)] = &[("console.log(\"hi\");\n", "hi")];

/// One with much of std: JSON and a regular expression.
const MUCH: &[(&str, &str)] = &[(
    r#"import { join } from "velt/path";
import { readFileSync, existsSync } from "velt/fs";
const m = new Map<string, number>([["a", 1]]);
const text = existsSync("main.velt") ? readFileSync(join(".", "main.velt")) : "";
console.log(m.size, text.length > 0, JSON.stringify({ a: [1, 2] }), "a-b".replace(/-/g, "+"));
"#,
    "1 true {\"a\":[1,2]} a+b",
)];

/// Every form that makes a program's own code `async`, with some of std.
const TASKS: &[(&str, &str)] = &[
    (
        "async function f(): Promise<number> {\n  return 1;\n}\nf().then((n) => console.log(JSON.stringify(n)));\n",
        "1",
    ),
    (
        "const f = async (n: number): Promise<number> => n;\nf(2).then((n) => console.log(JSON.stringify(n)));\n",
        "2",
    ),
    (
        "class A {\n  async f(): Promise<number> {\n    return 3;\n  }\n}\nnew A().f().then((n) => console.log(JSON.stringify(n)));\n",
        "3",
    ),
    ("await sleep(1);\nconsole.log(JSON.stringify(4));\n", "4"),
];

/// Programs with `async` code that load few modules of std: the executor's are what the unit has checked
/// already, so their first build goes by it. How much of them they use tells the ones after it
/// (`units_pay.rs`).
const LITTLE: &[&str] = &[
    "await sleep(1);\nconsole.log(1);\n",
    "const f = async (n: number): Promise<number> => n;\nf(2).then((n) => console.log(n));\n",
];

#[test]
fn a_build_starts_from_stds_unit_where_the_program_has_much_of_std_and_only_there() {
    let tmp = test_dir::TestDir::new();
    let disk = tmp.path().join("units");
    // No unit on disk: the build is the whole program's.
    assert!(!served(TASKS[0].0, TASKS[0].1, &disk));

    let made = velt(&["cache", "warm"], tmp.path(), &disk)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    for (src, prints) in TASKS.iter().chain(MUCH) {
        assert!(served(src, prints, &disk), "without the unit: {src}");
    }
    for (src, prints) in PLAIN {
        assert!(!served(src, prints, &disk), "from the unit: {src}");
    }

    // A release build takes the unit only when asked to: what it makes doesn't depend on whether
    // there is one.
    let main = tmp.path().join("main.velt");
    std::fs::write(&main, TASKS[0].0).unwrap();
    let loads = |args: &[&str], units: Option<&str>| {
        let mut cmd = velt(args, tmp.path(), &disk);
        cmd.envs(units.map(|u| ("VELT_UNITS", u)));
        let out = cmd.env("VELT_UNITS_SAY", "1").output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {said}");
        said.contains(LOADED)
    };
    for (k, src) in LITTLE.iter().enumerate() {
        let name = format!("little{k}.velt");
        std::fs::write(tmp.path().join(&name), src).unwrap();
        assert!(loads(&["build", &name, "-o", "little"], None), "{src}");
    }
    // The root gives no hint of async code. The loaded modules must still tell a first
    // build that the read in the imported file is worth taking std's unit for.
    std::fs::write(
        tmp.path().join("entry.velt"),
        "import { read } from \"./read\";\nread().then((text) => console.log(text));\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("read.velt"),
        "import { readFile } from \"velt/fs\";\n\
         export async function read(): Promise<string> { return await readFile(\"entry.velt\"); }\n",
    )
    .unwrap();
    assert!(loads(&["build", "entry.velt", "-o", "entry"], None));
    let release = ["build", "--release", "main.velt", "-o", "main"];
    let vir = ["build", "--emit=vir", "main.velt"];
    // What was compiled: the executable, but on Windows, where the linker writes the time into it,
    // what clang is given.
    let made = |units: Option<&str>| {
        let loaded = loads(&release, units);
        if !cfg!(windows) {
            return (loaded, std::fs::read(tmp.path().join("main")).unwrap());
        }
        let mut cmd = velt(
            &["build", "--release", "--emit=llvm", "main.velt"],
            tmp.path(),
            &disk,
        );
        cmd.envs(units.map(|u| ("VELT_UNITS", u)));
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(!out.stdout.is_empty());
        (loaded, out.stdout)
    };
    let (loaded, whole) = made(None);
    assert!(!loaded);
    assert!(made(Some("off")).1 == whole, "another release build");
    assert!(made(Some("auto")).0);
    // Another program is another one.
    std::fs::write(&main, TASKS[1].0).unwrap();
    assert!(made(None).1 != whole, "the same build of another program");
    std::fs::write(&main, TASKS[0].0).unwrap();
    assert!(loads(&vir, None));
    assert!(!loads(&vir, Some("off")));
    // A check takes it where the program has much of std: not for its `async` code alone.
    let check = ["check", "main.velt"];
    assert!(!loads(&check, None));
    std::fs::write(&main, "console.log(typeof fetch);\n").unwrap();
    assert!(loads(&check, None));
    assert!(!loads(&check, Some("off")));
    std::fs::write(&main, TASKS[0].0).unwrap();
    let debug = ["build", "main.velt", "-o", "main"];
    assert!(loads(&debug, None));
    // The same build again takes the executable as it is, and says so only when asked.
    let again = |say: bool| {
        let mut cmd = velt(&debug, tmp.path(), &disk);
        cmd.envs(say.then_some(("VELT_UNITS_SAY", "1")));
        String::from_utf8_lossy(&cmd.output().unwrap().stderr).into_owned()
    };
    assert!(again(true).contains("used again"));
    assert_eq!(again(false), "");
    assert!(!loads(&debug, Some("off")));

    // A test's program is a debug build of its own; `velt dev` runs what it compiles in place.
    let test = "import { expect, it } from \"velt/test\";\n\
                it(\"adds\", async () => {\n  await sleep(1);\n  expect(JSON.stringify(2)).toBe(\"2\");\n});\n";
    std::fs::write(tmp.path().join("main.test.velt"), test).unwrap();
    assert!(loads(&["test", "main.test.velt"], None));
    assert!(!loads(&["test", "main.test.velt"], Some("off")));
    assert!(!dev_loads(tmp.path(), &disk));
}

/// Does `velt dev main.velt` in `dir` start from std's unit, by what it says until the program
/// has exited?
fn dev_loads(dir: &Path, disk: &Path) -> bool {
    use std::io::BufRead;
    /// Ends `velt dev`, which waits for an edit, also when the test fails.
    struct Ended(std::process::Child);
    impl Drop for Ended {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut cmd = velt(&["dev", "main.velt"], dir, disk);
    cmd.env("VELT_UNITS_SAY", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut dev = Ended(cmd.spawn().unwrap());
    let err = std::io::BufReader::new(dev.0.stderr.take().unwrap());
    let mut said = String::new();
    for line in err.lines() {
        said += &line.unwrap();
        said.push('\n');
        if said.contains("program exited") {
            return said.contains(LOADED);
        }
    }
    panic!("velt dev ended before its program: {said}");
}

/// A unit is only for the std text, the compiler and the conditions it was made with: with another
/// of one of them it stays unread, and the build is the whole program's, with the other std.
#[test]
fn a_unit_made_with_another_std_compiler_or_target_is_not_read() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let disk = dir.join("units");
    // `velt/probe` is what one std says and the other doesn't: same files, sizes and names.
    let probe = |n: u32| format!("/** Which std this is. */\nexport const WHICH: i32 = {n};\n");
    let std = std_copy::with_probe(dir, &probe(1));
    let src = "import { WHICH } from \"velt/probe\";\nawait sleep(1);\nconsole.log(JSON.stringify(WHICH));\n";
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let units = || -> Vec<PathBuf> {
        let files = std::fs::read_dir(&disk).unwrap().map(|f| f.unwrap().path());
        let mut units: Vec<_> = files
            .filter(|f| f.extension().is_some_and(|e| e == "unit"))
            .collect();
        units.sort();
        units
    };
    let run = |exe: &Path, args: &[&str]| {
        let mut cmd = velt(args, dir, &disk);
        let mut other = no_window::command(exe);
        other.args(args).current_dir(dir);
        for (k, v) in cmd.get_envs() {
            match v {
                Some(v) => other.env(k, v),
                None => other.env_remove(k),
            };
        }
        cmd = other;
        cmd.env("VELT_STD", &std)
            .env("VELT_UNITS", "auto")
            .env("VELT_UNITS_SAY", "1");
        let out = cmd.output().unwrap();
        let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
        let said = text(out.stderr);
        assert!(out.status.success(), "{args:?}: {said}");
        (text(out.stdout), said.contains(LOADED))
    };
    let this = Path::new(env!("CARGO_BIN_EXE_velt"));
    let started = ["run", "main.velt"];
    run(this, &["cache", "warm"]);
    let made = units();
    assert_eq!(made.len(), 1);
    assert_eq!(run(this, &started), ("1\n".into(), true));

    // Another std, with a file of the same name and size.
    std::fs::write(std.join("probe/index.velt"), probe(2)).unwrap();
    assert_eq!(run(this, &started), ("2\n".into(), false));
    std::fs::write(std.join("probe/index.velt"), probe(1)).unwrap();
    assert_eq!(run(this, &started), ("1\n".into(), true));

    // Another compiler: the same one, written at another time, as a build of another commit is.
    let other = dir.join(this.file_name().unwrap());
    std::fs::copy(this, &other).unwrap();
    let time = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
    let file = std::fs::File::options().write(true).open(&other).unwrap();
    file.set_modified(time).unwrap();
    drop(file);
    let check = |exe: &Path, more: &[&str]| {
        let mut args = vec!["check", "main.velt"];
        args.extend(more);
        let mut cmd = no_window::command(exe);
        cmd.args(&args).current_dir(dir);
        cmd.env("VELT_STD", &std)
            .env("VELT_UNITS_DISK", &disk)
            .env("VELT_BUILD_CACHE", "off")
            // The program is too small for a check to take the unit by itself.
            .env("VELT_UNITS", "always")
            .env("VELT_UNITS_SAY", "1")
            .env_remove("VELT_UNITS_MAKE");
        let out = cmd.output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {said}");
        said.contains(LOADED)
    };
    assert!(check(this, &[]));
    assert!(!check(&other, &[]));

    // Another target, whose std has other files for some modules.
    let target = match cfg!(windows) {
        true => "x86_64-unknown-linux-gnu",
        false => "x86_64-pc-windows-msvc",
    };
    assert!(!check(this, &["--target", target]));
    // None of them made one or changed the one there.
    assert_eq!(units(), made);
}

/// What the installers start leaves std's unit in the build cache, which the next debug build
/// starts from with `VELT_UNITS=auto`: also when the cache is warm but for the unit. A build
/// before it or beside it does the same, by whichever way.
#[test]
fn a_background_warm_up_leaves_a_unit_the_next_build_starts_from() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    std::fs::write(dir.join("main.velt"), TASKS[3].0).unwrap();
    // One small program to warm with, and no clang: the rest of a warm-up takes minutes.
    std::fs::create_dir_all(dir.join("share/warm")).unwrap();
    std::fs::write(dir.join("share/warm/hi.velt"), PLAIN[0].0).unwrap();
    let velt = |args: &[&str], say: bool| {
        let mut cmd = velt(args, dir, &dir.join("none"));
        cmd.env_remove("VELT_UNITS_DISK")
            .env_remove("VELT_CACHE_WARM")
            .env_remove("CI")
            .env("VELT_HOME", dir.join("home"))
            .env("VELT_BUILD_CACHE", &cache)
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_SHARE", dir.join("share"))
            .env("VELT_CLANG", dir.join("no-clang"))
            .env("VELT_UNITS", "auto")
            .envs(say.then_some(("VELT_UNITS_SAY", "1")));
        let out = unit_makers::at_work_under_load(&mut cmd).output().unwrap();
        let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
        (out.status.success(), text(out.stdout), text(out.stderr))
    };
    // The units there are, whole ones only: one being written has another name.
    let units = || -> Vec<PathBuf> {
        let versions = std::fs::read_dir(&cache).into_iter().flatten().flatten();
        (versions.map(|v| v.path().join("std-unit/own")))
            .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
            .map(|f| f.path())
            .filter(|f| f.extension().is_some_and(|e| e == "unit"))
            .collect()
    };
    let run = ["run", "main.velt"];
    let right = (true, "4\n".to_string(), String::new());
    assert_eq!(velt(&run, false), right, "before any warm-up");
    let started_from_unit = || velt(&run, true).2.contains(LOADED);
    assert!(!started_from_unit());

    let in_background = || {
        let out = velt(&["cache", "warm", "--background"], false);
        assert!(out.0, "{out:?}");
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(300);
        while units().is_empty() {
            if std::time::Instant::now() >= limit {
                let versions = std::fs::read_dir(&cache).into_iter().flatten().flatten();
                let dirs = versions.map(|v| v.path().join("std-unit/own"));
                let there: Vec<_> = dirs.map(|d| unit_makers::state(&d)).collect();
                panic!("no unit was made: {}", there.join("\n"));
            }
            assert_eq!(velt(&run, false), right, "beside the warm-up");
        }
        // It holds the test's directory until it ends, which a warm-up of its own waits for.
        loop {
            let said = velt(&["cache", "warm"], false);
            if said.2.contains("warm for this velt already") {
                break;
            }
            assert!(std::time::Instant::now() < limit, "{said:?}");
        }
        // Which says so at once where the cache was warm before.
        unit_makers::warm_up_ended(&cache);
    };
    in_background();
    assert_eq!(velt(&run, false), right);
    assert!(started_from_unit());

    // The cache is warm, and the unit is gone.
    let made = units();
    assert_eq!(made.len(), 1);
    std::fs::remove_file(&made[0]).unwrap();
    assert!(!started_from_unit());
    in_background();
    assert_eq!(units(), made);
    assert!(started_from_unit());
}

/// A program with `get message()` on a class extending `Error` is one std's unit can't serve,
/// which is told from its source: the unit isn't read for it, by a build nor by a check, also
/// where the class is in another module or its base is. Any other error class, and other classes
/// with such a getter, still start from the unit.
#[test]
fn a_program_with_a_message_getter_of_an_error_does_not_read_the_unit() {
    let tmp = test_dir::TestDir::new();
    let (dir, disk) = (tmp.path(), tmp.path().join("units"));
    let made = velt(&["cache", "warm"], dir, &disk).output().unwrap();
    assert!(made.status.success(), "{made:?}");
    let run = |command: &str, env: &[(&str, &str)]| {
        let mut cmd = velt(&[command, "main.velt"], dir, &disk);
        let out = cmd.envs(env.iter().copied()).output().unwrap();
        let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
        assert!(out.status.success(), "{env:?}: {}", text(out.stderr));
        (text(out.stdout), text(out.stderr))
    };
    let getter = "  get message(): string {\n    return \"got\";\n  }\n";
    let throws = "await sleep(1);\ntry {\n  throw new E();\n} catch (e) {\n  \
                  console.log((e as Error).message, String(e));\n}\n";
    let own = format!("class E extends Error {{\n{getter}}}\n{throws}");
    let base = "export class Base extends Error {}\n";
    let of_import = format!(
        "import {{ Base as B }} from \"./other\";\nclass E extends B {{\n{getter}}}\n{throws}"
    );
    let imported = format!("import {{ E }} from \"./other\";\n{throws}");
    let exported = format!("export class E extends Error {{\n{getter}}}\n");
    let auto = [("VELT_UNITS_SAY", "1"), ("VELT_UNITS", "auto")];
    let always = [("VELT_UNITS_SAY", "1"), ("VELT_UNITS", "always")];
    let whole = [("VELT_UNITS", "off")];
    for (main, other) in [
        (&own, base),
        (&of_import, base),
        (&imported, exported.as_str()),
    ] {
        std::fs::write(dir.join("main.velt"), main).unwrap();
        std::fs::write(dir.join("other.velt"), other).unwrap();
        let (out, said) = run("run", &auto);
        assert_eq!(out, "got Error: got\n", "{main}");
        let why = "`get message()` on a class extending `Error`";
        assert!(
            !said.contains(LOADED) && said.contains(why),
            "{main}\n{said}"
        );
        assert_eq!(run("run", &[]), (out.clone(), String::new()), "{main}");
        assert_eq!(run("run", &whole).0, out, "{main}");
        let (_, said) = run("check", &auto);
        assert!(!said.contains(LOADED) && said.contains(why), "{said}");
    }

    let plain = format!(
        "class E extends Error {{\n  code: number = 1;\n}}\n{throws}console.log(\"a-b\".replace(/b/g, \"c\"));\n"
    );
    let message = format!(
        "class Base {{}}\nclass Chat extends Base {{\n{getter}}}\n\
         await sleep(1);\nconsole.log(new Chat().message, \"a-b\".replace(/b/g, \"c\"));\n"
    );
    for (main, prints) in [(plain, " Error\na-c\n"), (message, "got a-c\n")] {
        std::fs::write(dir.join("main.velt"), &main).unwrap();
        // Programs this small are built whole where the build may choose.
        let (out, said) = run("run", &always);
        assert_eq!(out, prints, "{main}");
        assert!(said.contains(LOADED), "{main}\n{said}");
        assert_eq!(run("run", &whole).0, out, "{main}");
    }
}
