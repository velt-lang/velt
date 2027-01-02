//! The goldens of a run that builds from std's unit on disk (`VELT_UNITS_DISK`): each one it can
//! serve with `VELT_UNITS=always`, and with `VELT_UNITS=auto` and `VELT_GOLDEN_UNITS` those where
//! that pays, as such builds of a user's are once `velt cache warm` has made the unit. A build no unit
//! serves is a whole-program build and does the same, so such a run counts which goldens took the
//! unit and fails for one built without it for a reason that is not known here ([`KNOWN`]): else it
//! could pass and have checked nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// Why a program is built without std's unit, as `VELT_UNITS_SAY` tells it: it changes what std's
/// check depends on, or costs less without the unit.
const KNOWN: &[&str] = &[
    PAYS_WHOLE,
    "the program defines a symbol brand",
    "the program defines a global namespace",
    "the program adds to an interface of the unit's",
    "the program has a class named as one std's overloads look up",
    "`get message()` on a class extending `Error`",
    // `velt cache warm` makes the unit of the programs that do none of these.
    ": no unit for that",
];

/// Goldens built without the unit for a reason that is right for them and would be a fault of another: by a
/// part of the path, and what the build says.
const KNOWN_OF: &[(&str, &str)] = &[
    // A method only a dynamic value may run, at a type a generator might refuse: it has no code on purpose
    // (velt_sema `generated::demand`), and only a whole build tells that from an instance that was missed.
    (
        "lang/any_method_json",
        "built whole-program: no generated code for an instance of",
    ),
];

/// Is `why` the known reason of the golden `rel` ([`KNOWN_OF`])?
fn known_of(rel: &str, why: &str) -> Option<&'static str> {
    let of = KNOWN_OF
        .iter()
        .find(|(path, said)| rel.contains(path) && why.contains(said));
    of.map(|(_, said)| *said)
}

/// What a build says that finds std's unit, but none with the program's packages in it.
const NO_PACKAGES: &str = "no unit on disk with the program's packages";

/// What a build says of having found no unit with its packages.
fn lacks_packages(stderr: &str) -> Option<String> {
    let l = stderr.lines().find(|l| l.contains(NO_PACKAGES))?;
    Some(format!("{l} (SERVERS in crates/xtask/src/check/units.rs)"))
}

/// Does this run have a unit with the packages of the golden `rel`, too (`cargo xtask check --part units` makes
/// those of the servers)?
fn packages_made(rel: &str) -> bool {
    std::env::var_os("VELT_GOLDEN_PACKAGES").is_some() && rel.contains("http_server/")
}

/// A program with an error that only the lowering finds.
const LOWERING: &str = "an error of the lowering, asked of a whole-program build";

/// The driver's rule (`units_pay`), which `VELT_UNITS=always` doesn't ask.
const PAYS_WHOLE: &str = "checked whole, which costs less";

/// The goldens of [`SAMPLE`]'s run that every run has, by a part of their path: servers and
/// isolates use the most of std that runs tasks.
const ALWAYS: &[&str] = &["http_server/", "http_handler", "isolate_"];

/// One in this many of the other goldens with async code is in a day's sample.
const SAMPLE: u64 = 16;

/// Does this run build from a unit on disk?
fn on() -> bool {
    always() || by_the_rule()
}

/// Does each program take the unit that can?
fn always() -> bool {
    std::env::var("VELT_UNITS").is_ok_and(|v| v == "always")
}

/// Do the builds take the unit where that pays?
fn by_the_rule() -> bool {
    std::env::var("VELT_UNITS").is_ok_and(|v| v == "auto")
        && std::env::var_os("VELT_GOLDEN_UNITS").is_some()
}

/// In such a run, leaves of `files` those with async code, which most of std's unit is for (the
/// others are built as in any other run), and of those a day's sample with `VELT_GOLDEN_UNITS=sample`
/// (`sample:<n>`: the n-th day's); all of them with `VELT_GOLDEN_UNITS=all`. Checks that there is a
/// unit.
pub fn only_from_the_unit(files: &mut Vec<PathBuf>, velt: &str, work: &Path) {
    if !on() {
        return;
    }
    unit_on_disk(velt, work);
    let asked = std::env::var("VELT_GOLDEN_UNITS").ok();
    if asked.as_deref() == Some("all") {
        return;
    }
    files.retain(|f| {
        let src = std::fs::read_to_string(f).unwrap_or_default();
        src.contains("async") || src.contains("await")
    });
    let Some(asked) = asked else {
        return;
    };
    let day = day(&asked).unwrap_or_else(|| {
        panic!("VELT_GOLDEN_UNITS must be sample, sample:<day> or all, not `{asked}`")
    });
    let all = files.len();
    let root = crate::root();
    files.retain(|f| sampled(&f.strip_prefix(&root).unwrap_or(f).to_string_lossy(), day));
    println!(
        "golden: {} of {all} goldens with async code, the sample VELT_GOLDEN_UNITS=sample:{}",
        files.len(),
        day % SAMPLE
    );
}

/// The day `VELT_GOLDEN_UNITS` asks for: today, or the one it names.
fn day(asked: &str) -> Option<u64> {
    match asked.split_once(':') {
        None if asked == "sample" => {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            Some(now.unwrap().as_secs() / 86_400)
        }
        Some(("sample", n)) => n.parse().ok(),
        _ => None,
    }
}

/// Is the golden at `rel` in the sample of `day`? By a hash of its path, the same on every OS.
fn sampled(rel: &str, day: u64) -> bool {
    let path = rel.replace('\\', "/");
    ALWAYS.iter().any(|a| path.contains(a))
        || crate::golden_sample::path_hash(rel) % SAMPLE == day % SAMPLE
}

/// Asks the build `cmd` to say whether it takes the unit, for [`took`].
pub fn say(cmd: &mut Command) {
    if on() {
        cmd.env("VELT_UNITS_SAY", "1");
    }
}

/// How the goldens were built: by the unit, or by the reason they were not, the runs.
static TOOK: Mutex<BTreeMap<String, BTreeSet<String>>> = Mutex::new(BTreeMap::new());

/// What a build that says so ([`say`]) did.
#[derive(Debug, PartialEq)]
enum How {
    Unit,
    /// Without the unit, for one of the [`KNOWN`] reasons.
    Known(&'static str),
    /// The executable of the run before, of an unchanged program (`// check: also with`).
    Again,
    /// Refused before a unit is looked for: it does not parse, or an import resolves to nothing.
    NotReached,
    /// Without the unit, and this is all it said.
    Whole(String),
}

fn how(stderr: &str, built: bool) -> How {
    let said: Vec<&str> = (stderr.lines())
        .filter_map(|l| l.strip_prefix("velt-units: "))
        .collect();
    let without = |l: &&&str| {
        [
            "whole-program",
            "not kept on disk",
            "can't serve",
            "without",
            "no std unit",
        ]
        .iter()
        .any(|w| l.contains(w))
    };
    // A unit that is there and doesn't decode is no known reason, whatever else is said.
    if let Some(l) = said.iter().find(|l| l.contains("refused from disk")) {
        return How::Whole(l.to_string());
    }
    // One refused for an error of the lowering, which a whole-program build of it has too.
    let of_both = |l: &&&str| l.contains("built whole-program: lowering reports");
    if !built && said.iter().any(|l| of_both(&l)) {
        return How::Known(LOWERING);
    }
    let known = KNOWN.iter().find(|k| said.iter().any(|l| l.contains(**k)));
    match (known, said.iter().find(without)) {
        (Some(k), _) => How::Known(k),
        (None, Some(l)) => How::Whole(l.to_string()),
        (None, None)
            if said
                .iter()
                .any(|l| l.contains("std's unit loaded from disk")) =>
        {
            How::Unit
        }
        (None, None) if said.iter().any(|l| l.contains("used again")) => How::Again,
        (None, None) if !built => How::NotReached,
        (None, None) => How::Whole("it doesn't say why".into()),
    }
}

/// Counts how the build of `rel` in `mode`, which wrote `stderr`, was made; the golden's failure
/// when it should have taken the unit and did not. `built`: the program was built, not refused.
pub fn took(rel: &str, mode: Option<&str>, stderr: &str, built: bool) -> Option<String> {
    if !on() {
        return None;
    }
    let mode = mode.unwrap_or("debug");
    let how = match lacks_packages(stderr).filter(|_| packages_made(rel)) {
        Some(why) => How::Whole(why),
        None => how(stderr, built),
    };
    let how = match how {
        How::Whole(why) => known_of(rel, &why).map_or(How::Whole(why), How::Known),
        how => how,
    };
    let (as_, failure) = match how {
        How::Unit => ("from std's unit".into(), None),
        How::Known(k) => (format!("without it: {}", k.trim_start_matches(": ")), None),
        How::Again => ("used again as built before".into(), None),
        How::NotReached => ("refused before a unit is looked for".into(), None),
        How::Whole(why) => (
            "without it, NOT KNOWN WHY".into(),
            Some(format!(
                "{rel} [{mode}]: built without std's unit on disk: {why}"
            )),
        ),
    };
    let mut took = TOOK.lock().unwrap_or_else(|e| e.into_inner());
    took.entry(as_)
        .or_default()
        .insert(format!("{rel} [{mode}]"));
    failure
}

/// The least part, in percent, of a shard's builds that take the unit: 97 of 100 do, and a known
/// reason that suddenly holds for many programs is a fault of its own.
const LEAST: usize = 90;

/// Did too few of `took`'s builds take the unit? Asked of a shard, not of a few goldens picked by
/// name: any one of them may have its reason. By the driver's rule, those that cost less whole are
/// not expected to.
fn too_few(took: &BTreeMap<String, BTreeSet<String>>, by_the_rule: bool) -> Option<String> {
    let asked = |how: &str| !(by_the_rule && how.ends_with(PAYS_WHOLE));
    let runs = |of: &str| -> usize {
        let of = (took.iter()).filter(|(how, _)| how.starts_with(of) && asked(how));
        of.map(|(_, runs)| runs.len()).sum()
    };
    let (unit, without) = (runs("from std's unit"), runs("without it"));
    let all = unit + without;
    (unit == 0 || all >= 100 && unit * 100 < all * LEAST).then(|| {
        format!("only {unit} of {all} builds took std's unit from disk, not {LEAST} of 100")
    })
}

/// Prints how many goldens were built in which way; what is wrong when too few took the unit.
pub fn report() -> Option<String> {
    let took = TOOK.lock().unwrap_or_else(|e| e.into_inner());
    if !on() || took.is_empty() {
        return None;
    }
    for (how, runs) in took.iter() {
        println!("golden: {} builds {how}", runs.len());
    }
    too_few(&took, by_the_rule())
}

/// Check that a build starts from the unit, so that the run is not of whole-program builds.
fn unit_on_disk(velt: &str, work: &Path) {
    let main = work.join("unit-on-disk.velt");
    std::fs::write(&main, "await Promise.resolve();\n").unwrap();
    let exe = work.join(format!("unit-on-disk{}", std::env::consts::EXE_SUFFIX));
    let built = (crate::no_window::command(velt).arg("build").arg("-o"))
        .arg(exe)
        .arg(&main)
        .env("VELT_UNITS", "always")
        .env("VELT_UNITS_SAY", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&built.stderr);
    assert_eq!(
        how(&said, built.status.success()),
        How::Unit,
        "no std's unit in VELT_UNITS_DISK (`velt cache warm` makes it):\n{said}"
    );
}

#[test]
fn a_build_without_the_unit_fails_unless_its_reason_is_known() {
    let loaded = "velt-units: std's unit loaded from disk (9 bytes, 1.0 ms)\n";
    assert_eq!(how(loaded, true), How::Unit);
    assert_eq!(how(loaded, false), How::Unit);
    let brand = "velt-units: std's unit not kept on disk: the program defines a symbol brand\n\
                 velt-units: std's unit can't serve this check: std's unit is not this program's\n";
    assert_eq!(
        how(brand, true),
        How::Known("the program defines a symbol brand")
    );
    let ctor = "velt-units: std's unit can't serve this check: the program reads a `constructor`: no unit for that\n";
    assert_eq!(how(ctor, true), How::Known(": no unit for that"));
    let damaged = "std's unit refused from disk (24190218 bytes, 6.0 ms)";
    let said = format!(
        "velt-units: {damaged}\nvelt-units: std's unit can't serve this check: the program makes \
         objects without a prototype: no unit for that\n"
    );
    assert_eq!(how(&said, true), How::Whole(damaged.into()));
    // A unit that loads and then doesn't serve the program.
    let small = "velt-units: checked whole, which costs less: it has no async code\n";
    assert_eq!(how(small, true), How::Known(PAYS_WHOLE));
    let refused = format!("{loaded}velt-units: built whole-program: no body\n");
    assert_eq!(
        how(&refused, true),
        How::Whole("built whole-program: no body".into())
    );
    // Over std's unit, as none has the program's packages: a fault where one was made for them.
    let lacks = format!("velt-units: {NO_PACKAGES}: checked over std's unit\n{loaded}");
    assert_eq!(how(&lacks, true), How::Unit);
    assert!(lacks_packages(&lacks).is_some() && lacks_packages(loaded).is_none());
    // An error of the lowering: the program's when a whole-program build has it too, else a fault.
    let error = format!("{loaded}velt-units: built whole-program: lowering reports `no`\n");
    assert_eq!(how(&error, false), How::Known(LOWERING));
    assert!(matches!(how(&error, true), How::Whole(_)));
    for why in [
        "std's unit refused from disk (9 bytes, 1.0 ms)",
        "std's unit can't serve this check: std's unit is not on disk or does not load",
        "no std unit on disk for these std sources: checked whole-program",
    ] {
        let said = format!("velt-units: {why}\n");
        assert_eq!(how(&said, true), How::Whole(why.into()));
    }
    let again = "velt-units: the program is as it was built last: used again\n";
    assert_eq!(how(again, true), How::Again);
    // Nothing said: a program that was built looked for a unit, one that doesn't parse did not.
    assert!(matches!(how("", true), How::Whole(_)));
    assert_eq!(how("error: expected `;`\n", false), How::NotReached);
}

/// The reason of one golden is a fault of every other, and another reason is one of that golden too.
#[test]
fn a_reason_known_of_one_golden_is_none_for_another() {
    let (path, said) = KNOWN_OF[0];
    let why = format!("{said} `std/encoding/json/generated::parseJsonTop`");
    assert_eq!(known_of(&format!("{path}.velt"), &why), Some(said));
    assert_eq!(known_of("lang/any_method.velt", &why), None);
    assert_eq!(known_of(path, "built whole-program: no body"), None);
}

/// A reason the compiler words anew fails the first golden that has it, and none may have it
/// today: every one is looked up where it is said.
#[test]
fn every_known_reason_is_one_the_compiler_says() {
    let said: String = [
        include_str!("../../../velt_sema/src/units/disk.rs"),
        include_str!("../../src/driver/units_pay.rs"),
    ]
    .iter()
    .flat_map(|source| source.lines())
    .filter(|l| !l.trim_start().starts_with("//"))
    .collect();
    for known in KNOWN {
        let words = known.trim_start_matches("the program ");
        assert!(said.contains(words), "nothing says `{known}` any more");
    }
}

#[test]
fn a_shard_with_few_builds_from_the_unit_fails() {
    let took_of = |unit: usize, without: usize, by_the_rule: bool| {
        let runs = |n: usize| (0..n).map(|i| i.to_string()).collect::<BTreeSet<_>>();
        let took = BTreeMap::from([
            ("from std's unit".to_string(), runs(unit)),
            (format!("without it: {PAYS_WHOLE}"), runs(without)),
        ]);
        too_few(&took, by_the_rule)
    };
    let took = |unit, without| took_of(unit, without, false);
    assert_eq!(took(324, 5), None);
    assert!(took(89, 11).is_some() && took(90, 10).is_none());
    // A few goldens picked by name.
    assert_eq!(took(1, 3), None);
    assert!(took(0, 3).is_some());
    // Most programs cost less whole.
    assert_eq!(took_of(300, 900, true), None);
    assert!(took_of(0, 900, true).is_some());
}

#[test]
fn the_days_samples_cover_every_golden() {
    let rel = |i: u64| format!("tests/golden/lang/a{i}.velt");
    for i in 0..500 {
        let days: Vec<u64> = (0..SAMPLE).filter(|&d| sampled(&rel(i), d)).collect();
        assert_eq!(days.len(), 1, "{}", rel(i));
        assert!(sampled(&rel(i).replace('/', "\\"), days[0] + SAMPLE));
    }
    assert!((0..SAMPLE).all(|d| sampled("tests\\golden\\std\\http_server\\a.velt", d)));
    assert_eq!(
        (day("sample:7"), day("samples"), day("sample:x")),
        (Some(7), None, None)
    );
    assert!(day("sample").is_some_and(|d| d > 20_000));
}
