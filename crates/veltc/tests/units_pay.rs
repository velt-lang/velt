//! A debug build takes std's unit only where that costs less than building whole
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

/// Proxies whose traps throw, for a program that starts with [`LITTLE`]: its check starts over
/// again and again.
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

/// `velt` in `dir` over the build cache `cache`: whether it succeeded, what it printed, and what it
/// said.
fn velt(dir: &Path, cache: &str, args: &[&str], units: Option<&str>) -> (bool, String, String) {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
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
    let out = (cmd.envs(units.map(|u| ("VELT_UNITS", u))))
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.success(), text(&out.stdout), text(&out.stderr))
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
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/lang/proxy_rest_throws.velt");
    let rounds = std::fs::read_to_string(golden).unwrap();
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
    let rounds = format!("{more}{ROUNDS}");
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
        ("large", large.clone(), whole("no build before")),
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

/// The first build of a program with JSON makes the generator's host inside its check: the rounds
/// of that program are not this one's.
#[test]
fn the_rounds_of_a_generator_s_host_are_not_the_program_s() {
    let tmp = with_unit();
    let dir = tmp.path();
    // The warm-up made it too.
    let hosts = dir.join("cache/generate-host");
    std::fs::remove_dir_all(&hosts).unwrap();
    let json = "interface Row { n: number }\nconst rows = JSON.parse('[{\"n\":1}]') as Row[];\n\
                await sleep(1);\nconsole.log(rows[0].n, JSON.stringify(rows));\n";
    std::fs::write(dir.join("main.velt"), json).unwrap();
    let rounds = || {
        let (ok, _, said) = velt(dir, "cache", &["run", "main.velt"], None);
        assert!(ok, "{said}");
        let line = said.lines().find(|l| l.contains("the check took"));
        line.expect("a build that asks says its rounds").to_string()
    };
    let first = rounds();
    assert!(hosts.is_dir(), "no host was made");
    assert_eq!(first, rounds());
}
