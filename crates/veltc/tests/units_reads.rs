//! How many entries of std's unit on disk (`VELT_UNITS_DISK`, velt_sema `units::disk`) single passes of a
//! build read: each decodes one, and a pass that asks something of every definition of std's has all of
//! them decoded, for a program that has a few hundred (#7066). The sums are in units_disk.rs.

mod no_window;
mod test_dir;

use std::path::Path;

/// `await` on a file: the executor, and most of what std has of functions, constants and closures.
const READS_A_FILE: &str = "import { readFile } from \"velt/fs\";\n\
                            const text = await readFile(\"main.velt\");\n\
                            console.log(text.length);\n";

fn velt(dir: &Path, args: &[&str], trace: Option<&str>) -> String {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env_remove("VELT_UNITS_DECODE_TRACE");
    if let Some(t) = trace {
        cmd.env("VELT_UNITS_DECODE_TRACE", t);
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    said
}

/// How many entries were decoded because a function read them first that has one of `names` in the line, as
/// `VELT_UNITS_DECODE_TRACE` lists them.
fn read_first_by(said: &str, names: &[&str]) -> usize {
    (said.lines())
        .filter(|l| names.iter().any(|n| l.contains(n)))
        .filter_map(|l| l.strip_prefix("velt-decode:"))
        .filter_map(|l| l.split_whitespace().next()?.parse::<usize>().ok())
        .sum()
}

/// Which closures a callee may keep is asked of the functions with code, not of the stubs of std's others;
/// which of std's constants are stored, and which module a hook is in, is in the unit's summary. Before, the
/// three decoded 1,400, 500 and 400 entries; the 230 left of the last are functions the program loads.
#[test]
fn passes_over_every_definition_leave_std_s_unread() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("main.velt"), READS_A_FILE).unwrap();
    velt(dir, &["check", "main.velt"], None);
    let build = ["build", "main.velt", "--emit", "vir"];
    let said = velt(dir, &build, Some("sites"));
    assert!(said.contains("velt-decode: total "), "{said}");
    // Windows has no names of functions without debug info, which CI builds without; how much is read
    // doesn't depend on the system.
    if cfg!(windows) {
        return;
    }
    // Without names in the list, every limit below would hold.
    assert!(read_first_by(&said, &["::"]) > 1000, "{said}");
    for (pass, most) in [
        (&["kept_closures"][..], 100),
        (&["module_state::order"], 100),
        // The file, and the module it is.
        (&["live_roots::", "live::roots::"], 300),
    ] {
        let read = read_first_by(&said, pass);
        assert!(
            read <= most,
            "{pass:?} read {read} entries of std's unit: {said}"
        );
    }
}

/// Gives work to the steps that ask something of functions held as values, of objects seen as other types,
/// and of classes whose constructor calls a method of theirs.
const VIEWS_AND_VALUES: &str = r#"import { readFile } from "velt/fs";
class Base {
  constructor() { this.start(); }
  start(): void {}
}
class Late extends Base {
  parts: Map<string, number> = new Map();
  override start(): void { console.log("start"); }
}
class Product { name = "pen"; price = 2; }
interface Noted { name: string; note?: string }
interface Named { name: string }
const p: any = new Product();
const n = p as Noted;
n.note = "seen";
const s: string = p.name;
const m: Named = p;
const calls: any = { run: (a: number) => a + 1, go(b: number): number { return b; } };
type Fit = (a: number, b: number) => number;
const rest = (...all: number[]): number => all.length;
const fit: Fit = rest;
const wide: (a: number, b: number) => number = fit;
const boxed: any = wide;
type Press = (x: number, y: number) => void;
type Any1 = (x: number) => void;
const presses: Press[] = [];
function on(f: Press): void { presses.push(f); }
const hide: Any1 = (x: number) => { console.log("x", x); };
on(hide);
const held: any = presses[0];
const again = held as (x: number, y: number, z: number) => void;
again(1, 2, 3);
async function main2(): Promise<void> {
  const text = await readFile("main.velt");
  console.log(text.length > 0, n.note, s, m.name, calls.run(1), calls["go"](2), fit(1, 2), boxed(3, 4), new Late().parts.size);
}
const later: (() => Promise<void>)[] = [main2];
for (const f of later) await f();
"#;

/// No step of a check, or of a build, looks at every definition of std's unit, which has 137,000 entries
/// in all, 18,000 of them functions' bodies and as many records: a step asks whether the program has one
/// before it reads it (`lazy_std::walks`, `lazy_std::defs_of`), or takes a list the unit has. What is read
/// stays in memory: six steps that didn't ask held 70 MB for a program of UI components.
#[test]
fn no_step_reads_every_definition_of_std() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("main.velt"), VIEWS_AND_VALUES).unwrap();
    velt(dir, &["check", "main.velt"], None);
    // A build reaches 5,500 functions of std, those of the runtime among them; two rounds each.
    for (args, step, all) in [
        (&["check", "main.velt"][..], 5_000, 25_000),
        (&["build", "main.velt", "--emit", "vir"], 15_000, 75_000),
    ] {
        let said = velt(dir, args, Some("sites"));
        let total = (said.lines())
            .find_map(|l| l.strip_prefix("velt-decode: total "))
            .and_then(|l| l.split(' ').next()?.parse::<usize>().ok());
        let total = total.unwrap_or_else(|| panic!("{args:?}: no total in {said}"));
        // The first step to ask for an entry is the one in the list, so any that asks for all shows.
        let most = (said.lines())
            .filter_map(|l| l.strip_prefix("velt-decode:"))
            .filter_map(|l| l.split_whitespace().next()?.parse::<usize>().ok())
            .max();
        assert!(
            most.is_some_and(|n| (100..step).contains(&n)),
            "{args:?}: {said}"
        );
        assert!(
            (1_000..all).contains(&total),
            "{args:?}: {total} entries read: {said}"
        );
    }
}

/// What of `vir` is the program's own: its functions, and the texts that name a place in it, which are those of
/// the reads checked at run time. A build by the unit has other functions of std than a whole one.
fn of_the_program(vir: &str) -> std::collections::BTreeSet<&str> {
    (vir.lines())
        .filter_map(|l| match l.starts_with("static#") {
            true => l
                .split_once('"')
                .map(|(_, text)| text)
                .filter(|t| t.contains(" at main.velt:")),
            false => (l.strip_prefix("fn#")?.split_whitespace().nth(2))
                .and_then(|name| name.split('(').next())
                .filter(|name| name.starts_with("_V") && !name.starts_with("_V3std")),
        })
        .collect()
}

/// Which classes are below another is asked of the unit's summary, before every module of the program is
/// known: a class of std whose module only the program's last lines load is among them, and the program's own
/// have their fields' reads checked where std's constructor calls their methods. The check says what a whole
/// one does, the build has the same reads checked, and the program prints what the golden has.
#[test]
fn classes_below_another_include_those_a_program_loads_last() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    for name in ["unit_late_subclass", "unit_unset_in_std_ctor"] {
        let golden = |ext: &str| {
            std::fs::read_to_string(goldens.join(name).with_extension(ext))
                .ok()
                .map(|t| t.replace('\r', ""))
        };
        std::fs::write(dir.join("main.velt"), golden("velt").unwrap()).unwrap();
        let ran = |args: &[&str], units: &str| {
            let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
            let out = (cmd.args(args).current_dir(dir))
                .env("VELT_BUILD_CACHE", "off")
                .env("VELT_UNITS", units)
                .env("VELT_UNITS_DISK", dir.join("units"))
                .env("VELT_UNITS_MAKE", "1")
                .output()
                .unwrap();
            let text = |b: &[u8]| String::from_utf8_lossy(b).replace('\r', "");
            // Without the lines on the unit itself, such as that it was written to disk.
            let said = text(&out.stderr);
            let said = said.lines().filter(|l| !l.starts_with("velt-units:"));
            let said = said.collect::<Vec<_>>().join("\n");
            (out.status.code(), text(&out.stdout), said)
        };
        for args in [
            &["check", "main.velt"][..],
            &["build", "main.velt", "--emit", "vir"],
        ] {
            let (whole, by_unit) = (ran(args, "off"), ran(args, "2"));
            assert_eq!(whole.0, Some(0), "{name}: {}", whole.2);
            assert_eq!(
                of_the_program(&whole.1),
                of_the_program(&by_unit.1),
                "{name}"
            );
            assert_eq!(
                (whole.0, whole.2),
                (by_unit.0, by_unit.2),
                "{name}: {args:?}"
            );
        }
        let (code, out, said) = ran(&["run", "main.velt"], "2");
        let want = golden("code").map_or(0, |c| c.trim().parse().unwrap());
        assert_eq!(
            (code, Some(out)),
            (Some(want), golden("out")),
            "{name}: {said}"
        );
        assert!(
            said.contains(golden("stderr").unwrap_or_default().trim()),
            "{said}"
        );
    }
}
