//! Loading std modules during the check changes nothing but the cost (#2161 step 3,
//! docs/internals/design/lazy-std.md "Loading on demand"): every golden, built with `--emit vir`
//! with its std modules loaded on demand and with `VELT_EAGER_STD=1` (all loaded up front), gives
//! the same bytes, and a golden that does not build fails the same way. A difference is a source
//! rewrite an added module missed, or something in the VIR that depends on the order sema numbers
//! things in.
//!
//! Long: selected by `cargo xtask affected`, which runs it with `--ignored` next to the goldens
//! (the gate's `golden` part, so in CI it runs beside the unit tests instead of after them). It
//! compares the sample, one golden in [`SAMPLE_ONE_IN`] chosen by a hash of its name
//! ([`in_sample`]), unless `VELT_VIR_IDENTITY=all` asks for every golden ([`every_golden`]). The
//! merge queue, the checks after merging and a local run compare the sample; the nightly gate on
//! Linux, and the pull request of a change to the code loading std on demand, every golden
//! (`Plan::vir_identity_queue` and `Plan::vir_identity_pr` in crates/xtask/src/plan.rs).
//! `VELT_GOLDEN_SHARD=<i>/<n>` compares every n-th of them only, as the goldens' shards do.

#[path = "eager_std_identity/body_order.rs"]
mod body_order;
mod no_window;
#[path = "eager_std_identity/site_vars.rs"]
mod site_vars;
mod test_dir;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Compared, and reported apart from the rest, each with its issue: generated function names vary
/// between runs (#2226); since #2649's switch, the statics' order where the executor's modules
/// load mid-check (#2926); the inliner's budget, once used up, is spent in an order that follows
/// sema's numbering (#2843).
const KNOWN: &[(&str, u32)] = &[
    ("lang/union_erased_layout.velt", 2226),
    ("lang/any_array_length_view.velt", 2926),
    ("lang/as_narrowing_panics.velt", 2926),
    ("lang/cast_class_union_checked.velt", 2926),
    ("lang/constructor_parameter_properties.velt", 2926),
    ("lang/extend_inherited.velt", 2926),
    ("lang/extend_static_inherited.velt", 2926),
    ("lang/getter_override_write.velt", 2926),
    ("lang/instanceof_or_join.velt", 2926),
    ("lang/literal_accessor_contexts.velt", 2843),
    ("lang/private_names_union_slot.velt", 2926),
    ("std/error_name_field_order.velt", 2926),
];

/// One golden in this many, in the sample.
const SAMPLE_ONE_IN: u64 = 8;

/// Whether the golden `name` (its path under `tests/golden`, with `/`) is in the sample: chosen by
/// a hash of its name, so a new golden moves no other in or out, and the same on every machine.
fn in_sample(name: &str) -> bool {
    in_sample_of(name, SAMPLE_ONE_IN)
}

/// [`in_sample`] of a sample of one golden in `one_in`.
fn in_sample_of(name: &str, one_in: u64) -> bool {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    hash % one_in == 0
}

/// `VELT_VIR_IDENTITY=all`: every golden, not the sample (the nightly gate on Linux, and a change
/// to the code loading std on demand, in its pull request or by hand). Anything else (unset, `sample`) is the sample;
/// xtask doesn't run the test at all for `skip`.
fn every_golden() -> bool {
    std::env::var("VELT_VIR_IDENTITY").is_ok_and(|v| v == "all")
}

#[test]
fn the_sample_is_a_fixed_fraction_by_name() {
    let sampled = (0..8_000)
        .filter(|i| in_sample(&format!("lang/g{i}.velt")))
        .count();
    assert!((800..1200).contains(&sampled), "{sampled} of 8,000");
}

/// `VELT_GOLDEN_SHARD=<i>/<n>` (1-based), as the golden test reads it; `(1, 1)` without it.
fn shard() -> (usize, usize) {
    let Ok(spec) = std::env::var("VELT_GOLDEN_SHARD") else {
        return (1, 1);
    };
    let parsed = spec.split_once('/').and_then(|(i, n)| {
        Some((
            i.trim().parse::<usize>().ok()?,
            n.trim().parse::<usize>().ok()?,
        ))
    });
    match parsed {
        Some((i, n)) if i >= 1 && i <= n => (i, n),
        _ => panic!("VELT_GOLDEN_SHARD must be <i>/<n> with 1 <= i <= n, not `{spec}`"),
    }
}

/// Keeps the files of this shard ([`shard`]): every n-th of the sorted `files`. Returns n, by
/// which the counts a whole run must reach are divided.
fn keep_shard(files: &mut Vec<PathBuf>) -> usize {
    let (i, n) = shard();
    keep_shard_of(files, i, n);
    if n > 1 {
        eprintln!("shard {i}/{n}: {} files", files.len());
    }
    n
}

/// Keeps every n-th of `files`, starting at the i-th (1-based).
fn keep_shard_of<T>(files: &mut Vec<T>, i: usize, n: usize) {
    let mut k = 0;
    files.retain(|_| {
        k += 1;
        (k - 1) % n == i - 1
    });
}

#[test]
fn shards_cover_every_file_once() {
    let all: Vec<usize> = (0..10).collect();
    let mut seen = vec![];
    for i in 1..=3 {
        let mut files = all.clone();
        keep_shard_of(&mut files, i, 3);
        assert!((3..=4).contains(&files.len()), "shard {i}: {files:?}");
        seen.extend(files);
    }
    seen.sort();
    assert_eq!(seen, all);
}

fn goldens(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if name != "errors" {
                goldens(&p, out);
            }
        } else if name.ends_with(".velt") && !name.starts_with('_') {
            out.push(p);
        }
    }
}

/// `--emit vir` of `file`: whether it built, the VIR, and what it reported.
fn vir(file: &Path, home: &Path, eager: bool) -> (bool, Vec<u8>, Vec<u8>) {
    let mut c = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build")
        .arg(file)
        .args(["--emit", "vir"])
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off");
    match eager {
        true => c.env("VELT_EAGER_STD", "1"),
        false => c.env_remove("VELT_EAGER_STD"),
    };
    let out = c.output().unwrap();
    (out.status.success(), out.stdout, out.stderr)
}

/// The goldens, whose first different line per golden is reported; `built` counts those that build
/// both ways.
fn differs(file: &Path, home: &Path, built: &AtomicUsize) -> Option<String> {
    let (lazy_ok, lazy, lazy_err) = vir(file, home, false);
    let (eager_ok, eager, eager_err) = vir(file, home, true);
    if lazy_ok && eager_ok {
        built.fetch_add(1, Ordering::Relaxed);
    }
    if lazy_ok != eager_ok {
        let err = if lazy_ok { &eager_err } else { &lazy_err };
        let err: String = String::from_utf8_lossy(err).chars().take(400).collect();
        return Some(format!(
            "builds on demand: {lazy_ok}; up front: {eager_ok}: {err}"
        ));
    }
    let (a, b) = match lazy_ok {
        true => (lazy, eager),
        false => (lazy_err, eager_err),
    };
    if a == b {
        return None;
    }
    let (a, b) = (String::from_utf8_lossy(&a), String::from_utf8_lossy(&b));
    let found = a.lines().zip(b.lines()).find(|(x, y)| x != y);
    Some(match found {
        Some((x, y)) => format!("on demand: {x}\n  up front: {y}"),
        None => "one is longer".into(),
    })
}

#[test]
#[ignore = "builds the sample of the goldens (all with VELT_VIR_IDENTITY=all) twice: `cargo xtask check` runs it when sema, the loader, lowering or std change"]
fn every_golden_has_the_same_vir_with_std_up_front_and_on_demand() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut files = vec![];
    goldens(&root, &mut files);
    files.sort();
    assert!(files.len() > 1000, "{} goldens", files.len());
    // Only part of them, for a look while working (`VELT_GOLDEN=m1/`).
    if let Some(f) = std::env::var_os("VELT_GOLDEN") {
        let f = f.to_string_lossy().into_owned();
        files.retain(|p| p.to_string_lossy().contains(&f));
    }
    let filtered = std::env::var_os("VELT_GOLDEN").is_some();
    let sample = !every_golden();
    if sample {
        files.retain(|p| {
            let name = p.strip_prefix(&root).unwrap_or(p).to_string_lossy();
            in_sample(&name.replace('\\', "/"))
        });
        eprintln!("the sample: {} goldens", files.len());
    }
    let shards = keep_shard(&mut files);
    let next = AtomicUsize::new(0);
    let built = AtomicUsize::new(0);
    let found = Mutex::new(vec![]);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let home = test_dir::TestDir::new();
    std::thread::scope(|s| {
        for w in 0..workers {
            let (next, built, found, files, root) = (&next, &built, &found, &files, &root);
            let home = home.path().join(w.to_string());
            s.spawn(move || {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(why) = differs(file, &home, built) {
                        let name = file.strip_prefix(root).unwrap_or(file);
                        let name = name.to_string_lossy().replace('\\', "/");
                        found.lock().unwrap().push((name, why));
                    }
                }
            });
        }
    });
    // Two identical compile failures count as a match: a broken setup must not pass that way.
    let built = built.into_inner();
    assert!(
        filtered || built > if sample { 100 } else { 1000 } / shards,
        "only {built} of {} goldens built",
        files.len()
    );
    let mut found = found.into_inner().unwrap();
    found.sort();
    let (known, new): (Vec<_>, Vec<_>) = found
        .into_iter()
        .partition(|(name, _)| KNOWN.iter().any(|(k, _)| k == name));
    for (name, why) in &known {
        let issue = KNOWN.iter().find(|(k, _)| k == name).map_or(0, |&(_, i)| i);
        eprintln!("known difference (#{issue}): {name}\n  {why}");
    }
    let listed: Vec<String> = new.iter().map(|(n, why)| format!("{n}\n  {why}")).collect();
    assert!(
        new.is_empty(),
        "{} of {} goldens differ:\n{}",
        new.len(),
        files.len(),
        listed.join("\n")
    );
}

/// Goldens compared on every run, not only in the sample: each a way std up front differs from
/// std on demand that once stopped a build (a closure's environment holding a cell, whose
/// transfer entry began a transfer with the map's module loaded up front though nothing in the
/// program starts one, #3584).
const ALWAYS: &[&str] = &[
    // A package alone uses array views and named encodings. Their modules used to change
    // which classes a dispatch through `any` tested, and in which order.
    "std/late_hook_package/main.velt",
    // An adapter's generic union must have the tags of the same union written in std.
    "lang/iface_adapter_generic_methods.velt",
    "lang/kept_fn_generic_sink.velt",
    "lang/method_value_on_off.velt",
    // Iterator helpers and walks through `any`, whose modules a check demands (#4034).
    "std/map_set_iterator_helpers.velt",
    "std/map_set_iterator_shapes.velt",
    "std/map_set_iterator_positions.velt",
    "std/map_set_iterator_reduce_empty.velt",
    "std/map_set_iterator_take_negative.velt",
    "std/map_set_iterator_drop_nan.velt",
    "std/map_set_iterator_helper_any_first.velt",
    "std/map_set_iterators_any.velt",
    "std/map_set_iterators_any_left.velt",
    "std/map_set_iterators_any_kinds.velt",
    // A `%j` in a format string held by a constant: `JSON` was not loaded up front for it.
    "std/console_format_const.velt",
    // An array and a generator as `Iterable` through `any`: the conversion's types were compared
    // in the order of their ids, which swapped two layouts with std up front (#4625, #4551).
    "std/any_as_iterable.velt",
    // A replacer returning `any` without `Function` in the program: the walk's module
    // (std/prelude/json/this_walk) was refused to the demand with std up front.
    "std/json_replacer_ancestors.velt",
    // `BigInt("…")` of velt/math's `BigInt`, whose conversion's module
    // (std/prelude/bigint/convert) a check demands: with std up front it was not served, an ICE.
    "std/bigint_shared_reads.velt",
    // An object literal's method read as a value, whose hook's module a check demands: with std
    // up front it was not served (#4678).
    "lang/any_literal_this_value.velt",
    "lang/any_literal_this_value_generic.velt",
    "lang/any_literal_this_value_identity.velt",
    "lang/any_literal_this_value_throws.velt",
    // A record of views: std's record views were checked before `Proxy` was loaded.
    "lang/element_cast_views.velt",
    // The types a proxy may hold were tested for in the order of their ids.
    "lang/object_cast_view.velt",
    // Views of objects, which demand `Proxy`'s module: with std up front it was not served, so
    // the program had no views (and one with an interface's field written failed to build).
    "lang/object_view_reads_whole.velt",
    "lang/any_object_iface_write_view.velt",
    // An object literal with an accessor whose key is known at run time, whose module a check
    // demands: loaded up front for every program it brought `Proxy`, which an `any` can hold.
    "lang/object_accessor_run_time_key.velt",
    "lang/object_accessor_run_time_key_alone.velt",
];

#[test]
fn the_goldens_that_once_differed_have_the_same_vir_with_std_up_front_and_on_demand() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let home = test_dir::TestDir::new();
    let built = AtomicUsize::new(0);
    let found: Vec<String> = (ALWAYS.iter())
        .filter_map(|name| {
            differs(&root.join(name), home.path(), &built).map(|w| format!("{name}\n  {w}"))
        })
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
    assert_eq!(built.into_inner(), ALWAYS.len(), "each builds both ways");
}

/// A hook module with every kind of item the rule allows (#2161 §2: functions, constants, its own
/// structs, classes, interfaces, enums and aliases, an `extend` of its own type) and what the
/// source rewrites work on (an overload, a namespace, a generic arrow, a nested closure group, a
/// static method using `this`). No module of std holds all of them yet.
const RICH_ANY_RECORD: &str = r#"
const WEIGHTS = [1, 2, 3];

interface Named {
  name(): string;
}

namespace Space {
  export interface Pair {
    left: i64;
    right: i64;
  }
}

enum Kind {
  Small,
  Large,
}

struct Point {
  x: i64 = 1;
  y: i64 = 2;
}

type Spot = Point;

extend Point {
  sum(): i64 {
    return this.x + this.y;
  }
}

class Base implements Named {
  name(): string {
    return "base";
  }
  static tag(): string {
    return "base tag";
  }
  static label(): string {
    return this.tag();
  }
}

class Derived extends Base {
  override name(): string {
    return "derived";
  }
  static tag(): string {
    return "derived tag";
  }
}

function over(a: string): string;
function over(a: i64): string;
function over(a: any): string {
  return `${a}`;
}

const same = <T>(x: T): T => x;

function nested(): i64 {
  let seen = 0;
  function even(n: i64): bool {
    seen = seen + 1;
    return n == 0 || odd(n - 1);
  }
  function odd(n: i64): bool {
    seen = seen + 1;
    return n != 0 && even(n - 1);
  }
  return even(2) ? seen : 0;
}

type Tree = { kids: Tree[] };

interface Doubler {
  (x: i64): i64;
}


function touched(): string {
  const p: Spot = { x: 1, y: 2 };
  const named: Named[] = [new Base(), new Derived()];
  const pair: Space.Pair = { left: 1, right: 2 };
  const k = Kind.Large;
  const tree: Tree = { kids: [{ kids: [] }] };
  const twice: Doubler = (x: i64): i64 => x * 2;
  const local = <U>(x: U): U => x;
  let text = `${p.sum()} ${WEIGHTS[1]} ${same(pair.right)} ${k == Kind.Large} ${nested()} ${tree.kids.length} ${twice(2)} ${local(5)}`;
  for (const n of named) {
    text = text + " " + n.name();
  }
  return text + " " + Derived.label() + " " + over("s") + over(7);
}

export function anyToRecordAny(o: any): Record<string, any> {
  const r: Record<string, any> = {};
  r["touched"] = touched();
  for (const k of Object.keys(o)) {
    r[k] = o[k];
  }
  return r;
}

export function anyToRecord<V>(o: any): Record<string, V> {
  const r: Record<string, V> = {};
  const t: any = touched();
  r["touched"] = t as V;
  for (const k of Object.keys(o)) {
    r[k] = o[k] as V;
  }
  return r;
}
"#;

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (p, q) = (entry.path(), to.join(entry.file_name()));
        match p.is_dir() {
            true => copy_tree(&p, &q),
            false => {
                std::fs::copy(&p, &q).unwrap();
            }
        }
    }
}

#[test]
fn a_module_with_every_kind_of_item_collects_in_the_check_as_up_front() {
    let tmp = test_dir::TestDir::new();
    let std = tmp.path().join("std");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    // The rich module in place of the conversions, with the rest of std's module (its record
    // views): a hook module the program loads defines every hook its table entries name
    // (velt_sema `lazy_std/demanded.rs`, #3745).
    let path = std.join("lang/hooks/any_record.velt");
    let real = std::fs::read_to_string(&path).unwrap();
    let rest = real
        .find("/**\n * The value of the own key")
        .expect("any_record.velt's `anyEntry` and record views");
    // Its imports, those over several lines too.
    let (mut imports, mut inside) = (String::new(), false);
    for l in real.lines() {
        inside |= l.starts_with("import ");
        if inside {
            imports += &format!("{l}\n");
        }
        inside &= !l.ends_with(';');
    }
    // The program's conversion is a view (velt_vir `record_view.rs`, #4809), so the rich items are
    // reached from the view's source: the source holds what `touched` returns.
    let made = "export function recordViewNew(o: any): RecordViewSource {\n  return new RecordViewSource(o);\n}";
    let rich_made = "export function recordViewNew(o: any): RecordViewSource {\n  const rich: any = { touched: touched(), source: o };\n  return new RecordViewSource(rich);\n}";
    assert!(real.contains(made), "any_record.velt's `recordViewNew`");
    let module = format!(
        "{imports}{RICH_ANY_RECORD}\n{}",
        real[rest..].replace(made, rich_made)
    );
    std::fs::write(&path, module).unwrap();
    let main = tmp.path().join("main.velt");
    std::fs::write(
        &main,
        // A record of strings: a view of the object, whose source `recordViewNew` makes.
        "class Box {\n  size: string = \"1\";\n}\nfunction main() {\n  const a: any = new Box();\n  const r = a as Record<string, string>;\n  console.log(r[\"touched\"]);\n}\n",
    )
    .unwrap();
    let build = |eager: bool| {
        let mut c = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        c.arg("build")
            .arg(&main)
            .args(["--emit", "vir"])
            .env("VELT_STD", &std)
            .env("VELT_HOME", tmp.path().join("home"))
            .env("VELT_REGISTRY", tmp.path().join("home").join("registry"))
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_BUILD_STAMP", "off");
        if eager {
            c.env("VELT_EAGER_STD", "1");
        } else {
            c.env_remove("VELT_EAGER_STD");
        }
        let out = c.output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "eager: {eager}\n{err}");
        out.stdout
    };
    let (lazy, eager) = (build(false), build(true));
    // The rich module is what was built, and it took a demand to get there.
    let text = String::from_utf8_lossy(&lazy);
    assert!(text.contains("touched"), "{text}");
    assert!(text.contains("derived"), "{text}");
    // And it does what it says.
    let run = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("run")
        .arg(&main)
        .current_dir(tmp.path())
        .env("VELT_STD", &std)
        .env("VELT_HOME", tmp.path().join("home"))
        .env("VELT_REGISTRY", tmp.path().join("home").join("registry"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "3 2 2 true 3 1 4 5 base derived derived tag s7\n",
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    if lazy != eager {
        let (a, b) = (
            String::from_utf8_lossy(&lazy),
            String::from_utf8_lossy(&eager),
        );
        let found = a.lines().zip(b.lines()).find(|(x, y)| x != y);
        panic!("the VIR differs: {found:?}");
    }
}

/// Prints floats through a class field, a parameter, `+` and an array, none marked as a float by
/// syntax: the values below and 2,000 from random bit patterns (fixed seed).
const FLOATS: &str = r#"
class P {
  x: number = 0;
}
function show(x: number): void {
  const p = new P();
  p.x = x;
  console.log(`${p.x} ${String(x)} ${x + ""} ${[x]}`);
}
function main(): void {
  const xs: number[] = [
    0, -0, 1, -1, 0.1, 0.5, 1.5, 4.35, 0.000001, 1e-7, 1e21, 1e20, 123456789012345680000,
    9007199254740992, 1.7976931348623157e308, 5e-324, 2.2250738585072014e-308, 1e300, 0.3,
    NaN, Infinity, -Infinity,
  ];
  for (const x of xs) {
    show(x);
  }
  let s: u64 = 0x9e3779b97f4a7c15;
  for (let i = 0; i < 2000; i++) {
    s = s ^ (s << 13);
    s = s ^ (s >> 7);
    s = s ^ (s << 17);
    show(f64.fromBits(s));
  }
}
"#;

/// What Node prints for the first values of [`FLOATS`], one column of each line.
const NODE_FLOATS: &[&str] = &[
    "0",
    "0",
    "1",
    "-1",
    "0.1",
    "0.5",
    "1.5",
    "4.35",
    "0.000001",
    "1e-7",
    "1e+21",
    "100000000000000000000",
    "123456789012345680000",
    "9007199254740992",
    "1.7976931348623157e+308",
    "5e-324",
    "2.2250738585072014e-308",
    "1e+300",
    "0.3",
    "NaN",
    "Infinity",
    "-Infinity",
];

/// A std root and a compiler run over it, for the tests of a std without its on-demand modules.
/// Run in the test's directory `dir`: a program outside a package is built into `target/velt` of
/// the current directory, and tests run at once must not build one output (#2568).
fn velt_with_std(std: &Path, dir: &Path) -> std::process::Command {
    let mut c = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_REGISTRY", dir.join("home").join("registry"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_EAGER_STD");
    c
}

#[test]
fn a_missing_std_checks_as_it_did() {
    let tmp = test_dir::TestDir::new();
    let main = tmp.path().join("main.velt");
    std::fs::write(&main, "const n: number = 3;\nconsole.log(`x ${n}`);\n").unwrap();
    let out = velt_with_std(&tmp.path().join("nonexistent"), tmp.path())
        .arg("check")
        .arg(&main)
        .output()
        .unwrap();
    assert!(
        out.status.success() && out.stderr.is_empty() && out.stdout.is_empty(),
        "{out:?}"
    );
}

/// The claim that lets `number_text::may_hold_float` answer "no" for what it can prove: std's
/// float printing and the runtime's, which a program without the hook falls back to, print the
/// same text. A std root without the module also must report nothing (`Ctx::demand_std`).
#[test]
fn a_std_without_the_float_module_prints_the_same_through_the_runtime() {
    let tmp = test_dir::TestDir::new();
    let std = tmp.path().join("std");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    let main = tmp.path().join("main.velt");
    std::fs::write(&main, FLOATS).unwrap();
    let vir = |std: &Path| {
        let out = velt_with_std(std, tmp.path())
            .arg("build")
            .arg(&main)
            .args(["--emit", "vir"])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success() && err.is_empty(), "{err}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let run = |std: &Path| {
        let out = velt_with_std(std, tmp.path())
            .arg("run")
            .arg(&main)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success() && err.is_empty(), "{err}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let in_std = run(&std);
    assert!(vir(&std).contains("floatPush"), "std's printer is not used");
    std::fs::remove_file(std.join("lang/hooks/number_float.velt")).unwrap();
    assert!(!vir(&std).contains("floatPush"), "std's printer is used");
    let in_runtime = run(&std);
    assert_eq!(in_std.lines().count(), NODE_FLOATS.len() + 2000);
    for (line, node) in in_std.lines().zip(NODE_FLOATS) {
        let columns: Vec<&str> = line.split(' ').collect();
        assert_eq!(columns, [*node; 4], "{line}");
    }
    let found = in_std.lines().zip(in_runtime.lines());
    let found = found.enumerate().find(|(_, (a, b))| a != b);
    assert_eq!(found, None, "std's printer and the runtime's differ");
    assert_eq!(in_std.lines().count(), in_runtime.lines().count());
}

/// An on-demand module whose module-level `let` (checked as the module is added) calls a hook of
/// another on-demand module by role. The call is checked against the hook's stub, and the live
/// walk loads the hook's module and makes the initializer call the hook itself (#2882, velt_sema
/// `lazy_std/hook_stubs.rs`): the check succeeds, the program calls the hook, and its VIR is the
/// same as with std up front. Before #2882 the call demanded the module in the middle of the
/// first one's batch (#2856), which added the outer batch again until sema's stack overflowed;
/// `std_load.rs`'s unit tests keep that counting covered.
#[test]
fn a_module_demanded_while_another_is_added_checks_as_up_front() {
    let tmp = test_dir::TestDir::new();
    let std = tmp.path().join("std");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    let text = std.join("lang/hooks/number_text.velt");
    let src = std::fs::read_to_string(&text).unwrap();
    // The probe's `hookCall` needs the module to import it.
    let import = "import { hookCall, trunc } from \"velt/lang/intrinsics\";";
    assert!(src.contains(import), "number_text.velt's imports changed");
    std::fs::write(
        &text,
        format!("{src}\nlet probe: string = hookCall(\"float_text\", 1.5);\n"),
    )
    .unwrap();
    let main = tmp.path().join("main.velt");
    let program = "function main() {\n  const n: i64 = 7;\n  console.log(`n=${n}`);\n  \
                   const xs = [\"a\"];\n  const i: i64 = 0;\n  console.log(xs[i]);\n}\n";
    std::fs::write(&main, program).unwrap();
    let out = velt_with_std(&std, tmp.path())
        .arg("check")
        .arg(&main)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "velt check: {err}");
    let vir = |eager: bool| {
        let mut c = velt_with_std(&std, tmp.path());
        if eager {
            c.env("VELT_EAGER_STD", "1");
        }
        let out = c
            .arg("build")
            .arg(&main)
            .args(["--emit", "vir"])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "eager {eager}: {err}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let (on_demand, up_front) = (vir(false), vir(true));
    assert!(
        on_demand.contains("floatText"),
        "the probe's hook is not called"
    );
    assert!(
        on_demand == up_front,
        "std on demand and up front give another VIR"
    );
}

/// std code converting an `any` to an interface (`c as Iterable<any>`): lowering wraps the value
/// in the interface's adapter, whose methods are live with std on demand as with std up front
/// (#4216: `Iterable adapter.[Symbol.iterator] built by lowering but not live`).
#[test]
fn std_code_converting_an_any_to_an_interface_runs_on_demand_and_up_front() {
    let tmp = test_dir::TestDir::new();
    let std = tmp.path().join("std");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    let prelude = std.join("prelude/assert.velt");
    let mut src = std::fs::read_to_string(&prelude).unwrap();
    src.push_str(
        "\n/** Test only. */\nexport function itemsOfAny(c: any): any[] {\n  return Array.from(c as Iterable<any>);\n}\n",
    );
    std::fs::write(&prelude, src).unwrap();
    let main = tmp.path().join("main.velt");
    std::fs::write(
        &main,
        "const s: any = new Set([1, 2, 3]);\nconst items = itemsOfAny(s);\nconsole.log(items.length, items[2]);\n",
    )
    .unwrap();
    // On demand is without the variable: the loader only asks whether it is set (velt_loader
    // more.rs `demand_std_on`), so `VELT_EAGER_STD=0` would load std up front too.
    for eager in [false, true] {
        let mut c = velt_with_std(&std, tmp.path());
        match eager {
            true => c.env("VELT_EAGER_STD", "1"),
            false => c.env_remove("VELT_EAGER_STD"),
        };
        let out = c.arg("run").arg(&main).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "up front {eager}: {err}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "3 3\n",
            "up front {eager}"
        );
    }
}

/// A program whose own code converts nothing to a record, so sema leaves std's record view hooks
/// unchecked, but whose class with a record field std's JSON walk writes through `any`, and whose
/// array put into an `any` demands the table of views: lowering makes no record view type of the
/// field's record, up front as on demand, where std up front once made one and called the hooks'
/// unchecked stubs (#5000: `recordViewTrySetOne`'s passing mode differs from its table entry).
#[test]
fn unchecked_record_view_hooks_make_no_view_type_with_std_up_front() {
    let tmp = test_dir::TestDir::new();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let main = tmp.path().join("main.velt");
    let program = "class Names {\n  data: Record<string, number> = {};\n}\n\n\
                   const n = new Names();\nn.data[\"a\"] = 1;\n\
                   console.log(JSON.stringify(n, (k: string, v: any): any => v));\n\
                   const top: any = [\"x\"];\nconsole.log(JSON.stringify(top));\n";
    std::fs::write(&main, program).unwrap();
    let velt = |eager: bool, args: &[&str]| {
        let mut c = velt_with_std(&std, tmp.path());
        if eager {
            c.env("VELT_EAGER_STD", "1");
        }
        let out = c.args(args).arg(&main).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "eager {eager}, {args:?}: {err}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let vir = |eager: bool| velt(eager, &["build", "--emit", "vir"]);
    assert!(
        vir(false) == vir(true),
        "std on demand and up front give another VIR"
    );
    for eager in [false, true] {
        // Node's output.
        assert_eq!(
            velt(eager, &["run"]),
            "{\"data\":{\"a\":1}}\n[\"x\"]\n",
            "eager {eager}"
        );
    }
}
