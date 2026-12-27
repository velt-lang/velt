//! The order of body checks must not change acceptance, ordered diagnostics, shown
//! types or ownership (#7066, #7840). Share a parse among the check schedules. Separately
//! lower two orders without code generation, comparing the VIR by content.
//!
//! Pull requests sample one in forty by path, the queue one in eight.
//! Nightly (VELT_BODY_ORDER=nightly) checks both fixed
//! orders everywhere and adds five seeded orders and VIR in the sample. Set
//! VELT_BODY_ORDER=all to include VIR everywhere, VELT_BODY_SEED to repeat a night.

use super::{no_window, test_dir};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const KNOWN: &str = include_str!("body_order_known.txt");

type Witnesses = BTreeMap<&'static str, &'static str>;

fn known_cases(random: bool, all_vir: bool, rate: u64) -> BTreeMap<&'static str, Witnesses> {
    let mut cases = BTreeMap::new();
    for line in KNOWN
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let fields: Vec<_> = line.split_whitespace().collect();
        let &[name, kind, order, issue] = fields.as_slice() else {
            panic!("bad entry: {line}");
        };
        assert!(
            issue
                .strip_prefix('#')
                .is_some_and(|s| s.parse::<u32>().is_ok()),
            "{line}"
        );
        if (!random && order != "reverse")
            || (!all_vir && matches!(kind, "vir" | "build") && !sample(name, rate))
        {
            continue;
        }
        let known: &mut Witnesses = cases.entry(name).or_default();
        assert!(
            known.insert(kind, order).is_none(),
            "duplicate entry: {line}"
        );
    }
    cases
}

fn sample(name: &str, rate: u64) -> bool {
    name.starts_with("body_order/") || super::in_sample_of(name, rate)
}

fn unexpected(name: &str, known: &Witnesses, actual: Vec<(&str, String, String)>) -> Vec<String> {
    let mut witnessed = BTreeSet::new();
    let mut reported = BTreeSet::new();
    let mut errors = vec![];
    for (kind, order, why) in actual {
        match known.get(kind) {
            Some(&was) if was == order => {
                witnessed.insert(kind);
            }
            // Report the same difference only once across the shuffles.
            Some(_) if order != "reverse" => {}
            _ if reported.insert(kind) => errors.push(format!("{name} {kind} {order}\n  {why}")),
            _ => {}
        }
    }
    for (kind, order) in known {
        if !witnessed.contains(kind) {
            errors.push(format!(
                "{name} {kind} {order} now agrees, remove the entry"
            ));
        }
    }
    errors
}

#[test]
fn a_fixed_case_must_leave_the_list_and_a_new_difference_fails() {
    let known = BTreeMap::from([("types", "random:2")]);
    let failed = |kind, order: &str| (kind, order.to_string(), "line 1".to_string());
    assert!(unexpected("a", &known, vec![failed("types", "random:2")]).is_empty());
    assert_eq!(
        unexpected("a", &known, vec![failed("types", "random:3")]).len(),
        1
    );
    assert_eq!(
        unexpected("a", &known, vec![failed("accepted", "reverse")]).len(),
        2
    );
    assert!(difference("a\nb", "a\nc").contains("line 2"));
    assert!(difference("a\nb", "a").contains("<end>"));
}

fn command(home: &Path, pass: &str) -> Command {
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        // Each input is seen once in each cache. Reuse the generator executable,
        // never the other schedule's result or its offer of generated modules.
        .env("VELT_BUILD_CACHE", home.join(pass))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS", "off")
        .env_remove("VELT_BODY_REPORT")
        .env_remove("VELT_BODY_ORDERS")
        .env_remove("VELT_CHECK_BODIES")
        .env_remove("VELT_THROWN_SETS");
    c
}

fn difference(a: &str, b: &str) -> String {
    let mut left = a.split('\n');
    let mut right = b.split('\n');
    for line in 1.. {
        let (x, y) = (left.next(), right.next());
        if x != y {
            let brief =
                |s: Option<&str>| s.unwrap_or("<end>").chars().take(400).collect::<String>();
            return format!(
                "line {line}\n    forward: {}\n    other:   {}",
                brief(x),
                brief(y)
            );
        }
        if x.is_none() {
            break;
        }
    }
    String::new()
}

fn failure(err: &str) -> String {
    if let Some(place) = err
        .lines()
        .find_map(|s| s.split_once("panicked at ").map(|p| p.1))
    {
        return format!(
            "panicked: {}",
            place.trim_end_matches(':').replace('\\', "/")
        );
    }
    err.chars().take(500).collect()
}

#[test]
fn a_compiler_panic_is_one_failure_with_its_source_location() {
    assert_eq!(
        failure("thread 'velt-sema' panicked at body/notes.rs:144:1:\noverflow"),
        "panicked: body/notes.rs:144:1"
    );
    assert_eq!(failure("timeout"), "timeout");
}

fn run(mut cmd: Command) -> Result<(bool, String, String), String> {
    let out = cmd.output().map_err(|e| e.to_string())?;
    let err = String::from_utf8_lossy(&out.stderr);
    if !matches!(out.status.code(), Some(0 | 1))
        || err.contains("internal compiler error")
        || err.contains("VELT_GENERATOR_TIMEOUT=")
    {
        return Err(format!("{} ({})", failure(&err), out.status));
    }
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        err.into_owned(),
    ))
}

fn vir(file: &Path, home: &Path, order: &str) -> Result<(bool, String, String), String> {
    let mut c = command(home, order);
    c.arg("build")
        .arg(file)
        .args(["--emit", "vir"])
        .env("VELT_CHECK_BODIES", order)
        .env("VELT_BODY_VIR", "1");
    run(c)
}

struct Trial<'a> {
    seed: u64,
    random: bool,
    vir: bool,
    known: &'a BTreeMap<&'static str, &'static str>,
}

impl Trial<'_> {
    fn orders(&self) -> Vec<String> {
        let mut orders = vec!["reverse".to_string()];
        if self.random {
            // A difference seen only when shuffled must still be witnessed by
            // that seed, even when tonight's five orders happen to agree.
            for &order in self.known.values() {
                if order != "reverse" && !orders.iter().any(|o| o == order) {
                    orders.push(order.to_string());
                }
            }
            for i in 0..5 {
                let order = format!("random:{}", self.seed.wrapping_add(i));
                if !orders.contains(&order) {
                    orders.push(order);
                }
            }
        }
        orders
    }
}

fn compare(
    file: &Path,
    home: &Path,
    trial: &Trial<'_>,
    accepted: &AtomicUsize,
) -> Vec<(&'static str, String, String)> {
    let dir = tempfile::tempdir_in(home).unwrap();
    let orders = trial.orders();
    let mut c = command(home, "checks");
    c.arg("check")
        .arg(file)
        .env("VELT_BODY_REPORT", dir.path())
        .env("VELT_BODY_ORDERS", orders.join(","));
    let mut result = vec![];
    let read = |order: &str, kind: &str| {
        let path = dir
            .path()
            .join(format!("{}.{kind}", order.replace(':', "-")));
        std::fs::read_to_string(path).ok()
    };
    // A child can stop on a particular schedule. Keep the results of completed
    // schedules and name the first missing report. Never forgive a failed process.
    let run = run(c);
    let failed = |order: &str, reason: &str| ("failed", order.to_string(), reason.to_string());
    // A parse error can stop the command before there are bodies to order.
    if let Some(first) = read("forward", "reports") {
        let types = read("forward", "types").unwrap_or_default();
        if first.starts_with("true\n") {
            if types.is_empty() {
                return vec![failed("forward", "no types")];
            }
            accepted.fetch_add(1, Ordering::Relaxed);
        }
        for order in orders {
            let Some(next) = read(&order, "reports") else {
                result.push(failed(
                    &order,
                    &run.err().unwrap_or_else(|| "missing reports".into()),
                ));
                return result;
            };
            let other = read(&order, "types").unwrap_or_default();
            let (kind, why) = if first != next {
                let k = if first.lines().next() == next.lines().next() {
                    "messages"
                } else {
                    "accepted"
                };
                (k, difference(&first, &next))
            } else if first.starts_with("true\n") && types != other {
                ("types", difference(&types, &other))
            } else {
                continue;
            };
            result.push((kind, order, why));
        }
    } else if let Ok((ok, _, err)) = &run {
        if *ok || err.is_empty() {
            return vec![failed("forward", "no order reports")];
        }
    }
    if let Err(why) = run {
        result.push(failed("forward", &why));
        return result;
    }
    if trial.vir {
        let mut lower = |order: &str| {
            vir(file, home, order).map_err(|why| {
                result.push(failed(order, &format!("lowering: {why}")));
            })
        };
        let Ok((a, x, e)) = lower("forward") else {
            return result;
        };
        let Ok((b, y, f)) = lower("reverse") else {
            return result;
        };
        if a != b || e != f {
            result.push((
                "build",
                "reverse".into(),
                format!("{a} vs {b} {}", difference(&e, &f)),
            ));
        } else if x != y {
            result.push(("vir", "reverse".into(), difference(&x, &y)));
        }
    }
    result
}

/// The `.velt` files under `dir` that are programs.
fn programs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('_') {
            continue;
        }
        if p.is_dir() {
            programs(&p, out);
        } else if name.ends_with(".velt") && name != "package.velt" {
            out.push(p);
        }
    }
}

#[test]
#[ignore = "the golden shards compare body schedules alongside eager std"]
fn programs_are_the_same_with_their_bodies_checked_in_reverse() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let root = tests.join("../../../tests");
    let (mut files, mut own) = (vec![], vec![]);
    programs(&root.join("golden"), &mut files);
    programs(&tests.join("body_order"), &mut own);
    let name_of = |p: &Path| -> String {
        let name = (p.strip_prefix(&root)).or_else(|_| p.strip_prefix(&tests));
        name.unwrap_or(p).to_string_lossy().replace('\\', "/")
    };
    assert!(files.len() > 1000, "{} goldens", files.len());
    let mode = std::env::var("VELT_BODY_ORDER").unwrap_or_default();
    if mode == "skip" {
        return;
    }
    let all = mode == "all";
    let nightly = mode == "nightly" || all;
    let seed = std::env::var("VELT_BODY_SEED")
        .ok()
        .or_else(|| {
            nightly
                .then(|| std::env::var("GITHUB_RUN_ID").ok())
                .flatten()
        })
        .map_or(7066, |v| v.parse::<u64>().expect("numeric VELT_BODY_SEED"));
    let shuffle = nightly || std::env::var_os("VELT_BODY_SEED").is_some();
    let pr = !nightly && std::env::var("GITHUB_EVENT_NAME").as_deref() == Ok("pull_request");
    let rate = if pr { 40 } else { 8 };
    let cases = known_cases(shuffle, all, rate);
    for &path in cases.keys() {
        let parent = if path.starts_with("golden/") {
            &root
        } else {
            &tests
        };
        assert!(
            parent.join(path).is_file(),
            "{path} is gone, remove the entry"
        );
    }
    if !nightly {
        files.retain(|p| sample(&name_of(p), rate));
    }
    files.extend(own);
    let filter = std::env::var("VELT_GOLDEN").ok();
    if let Some(f) = &filter {
        files.retain(|p| name_of(p).contains(f.as_str()));
    }
    files.sort();
    assert!(!files.is_empty(), "no program for {filter:?}");
    let shards = super::keep_shard(&mut files);
    eprintln!(
        "body order: {} programs, VELT_BODY_SEED={seed}",
        files.len()
    );
    let (next, accepted) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let found = Mutex::new(vec![]);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let home = test_dir::TestDir::new();
    std::thread::scope(|s| {
        for w in 0..workers {
            let (next, accepted, found, files) = (&next, &accepted, &found, &files);
            let home = home.path().join(w.to_string());
            std::fs::create_dir_all(&home).unwrap();
            let (name_of, cases) = (&name_of, &cases);
            s.spawn(move || {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let name = name_of(file);
                    let random = shuffle && sample(&name, rate);
                    let vir = all || sample(&name, rate);
                    let empty = Witnesses::new();
                    let known = cases.get(name.as_str()).unwrap_or(&empty);
                    let trial = Trial {
                        seed,
                        random,
                        vir,
                        known,
                    };
                    let actual = compare(file, &home, &trial, accepted);
                    let errors = unexpected(&name, known, actual);
                    found.lock().unwrap().extend(errors);
                }
            });
        }
    });
    let count = accepted.into_inner();
    eprintln!("body order: {count} accepted with types");
    let mut found = found.into_inner().unwrap();
    let minimum = if nightly { 1000 } else { 800 / rate as usize };
    if filter.is_none() && count <= minimum / shards {
        found.push(format!("only {count} accepted with types"));
    }
    found.sort();
    assert!(
        found.is_empty(),
        "{} differences, VELT_BODY_SEED={seed}\n{}",
        found.len(),
        found.join("\n")
    );
}
