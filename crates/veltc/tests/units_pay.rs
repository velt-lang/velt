//! A build with `VELT_UNITS=auto` takes std's unit only where that costs less than building whole
//! (`driver::units_pay`, #7066). One program is edited across each of its limits and back, over one
//! build cache that both kinds of build share: each build goes the way it should, and does what a
//! build without the unit does.

mod no_window;
mod test_dir;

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

/// Proxies whose traps throw, for a program that starts with [`LITTLE`] and [`MORE`]: its check takes
/// three rounds, and its first build checks it twice.
const ROUNDS: &str = r#"const quiet = { n: 1 } as Row;
const hooks: any = {
  read: (t: any, k: any) => {
    if (k === "n") throw new RangeError("read");
    return t[k];
  },
};
const loud = new Proxy(quiet, {
  get(t: any, k: any): any {
    return hooks.read(t, k);
  },
  set(t: any, k: any, v: any): boolean {
    if (k === "x") throw new TypeError("set");
    t[k] = v;
    return true;
  },
}) as Row;
let last = 0;
const keep: ((r: Row) => void)[] = [];
function note(r: Row): void {
  last = r.n;
}
keep.push(note);
function* each(rows: Row[]): Generator<number> {
  try {
    for (const r of rows) yield 1;
  } finally {
    note(quiet);
  }
}
for (const x of each([quiet])) console.log(x, last);
try {
  console.log(loud.n);
} catch (e) {
  console.log(String(e));
}
"#;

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
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(at)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_CACHE", dir.join(cache))
        .env("VELT_BUILD_STAMP", "off")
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

/// A directory with a build cache that has std's unit, in `cache`.
fn with_unit() -> test_dir::TestDir {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("share/warm")).unwrap();
    std::fs::write(dir.join("share/warm/hi.velt"), "console.log(1);\n").unwrap();
    let warm = velt(dir, "cache", &["cache", "warm"], None);
    assert!(warm.0, "{warm:?}");
    tmp
}

/// A program is the same in each of these builds, and goes one way once it is known: its check takes
/// more rounds by the unit than whole, so a whole one must not take the other's note away. And it is
/// loaded once, whatever the text of its root file lets a build guess.
#[test]
fn a_program_that_does_not_change_goes_one_way() {
    let tmp = with_unit();
    let dir = tmp.path();
    let rounds = golden("lang/proxy_rest_throws.velt");
    // Little of std behind an import and a `catch`, and much of it behind another module.
    let little = "import { join } from \"velt/path\";\ntry {\n  await sleep(1);\n} catch (e) {\n  \
                  console.log(\"no\");\n}\nconsole.log(join(\"a\", \"b\"));\n";
    let behind = "const f = async (n: number): Promise<number> => n;\n\
                  console.log(await f(1), \"a-b\".replace(/-/g, \"+\"));\n";
    for (name, text, first, then) in [
        ("rounds", rounds.as_str(), true, false),
        ("little", little, false, false),
        ("behind", behind, true, true),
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
    // Seven rounds, both ways.
    let rounds = golden("lang/proxy_catch_throws_chain.velt");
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
        (
            "large",
            large.clone(),
            whole("no whole build or check before"),
        ),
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
    for text in [json, &format!("{LITTLE}{MORE}{ROUNDS}")] {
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

/// A program whose syntax errors end the build is loaded once: std's unit has nothing to give it.
#[test]
fn a_program_with_syntax_errors_is_loaded_once() {
    let tmp = with_unit();
    let dir = tmp.path();
    let behind = "const f = async (n: number): Promise<number> => n;\n\
                  console.log(await f(1), \"a-b\".replace(/-/g, \"+\"));\n";
    std::fs::write(dir.join("good.velt"), behind).unwrap();
    std::fs::write(dir.join("bad.velt"), format!("{behind}const = 1;\n")).unwrap();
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
        let (_, _, said) = velt(dir, "cache", &["check", main], None);
        assert!(said.contains("the check took"), "{said}");
        said.contains(LOADED)
    };
    texts.iter().enumerate().map(check).collect()
}

/// A check goes whole when it takes more than twice the rounds by the unit that it takes whole, and
/// one of three and more pays one whole check that tells. The program's builds go their own way.
#[test]
fn a_check_of_over_twice_the_rounds_goes_whole_and_comes_back() {
    let tmp = with_unit();
    let dir = tmp.path();
    // Rounds whole and by the unit: 1 and 2, 2 and 3, 1 and 4.
    let twice = golden("lang/object_view_of_copy.velt");
    let told = golden("lang/any_object_field_deleted.velt");
    let over = golden("lang/any_held_growing_generic.velt");
    assert_eq!(
        checks_by_unit(dir, "twice.velt", &[twice.as_str(); 3]),
        [true; 3]
    );
    let ways = checks_by_unit(dir, "told.velt", &[told.as_str(); 4]);
    assert_eq!(ways, [true, false, true, true]);
    // An edit brings the rounds and the next takes them away.
    let ways = checks_by_unit(dir, "over.velt", &["", &over, "", "", "", "", ""]);
    assert_eq!(ways, [true, true, false, false, false, true, true]);
    // The checks that left the unit don't take the build from it.
    let ways = checks_by_unit(dir, "built.velt", &[&twice, &over, &twice]);
    assert_eq!(ways, [true, true, false]);
    let (ok, _, said) = velt(dir, "cache", &["build", "built.velt", "-o", "b"], None);
    assert!(ok && said.contains(LOADED), "{said}");
}

/// A check that ends in errors counts as any other.
#[test]
fn a_check_with_errors_leaves_its_rounds() {
    let tmp = with_unit();
    let wrong = golden("lang/any_held_growing_generic.velt") + "const n: number = \"no\";\n";
    let ways = checks_by_unit(tmp.path(), "wrong.velt", &[wrong.as_str(); 3]);
    assert!(ways[0], "{ways:?}");
}

/// A module of some 50 KB that the check of a program goes through.
fn large_module() -> String {
    let function = |k: usize| {
        format!("export function step{k}(n: number): number {{\n  return n * {k} + 1;\n}}\n")
    };
    (0..800).map(function).collect()
}

/// A large program goes by the unit only after a whole check or build of few rounds: one of many
/// never does, not even once, whether its size is its own or a package's.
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
    std::fs::write(dir.join("steps/src/lib.velt"), large_module()).unwrap();
    let on_it = ", dependencies: { steps: { path: \"../steps\" } }";
    std::fs::write(app.join("package.velt"), package("app", on_it)).unwrap();
    std::fs::write(app.join("src/steps.velt"), large_module()).unwrap();
    // Seven rounds, both ways.
    let many = golden("lang/proxy_catch_throws_chain.velt");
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
        // One of few rounds goes by it from the second on.
        let few = format!("few_{name}");
        main(&few, "");
        let file = format!("src/{few}.velt");
        let check = ["check", &file];
        goes(&check, false, "no whole build or check before");
        goes(&check, true, "");
        goes(&check, true, "");
    }
}

/// The program `velt test` makes of a test file is known as any other: a large one goes whole the
/// first time and by the unit once it took few rounds, also after a test is added.
#[test]
fn a_large_test_goes_by_the_unit_after_a_whole_build() {
    let tmp = with_unit();
    let dir = tmp.path();
    std::fs::write(
        dir.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\
         export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n",
    )
    .unwrap();
    std::fs::write(dir.join("steps.velt"), large_module()).unwrap();
    let test = |name: &str| {
        format!(
            "export async function {name}(): Promise<void> {{\n  \
             await sleep(1);\n  assertEqual(step7(1), 8);\n}}\n"
        )
    };
    let head = "import { assertEqual } from \"velt/test\";\nimport { step7 } from \"./steps\";\n";
    let mut text = format!("{head}{FETCHES}{}", test("test_step"));
    for (build, by_unit) in [false, true, true].into_iter().enumerate() {
        if build == 2 {
            text += &test("test_step_again");
        }
        std::fs::write(dir.join("a.test.velt"), &text).unwrap();
        let (ok, _, said) = velt(dir, "cache", &["test", "--no-run", "a.test.velt"], None);
        assert!(ok, "build {build}: {said}");
        assert_eq!(said.contains(LOADED), by_unit, "build {build}: {said}");
        let unknown = said.contains("no whole build or check before");
        assert_eq!(unknown, !by_unit, "build {build}: {said}");
    }
}
