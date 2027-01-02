//! A build with `VELT_UNITS=auto` takes std's unit only where that costs less than building whole
//! (`driver::units_pay`, #7066). One program is edited across each of its limits and back, over one
//! build cache that both kinds of build share: each build goes the way it should, and does what a
//! build without the unit does.

mod no_window;
mod test_dir;
mod unit_turn;

use std::path::Path;

/// Little of std: reading the unit takes more than it saves.
const LITTLE: &str = r#"interface Row { n: number }
const rows: Row[] = [{ n: 1 }, { n: 2 }];
async function sum(xs: Row[]): Promise<number> {
  let s = 0;
  for (const x of xs) {
    await sleep(1);
    s += x.n;
  }
  return s;
}
console.log(await sum(rows));
"#;

/// More of std, for a program that starts with [`LITTLE`].
const MORE: &str = "console.log(JSON.stringify(rows), \"a-b\".replace(/-/g, \"+\"));\n";

/// A program whose check takes more rounds than the unit pays for: five, by the unit and whole. Each
/// test of a program of many rounds has this one.
fn rounds() -> String {
    golden("lang/as_const_tags_in_tuples.velt")
}

/// In a program whose check takes one round whole and counts three by the unit
/// (`VELT_UNITS_MORE_ROUNDS`): what the way it goes is told by, whatever program takes that many.
const OVER: &str = "// over twice the rounds by the unit\n";

/// As [`OVER`], of a program that counts one round more by the unit.
const ONE_MORE: &str = "// one round more by the unit\n";

/// What those programs make whose check takes many rounds: the first build or check of a large one that
/// does goes whole.
const PROXY: &str = "console.log(new Proxy({ a: 1 }, {}).a);\n";

const ASKS: &str = "console.log(Reflect.ownKeys({ a: 1 }).length);\n";

/// Much of std behind a name nothing expects it of.
const BEHIND: &str = "const f = async (n: number): Promise<number> => n;\n\
                      const c = new AbortController();\nc.abort();\n\
                      console.log(await f(1), c.signal.aborted);\n";

/// What a build that starts from std's unit says with `VELT_UNITS_SAY`.
const LOADED: &str = "std's unit loaded from disk";

/// `velt` in `dir` over the build cache `cache`, `VELT_UNITS` as `units` says or `auto`: whether it succeeded, what it printed, and what it
/// said.
fn velt(dir: &Path, cache: &str, args: &[&str], units: Option<&str>) -> (bool, String, String) {
    velt_in(dir, dir, cache, args, units)
}

/// [`velt`] started in `at`.
fn velt_in(
    at: &Path,
    dir: &Path,
    cache: &str,
    args: &[&str],
    units: Option<&str>,
) -> (bool, String, String) {
    velt_counting(at, dir, cache, args, units, "0")
}

/// [`velt_in`], where a check by the unit counts `more` rounds more than it takes.
fn velt_counting(
    at: &Path,
    dir: &Path,
    cache: &str,
    args: &[&str],
    units: Option<&str>,
    more: &str,
) -> (bool, String, String) {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(at)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_CACHE", dir.join(cache))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS_MORE_ROUNDS", more)
        // Without std's prebuilt objects each program has the runtime's functions too.
        .env("VELT_UNITS_FEW_FOR_BUILD", "600:610")
        .env("VELT_UNITS_SAY", "1");
    // One small program to warm with, and no clang: the rest of a warm-up takes minutes.
    cmd.env("VELT_SHARE", dir.join("share"))
        .env("VELT_CLANG", dir.join("no-clang"));
    for v in ["VELT_UNITS", "VELT_UNITS_DISK", "VELT_UNITS_MAKE", "CI"] {
        cmd.env_remove(v);
    }
    let out = (cmd.env("VELT_UNITS", units.unwrap_or("auto")))
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

fn golden(name: &str) -> String {
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    std::fs::read_to_string(goldens.join(name)).unwrap()
}

/// [`with_unit`]'s directory, and the test's turn.
struct WithUnit(test_dir::TestDir, #[allow(dead_code)] std::fs::File);

impl WithUnit {
    fn path(&self) -> &Path {
        self.0.path()
    }
}

/// A directory with a build cache that has std's unit, in `cache`.
fn with_unit() -> WithUnit {
    let turn = unit_turn::turn();
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("share/warm")).unwrap();
    std::fs::write(dir.join("share/warm/hi.velt"), "console.log(1);\n").unwrap();
    let warm = velt(dir, "cache", &["cache", "warm"], None);
    assert!(warm.0, "{warm:?}");
    WithUnit(tmp, turn)
}

/// A program is the same in each of these builds, and goes one way once it is known: a whole
/// check of one that takes many rounds must not take the note of the check by the unit away. And it is
/// loaded once, whatever the text of its root file lets a build guess.
#[test]
fn a_program_that_does_not_change_goes_one_way() {
    let tmp = with_unit();
    let dir = tmp.path();
    let rounds = format!("{LITTLE}{MORE}{}", rounds());
    // Few of std's modules behind an import and a `catch`, but many of its functions: it goes on by the
    // unit it was loaded for. And many modules behind a name the text of a root file isn't asked for.
    let little = "import { join } from \"velt/path\";\ntry {\n  await sleep(1);\n} catch (e) {\n  \
                  console.log(\"no\");\n}\nconsole.log(join(\"a\", \"b\"));\n";
    for (name, text, first, then) in [
        ("rounds", rounds.as_str(), true, false),
        ("little", little, true, true),
        ("behind", BEHIND, true, true),
    ] {
        let main = format!("{name}.velt");
        std::fs::write(dir.join(&main), text).unwrap();
        for build in 0..5 {
            let (ok, _, said) = velt(dir, "cache", &["run", &main], None);
            assert!(ok, "{name}: {said}");
            let by_unit = if build == 0 { first } else { then };
            let at = format!("{name}, build {build}: {said}");
            assert_eq!(said.contains(LOADED), by_unit, "{at}");
            assert!(build == 0 || !said.contains("loaded again"), "{at}");
        }
    }
}

#[test]
fn a_build_goes_the_way_that_costs_less_as_the_program_changes() {
    let tmp = with_unit();
    let dir = tmp.path();
    let more = format!("{LITTLE}{MORE}");
    let rounds = format!("{more}{}", rounds());
    // 45 KB of comments: only what the check takes tells that the unit pays all the same.
    let large = format!("{more}{}", "// a line of a large program\n".repeat(1600));
    let edited = |text: &str| format!("{text}console.log(\"edited\");\n");
    let whole = |why: &'static str| Err(why);
    // Each program, and whether its build starts from the unit, or why it doesn't.
    let steps = [
        ("little", LITTLE.to_string(), whole("modules of std, fewer")),
        ("more", more.clone(), Ok(())),
        (
            "little again",
            LITTLE.to_string(),
            whole("modules of std, fewer"),
        ),
        // Nothing tells of its rounds before the first check.
        ("rounds", rounds.clone(), Ok(())),
        ("rounds noted", edited(&rounds), whole("rounds, more than")),
        // The last check's rounds are those of another program: whole once more, then not.
        ("no rounds", more.clone(), whole("rounds, more than")),
        ("no rounds noted", edited(&more), Ok(())),
        // The whole build before took few rounds.
        ("large", large.clone(), Ok(())),
        ("large noted", edited(&large), Ok(())),
        ("small", more, Ok(())),
    ];
    for (name, text, goes) in steps {
        std::fs::write(dir.join("main.velt"), &text).unwrap();
        let (ok, out, said) = velt(dir, "cache", &["run", "main.velt"], None);
        let plain = velt(dir, "other", &["run", "main.velt"], Some("off"));
        assert_eq!((ok, &out), (true, &plain.1), "{name}: {said}");
        assert_eq!(said.contains(LOADED), goes.is_ok(), "{name}: {said}");
        if let Err(why) = goes {
            assert!(said.contains(why), "{name}: {said}");
        }
        assert!(
            !said.contains("ICE") && !said.contains("panicked"),
            "{name}: {said}"
        );
        // Asked for, the unit serves every one of them.
        let asked = velt(dir, "cache", &["run", "main.velt"], Some("always"));
        assert_eq!((asked.0, &asked.1), (true, &out), "{name}: {}", asked.2);
        assert!(asked.2.contains(LOADED), "{name}: {}", asked.2);
    }
}

/// The note of a first build has the rounds of the program's check alone: not those of a generator's
/// host made inside it, nor of a check before it that lacked something.
#[test]
fn a_first_build_counts_the_rounds_of_the_program_s_last_check() {
    let tmp = with_unit();
    let dir = tmp.path();
    // The warm-up made it too.
    let hosts = dir.join("cache/generate-host");
    std::fs::remove_dir_all(&hosts).unwrap();
    let json = "interface Row { n: number }\nconst rows = JSON.parse('[{\"n\":1}]') as Row[];\n\
                await sleep(1);\nconsole.log(rows[0].n, JSON.stringify(rows));\n";
    for text in [json, &format!("{LITTLE}{MORE}{}", rounds())] {
        std::fs::write(dir.join("main.velt"), text).unwrap();
        let rounds = || {
            let (ok, _, said) = velt(dir, "cache", &["run", "main.velt"], None);
            assert!(ok, "{said}");
            let line = said.lines().find(|l| l.contains("the check took"));
            line.expect("a build that asks says its rounds").to_string()
        };
        let first = rounds();
        assert!(hosts.is_dir(), "no host was made");
        assert_eq!(first, rounds(), "{text}");
    }
}

/// Which of the runs of `command` on `texts`, one after another, start from the unit, and that each
/// loads its program once.
fn ways(dir: &Path, main: &str, command: &str, texts: &[&str]) -> Vec<bool> {
    let run = |(k, text): (usize, &&str)| {
        std::fs::write(dir.join(main), format!("{text}console.log({k});\n")).unwrap();
        let mut args = vec![command, main];
        if command == "build" {
            args.extend(["-o", "out"]);
        }
        let (ok, _, said) = velt(dir, "cache", &args, None);
        assert!(ok && !said.contains("loaded again"), "{main} {k}: {said}");
        said.contains(LOADED)
    };
    texts.iter().enumerate().map(run).collect()
}

/// Much of std, without `async` code, a regular expression or JSON.
const MUCH: &str = "const a = new Uint8Array([1, 2]);\n\
                    console.log(a, new Map([[\"a\", new Date(0)]]), structuredClone({ a: [1] }));\n\
                    console.log(new URL(\"https://a.b/c?d=1\").searchParams.get(\"d\"));\n";

/// How many functions of std a program used tells the next build of it which way to go, and the next
/// check; a regular expression or JSON tells the first, and the one after an edit that brings it or
/// takes it away.
#[test]
fn how_much_of_std_a_program_uses_tells_which_way_it_goes() {
    let tmp = with_unit();
    let dir = tmp.path();
    let builds = |name: &str, texts: &[&str]| ways(dir, name, "build", texts);
    let checks = |name: &str, texts: &[&str]| ways(dir, name, "check", texts);
    let small = "const n = [1, 2].map((x) => x + 1).length;\nconsole.log(n);\n";
    let regex = "console.log(\"a-b\".replace(/-/g, \"+\"));\n";
    let json = "console.log(JSON.stringify({ n: [1] }));\n";
    assert_eq!(builds("small.velt", &[small; 3]), [false; 3]);
    let edits = [small, regex, regex, small, small, json, json, small];
    let by_unit = [false, true, true, false, false, true, true, false];
    assert_eq!(builds("edits.velt", &edits), by_unit);
    // No `async` code, and nothing in its text tells that it uses much.
    assert_eq!(builds("much.velt", &[MUCH; 4]), [false, true, true, true]);
    // Its text says so, the unit is left less than what sends a program by it, and a whole build looks at
    // more: it is built whole once at the most, and goes one way from then on.
    let groups = "const m = \"a1 b22 c333\".match(/([a-z])(\\d+)/);\n\
                  console.log(m?.[1] ?? \"none\", \"a1\".replace(/\\d+/g, \"#\"));\n";
    let went = builds("groups.velt", &[groups; 6]);
    assert_eq!(went[2..], [true; 4], "{went:?}");
    // All of a server's std, and hardly a function of it.
    let modules = "console.log(typeof fetch);\n";
    let first = |command: &str| {
        std::fs::write(dir.join("modules.velt"), modules).unwrap();
        let args = [&[command, "modules.velt"][..], &["-o", "out"]].concat();
        let args = &args[..if command == "build" { 4 } else { 2 }];
        velt(dir, "cache", args, None).2.contains(LOADED)
    };
    for command in ["check", "build"] {
        assert!(first(command), "{command}");
        assert_eq!(ways(dir, "modules.velt", command, &[modules; 3]), [true; 3]);
    }
    // JSON is no reason for a check.
    let edits = [small, regex, regex, small, small, json];
    let by_unit = [false, true, true, false, false, false];
    assert_eq!(checks("edits.velt", &edits), by_unit);
}

/// A program nothing is known of goes on by the unit it was loaded for, however few modules of std it
/// has: it is loaded once, and its first run tells the next, which way it goes from then on.
#[test]
fn a_first_run_goes_on_by_the_unit_it_was_loaded_for() {
    let tmp = with_unit();
    let dir = tmp.path();
    // A little of std in a text that lets expect more. (Without tasks: where std's executor isn't
    // prebuilt, as here, one with them takes in all of its functions, whichever way it goes.)
    let light =
        "// Nothing here needs JSON.stringify.\nconst n = [1, 2].length;\nconsole.log(n);\n";
    let light = ways(dir, "light.velt", "build", &[light; 5]);
    assert_eq!(light, [true, false, false, false, false]);
    // Much of it.
    let order = golden("std/promise_combinators_order.velt");
    assert_eq!(
        self::ways(dir, "order.velt", "build", &[order.as_str(); 4]),
        [true; 4]
    );
    let reads = "import { readFile } from \"velt/fs\";\n\
                 console.log((await readFile(\"reads.velt\")).length > 0);\n";
    for command in ["check", "build"] {
        let ways = self::ways(dir, "reads.velt", command, &[reads; 4]);
        assert_eq!(ways, [true; 4], "{command}");
    }
    let light =
        "import { join } from \"velt/path\";\nawait sleep(1);\nconsole.log(join(\"a\", \"b\"));\n";
    let ways = self::ways(dir, "import.velt", "check", &[light; 4]);
    assert_eq!(ways, [true, false, false, false]);
}

/// A build finds the executor's own modules in a program that reads a file on the blocking pool,
/// whole as by the unit, and none in one that prints: the next build goes by it.
#[test]
fn either_way_a_build_finds_the_executor_s_own_modules() {
    let tmp = with_unit();
    let dir = tmp.path();
    let build = |text: &str, by_unit: bool| {
        std::fs::write(dir.join("main.velt"), text).unwrap();
        let (ok, _, said) = velt(dir, "cache", &["run", "main.velt"], None);
        assert!(ok, "{said}");
        assert_eq!(said.contains(LOADED), by_unit, "{said}");
        said.contains("it has the executor's own modules")
    };
    // The first build of a large program that makes a `Proxy` is a whole one.
    let large = format!("{PROXY}{}", "// a line of a large program\n".repeat(1600));
    let reads = "import { readFile } from \"velt/fs\";\n\
                 console.log((await readFile(\"main.velt\")).length > 0);\n";
    assert!(build(&format!("{large}{reads}"), false));
    assert!(build(&format!("{large}{reads}console.log(1);\n"), true));
    // By what the build before it used once more.
    assert!(!build("console.log(1);\n", true));
}

/// A program whose syntax errors end the build is loaded once: std's unit has nothing to give it.
#[test]
fn a_program_with_syntax_errors_is_loaded_once() {
    let tmp = with_unit();
    let dir = tmp.path();
    std::fs::write(dir.join("good.velt"), BEHIND).unwrap();
    std::fs::write(dir.join("bad.velt"), format!("{BEHIND}const = 1;\n")).unwrap();
    let (ok, _, said) = velt(dir, "cache", &["build", "good.velt"], None);
    assert!(ok && said.contains("loaded again"), "{said}");
    let (ok, _, said) = velt(dir, "cache", &["build", "bad.velt"], None);
    assert!(!ok && !said.contains("loaded again"), "{said}");
}

/// What a program that `fetch` brings enough of std for its check begins with.
const FETCHES: &str = "async function f() {\n  await fetch(\"\");\n}\n";

/// Which of the checks of `texts`, one after another, start from the unit.
fn checks_by_unit(dir: &Path, main: &str, texts: &[&str]) -> Vec<bool> {
    let check = |(k, text): (usize, &&str)| {
        let edited = format!("{text}{FETCHES}console.log({k});\n");
        std::fs::write(dir.join(main), edited).unwrap();
        let more = match text {
            _ if text.contains(OVER) => "2",
            _ if text.contains(ONE_MORE) => "1",
            _ => "0",
        };
        let (_, _, said) = velt_counting(dir, dir, "cache", &["check", main], None, more);
        assert!(said.contains("the check took"), "{said}");
        said.contains(LOADED)
    };
    texts.iter().enumerate().map(check).collect()
}

/// A check goes whole when it takes more than twice the rounds by the unit that it takes whole, and
/// one of three and more pays one whole check that tells. The program's builds go their own way.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release compiler counts no more rounds than there are (VELT_UNITS_MORE_ROUNDS)"
)]
fn a_check_of_over_twice_the_rounds_goes_whole_and_comes_back() {
    let tmp = with_unit();
    let dir = tmp.path();
    // Rounds whole and by the unit: 1 and 2, then two or three and one more than two.
    let twice = ONE_MORE;
    let told = format!("{ONE_MORE}{}", golden("lang/any_literal_shared.velt"));
    assert_eq!(checks_by_unit(dir, "twice.velt", &[twice; 3]), [true; 3]);
    let ways = checks_by_unit(dir, "told.velt", &[told.as_str(); 4]);
    assert_eq!(ways, [true, false, true, true]);
    // An edit brings the rounds and the next takes them away.
    let ways = checks_by_unit(dir, "over.velt", &["", OVER, "", "", "", "", ""]);
    assert_eq!(ways, [true, true, false, false, false, true, true]);
    // The checks that left the unit don't take the build from it.
    let ways = checks_by_unit(dir, "built.velt", &[twice, OVER, twice]);
    assert_eq!(ways, [true, true, false]);
    let (ok, _, said) = velt(dir, "cache", &["build", "built.velt", "-o", "b"], None);
    assert!(ok && said.contains(LOADED), "{said}");
}

/// A check that ends in errors counts as any other.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release compiler counts no more rounds than there are (VELT_UNITS_MORE_ROUNDS)"
)]
fn a_check_with_errors_leaves_its_rounds() {
    let tmp = with_unit();
    let wrong = format!("{OVER}const n: number = \"no\";\n");
    let ways = checks_by_unit(tmp.path(), "wrong.velt", &[wrong.as_str(); 3]);
    assert_eq!(ways, [true, false, false]);
}

/// A module of some 50 KB that the check of a program goes through.
fn large_module() -> String {
    module_of(800)
}

/// One of `functions` functions, 16 of them a KB.
fn module_of(functions: usize) -> String {
    let function = |k: usize| {
        format!("export function step{k}(n: number): number {{\n  return n * {k} + 1;\n}}\n")
    };
    (0..functions).map(function).collect()
}

/// A large program that makes a `Proxy` goes by the unit only after a whole check or build of few rounds:
/// one of many never does, not even once, whether its size is its own or a package's. One that makes none
/// starts with the unit, and stays while that takes one round. A package that may be in the unit
/// counts from 500 KB on while nothing is known of it (`units_pay::packages`): with a smaller one the first check
/// goes over std's unit, which costs the program below 2.03 G instructions against 3.96 G whole (a release
/// compiler, the package of 50 KB).
#[test]
fn a_large_program_of_many_rounds_never_goes_by_the_unit() {
    let tmp = with_unit();
    let dir = tmp.path();
    let package = |name: &str, more: &str| {
        format!(
            "import type {{ Package }} from \"velt/package\";\n\
             export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{more} }};\n"
        )
    };
    let app = dir.join("app");
    std::fs::create_dir_all(dir.join("steps/src")).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(dir.join("steps/package.velt"), package("steps", "")).unwrap();
    std::fs::write(dir.join("steps/src/lib.velt"), module_of(9600)).unwrap();
    std::fs::create_dir_all(dir.join("small/src")).unwrap();
    std::fs::write(dir.join("small/package.velt"), package("small", "")).unwrap();
    std::fs::write(dir.join("small/src/lib.velt"), large_module()).unwrap();
    let on_it = ", dependencies: { steps: { path: \"../steps\" }, small: { path: \"../small\" } }";
    std::fs::write(app.join("package.velt"), package("app", on_it)).unwrap();
    std::fs::write(app.join("src/steps.velt"), large_module()).unwrap();
    let many = format!("{PROXY}{}", rounds());
    for from in ["./steps", "steps"] {
        let main = |name: &str, text: &str| {
            let text = format!(
                "import {{ step7 }} from \"{from}\";\n{text}{FETCHES}console.log(step7(1), typeof f);\n"
            );
            std::fs::write(app.join(format!("src/{name}.velt")), text).unwrap();
        };
        let goes = |command: &[&str], by_unit: bool, why: &str| {
            let (ok, _, said) = velt_in(&app, dir, "cache", command, None);
            assert!(ok, "{from} {command:?}: {said}");
            assert_eq!(said.contains(LOADED), by_unit, "{from} {command:?}: {said}");
            assert!(said.contains(why), "{from} {command:?}: {said}");
        };
        let name = if from == "steps" { "packed" } else { "own" };
        main(name, &many);
        let file = format!("src/{name}.velt");
        let (check, build) = (["check", &file], ["build", &file, "-o", "out"]);
        goes(&check, false, "no whole build or check before");
        goes(&check, false, "its last whole check took");
        goes(&build, false, "no whole build or check before");
        std::fs::write(
            app.join(&file),
            std::fs::read_to_string(app.join(&file)).unwrap() + "// edited\n",
        )
        .unwrap();
        goes(&build, false, "rounds, more than");
        goes(&check, false, "its last whole check took");
        // One of few rounds goes by it from the second on, or from the first where nothing in its code
        // tells that it may take many.
        let held = format!("held_{name}");
        main(&held, PROXY);
        let file = format!("src/{held}.velt");
        goes(&["check", &file], false, "no whole build or check before");
        goes(&["check", &file], true, "");
        goes(
            &["build", &file, "-o", "out"],
            false,
            "no whole build or check before",
        );
        let few = format!("few_{name}");
        main(&few, "");
        let file = format!("src/{few}.velt");
        for command in [&["check", &file][..], &["build", &file, "-o", "out"]] {
            goes(command, true, "");
            std::fs::write(
                app.join(&file),
                std::fs::read_to_string(app.join(&file)).unwrap() + "// edited\n",
            )
            .unwrap();
            goes(command, true, "the check took 1 rounds");
        }
    }
    let light = format!(
        "import {{ step7 }} from \"small\";\n{many}{FETCHES}console.log(step7(1), typeof f);\n"
    );
    std::fs::write(app.join("src/light.velt"), light).unwrap();
    let (ok, _, said) = velt_in(&app, dir, "cache", &["check", "src/light.velt"], None);
    assert!(ok && said.contains(LOADED), "{said}");
}

/// A large program whose check takes one round whole and counts two by the unit goes by the unit once,
/// which tells, and whole from then on, a check as a build. A build of one that was checked doesn't try. A
/// small one stays with the unit.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release compiler counts no more rounds than there are (VELT_UNITS_MORE_ROUNDS)"
)]
fn a_large_program_goes_whole_when_the_unit_takes_a_round_more() {
    let tmp = with_unit();
    let dir = tmp.path();
    let uses = "console.log(JSON.stringify([1]), \"a-b\".replace(/-/g, \"+\"));\n";
    let large = "// a line of a large program\n".repeat(1600);
    let ways = |name: &str, text: &str, command: &str| {
        let main = format!("{name}.velt");
        let go = |k: usize| {
            let edited = format!("{text}{FETCHES}{uses}console.log({k});\n");
            std::fs::write(dir.join(&main), edited).unwrap();
            let args = match command {
                "check" => vec!["check", &main],
                _ => vec!["build", &main, "-o", "b"],
            };
            let (ok, _, said) = velt_counting(dir, dir, "cache", &args, None, "1");
            assert!(ok, "{said}");
            said
        };
        (0..5).map(go).collect::<Vec<String>>()
    };
    let by_unit = |said: &[String]| said.iter().map(|s| s.contains(LOADED)).collect::<Vec<_>>();
    let small = ways("small", "", "check");
    assert_eq!(by_unit(&small), [true; 5], "{small:?}");
    for (command, why) in [
        (
            "check",
            "its last check took 2 rounds, too many against the 1 of a whole one",
        ),
        (
            "build",
            "its last check by the unit took 2 rounds, more than the 1 of a whole one",
        ),
    ] {
        let said = ways(&format!("large_{command}"), &large, command);
        assert_eq!(
            by_unit(&said),
            [true, false, false, false, false],
            "{command}: {said:?}"
        );
        assert!(said[2].contains(why) && said[4].contains(why), "{said:?}");
    }
    let said = ways("large_check", &large, "build");
    assert_eq!(by_unit(&said), [false; 5], "{said:?}");
}

/// A package of the name `app` in `dir`: a checkout, whose program is `text`.
fn checkout(dir: &Path, text: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = "export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n";
    std::fs::write(dir.join("package.velt"), manifest).unwrap();
    std::fs::write(dir.join("src/main.velt"), text).unwrap();
}

/// What one checkout learned of a large program the next one knows, and a small one of the same name doesn't ask.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release compiler counts no more rounds than there are (VELT_UNITS_MORE_ROUNDS)"
)]
fn another_checkout_knows_that_the_unit_takes_a_round_more() {
    let tmp = with_unit();
    let dir = tmp.path();
    let large = "// a line of a large program\n".repeat(1600);
    let uses = "console.log(JSON.stringify([1]), \"a-b\".replace(/-/g, \"+\"));\n";
    let text = |start: &str| format!("{start}{FETCHES}{uses}");
    let loads = std::cell::RefCell::new(vec![]);
    // Which of the checks and builds of the program in `at` go by the unit; and how often each loaded it.
    let ways = |at: &str, command: &str, times: usize| {
        let at = dir.join(at);
        let args = match command {
            "check" => vec!["check", "src/main.velt"],
            _ => vec!["build", "src/main.velt", "-o", "b"],
        };
        let go = |_| {
            let (ok, _, said) = velt_counting(&at, dir, "cache", &args, None, "1");
            assert!(ok, "{said}");
            let again = said.contains("loaded again");
            loads.borrow_mut().push(1 + usize::from(again));
            said.contains(LOADED)
        };
        (0..times).map(go).collect::<Vec<bool>>()
    };
    for name in ["first", "second", "third"] {
        checkout(&dir.join(name), &text(&large));
    }
    for command in ["check", "build"] {
        let first = ways("first", command, 3);
        assert_eq!(first[2..], [false], "{command}: {first:?}");
        assert!(command == "build" || first[0], "it tries the unit once");
        assert_eq!(ways("second", command, 3), [false; 3], "{command}");
    }
    // A small program of that name costs less by the unit, and isn't held to what a large one takes.
    checkout(&dir.join("small"), &text(""));
    loads.borrow_mut().clear();
    assert_eq!(ways("small", "check", 3), [true; 3]);
    assert_eq!(loads.take(), [1; 3], "it is loaded for the unit at once");
    assert_eq!(ways("second", "check", 1), [false]);
}

/// The first check of a program that asks an object of any type what it has, or that prints a dynamic
/// value before another, goes by the unit: whole it takes three times as long, as it looks at most of
/// what std has for an `any`, and starts over where it finds that it needs JSON.
#[test]
fn a_first_check_with_reflect_or_a_dynamic_print_goes_by_the_unit() {
    let tmp = with_unit();
    let dir = tmp.path();
    let has = "const a: any = { x: 1 };\nconsole.log(Reflect.has(a, \"x\"));\n";
    assert_eq!(ways(dir, "has.velt", "check", &[has; 3]), [true; 3]);
    let prints = "const m: any = new Map<string, number>([[\"a\", 1]]);\n\
                  m.forEach((v: any, k: any) => console.log(k, v));\n";
    assert!(ways(dir, "prints.velt", "check", &[prints; 3])[0]);
    // Another value first: nothing starts over, and whole costs less.
    let typed = "const a: any = 1;\nconst name = \"n\";\nconsole.log(name, 2);\nconsole.log(a);\n";
    assert_eq!(ways(dir, "typed.velt", "check", &[typed; 3]), [false; 3]);
}

/// What tells that the unit pays may be in a file the root file imports: the first build, large or not, and
/// the next one load the program once, for the unit. A large one that makes a `Proxy` or calls `Reflect` there goes whole, and
/// is loaded once too.
#[test]
fn a_program_of_several_files_is_loaded_once() {
    let tmp = with_unit();
    let dir = tmp.path();
    let main = "import { text } from \"./inner/rows\";\nconsole.log(text([1, 2]));\n";
    let rows =
        "export function text(rows: number[]): string {\n  return JSON.stringify(rows);\n}\n";
    let large = "// a line of a large program\n".repeat(1600);
    for (name, rows, first) in [
        ("small", rows.to_string(), true),
        ("large", format!("{rows}{large}"), true),
        ("held", format!("{rows}{PROXY}{large}"), false),
        ("asks", format!("{rows}{ASKS}{large}"), false),
    ] {
        std::fs::create_dir_all(dir.join(name).join("inner")).unwrap();
        std::fs::write(dir.join(name).join("main.velt"), main).unwrap();
        std::fs::write(dir.join(name).join("inner/rows.velt"), rows).unwrap();
        let main = format!("{name}/main.velt");
        for (build, by_unit) in [first, true].into_iter().enumerate() {
            let (ok, out, said) = velt(dir, "cache", &["run", &main], None);
            assert!(
                ok && out.ends_with("[1,2]\n"),
                "{name}, build {build}: {out}{said}"
            );
            assert_eq!(
                said.contains(LOADED),
                by_unit,
                "{name}, build {build}: {said}"
            );
            assert!(
                !said.contains("loaded again"),
                "{name}, build {build}: {said}"
            );
        }
    }
}
