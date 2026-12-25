//! Debug descriptions of source variables (vir.rs invariant 10), from real sources: debug builds
//! made for debugging (`BuildOptions::debug_vars`: `velt build`, `velt dev --exe`) describe each
//! function's params and named locals with their source types; builds that only run and release
//! builds describe nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use velt_vir::vir::{DebugKind, Program, Ty};
use veltc::driver::{self, BuildOptions, Session};

const SRC: &str = r#"class Point {
  x: number;
  y: number;
  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
}

enum Color {
  Red,
  Green = 5,
}

function area(w: number, h: number): number {
  const a = w * h;
  return a;
}

function main() {
  const name = "velt";
  const xs: number[] = [1, 2, 3];
  const p = new Point(1, 2);
  const maybe: Point | null = null;
  const c = Color.Green;
  const t: [string, boolean] = ["a", true];
  let count: i64 = 0;
  for (const x of xs) {
    count += 1;
  }
  const v: string | number = 1.5;
  let n = 0;
  while (n < 10) {
    n += 1;
  }
  console.log(name, xs.length, p.x, maybe == null, c, t[0], count, n, v, area(2, 3));
}
"#;

/// Types that contain themselves, names a user may write and sema's temporaries, closures.
const MORE: &str = r#"interface Item {
  name: string;
  children: Item[];
}

type Node = { value: number; next: Node | null };

function main() {
  const tree: Item = { name: "root", children: [] };
  const list: Node = { value: 1, next: null };
  const __mine = 3;
  const label: string | null = null;
  const shown = label ?? "none";
  const base = 10;
  const addBase = (x: number): number => x + base;
  const fns: ((x: number) => number)[] = [addBase];
  console.log(tree.name, list.value, __mine, shown, fns.length, addBase(1));
}
"#;

fn compile(release: bool) -> Program {
    compile_with(release, true)
}

fn compile_with(release: bool, debug_vars: bool) -> Program {
    compile_source(SRC, release, debug_vars)
}

fn compile_source(src: &str, release: bool, debug_vars: bool) -> Program {
    compile_opts(src, release, debug_vars, false)
}

fn compile_opts(src: &str, release: bool, debug_vars: bool, debug_std: bool) -> Program {
    let opts = BuildOptions {
        input: PathBuf::from("main.velt"),
        root_source: Some(src.to_string()),
        release,
        debug_vars,
        debug_std,
        // An object: whatever links it keeps the line information variables need (on Windows
        // an executable linked by `link.exe` has none).
        emit: veltc::cli::Emit::Obj,
        ..BuildOptions::default()
    };
    let mut sess = Session::new();
    driver::compile(&mut sess, &opts)
        .unwrap_or_else(|e| panic!("{e:?}\n{}", sess.render_diagnostics()))
}

/// The described variables of the function whose symbol ends with `name`: name → (debug
/// type name, declaration line, param).
fn vars(p: &Program, name: &str) -> BTreeMap<String, (String, u32, bool)> {
    let f = p
        .funcs
        .iter()
        .find(|f| f.symbol.ends_with(name))
        .unwrap_or_else(|| panic!("no function {name}"));
    vars_of(p, f)
}

fn vars_of(p: &Program, f: &velt_vir::vir::Function) -> BTreeMap<String, (String, u32, bool)> {
    f.locals
        .iter()
        .filter_map(|l| {
            let d = l.debug.as_ref()?;
            let ty = p.debug_ty(d.ty).name.clone();
            Some((l.name.clone()?, (ty, d.decl.line, d.param)))
        })
        .collect()
}

#[test]
fn debug_builds_describe_params_and_locals() {
    let p = compile(false);
    velt_vir::verify(&p).unwrap();
    let area = vars(&p, "4area");
    assert_eq!(area.keys().collect::<Vec<_>>(), ["a", "h", "w"], "{area:?}");
    assert_eq!(area["w"], ("number".into(), 15, true));
    assert!(!area["a"].2);
    let main = vars(&p, "4main");
    let ty = |n: &str| main[n].0.as_str();
    assert_eq!(ty("name"), "string");
    assert_eq!(ty("xs"), "number[]");
    assert_eq!(ty("p"), "Point");
    assert_eq!(ty("maybe"), "Point | null");
    assert_eq!(ty("c"), "Color");
    assert_eq!(ty("t"), "[string, boolean]");
    assert_eq!(ty("count"), "i64");
    assert_eq!(ty("x"), "number");
    assert_eq!(main["xs"].1, 22);
}

#[test]
fn debug_types_follow_the_layouts() {
    let p = compile(false);
    let by_name = |n: &str| {
        p.debug_types
            .iter()
            .find(|t| t.name == n)
            .unwrap_or_else(|| panic!("no debug type {n}"))
    };
    let DebugKind::Class { obj, fields } = &by_name("Point").kind else {
        panic!("Point is not a class")
    };
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["x", "y"]);
    let obj = p.agg(*obj);
    let offsets: Vec<u32> = fields
        .iter()
        .map(|f| obj.fields[f.index as usize].1)
        .collect();
    assert_eq!(offsets[1] - offsets[0], 8);
    let DebugKind::Enum { members } = &by_name("Color").kind else {
        panic!("Color is not an enum")
    };
    assert_eq!(members, &[("Red".into(), 0), ("Green".into(), 5)]);
    let DebugKind::Option { repr, inner } = &by_name("Point | null").kind else {
        panic!("not an option")
    };
    assert_eq!(
        (*repr, p.debug_ty(*inner).name.as_str()),
        (Ty::Ptr, "Point")
    );
    // A union's variants are its members, by their source names.
    let DebugKind::Tagged { variants, .. } = &by_name("string | number").kind else {
        panic!("not a tagged type")
    };
    let names: Vec<&str> = variants.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["string", "number"]);
    let DebugKind::Array { elem } = &by_name("number[]").kind else {
        panic!("not an array")
    };
    assert_eq!(p.debug_ty(*elem).kind, DebugKind::Scalar(Ty::F64));
    assert_eq!(by_name("string").kind, DebugKind::Str);
}

#[test]
fn block_variables_end_with_their_block() {
    // `x` (the `for … of` binding) ends with the loop body; `count`, declared in the function's
    // own block, and the params end with the function.
    let p = compile(false);
    let main = p
        .funcs
        .iter()
        .find(|f| f.symbol.ends_with("4main"))
        .unwrap();
    let end_of = |name: &str| {
        main.locals
            .iter()
            .find(|l| l.name.as_deref() == Some(name) && l.debug.is_some())
            .and_then(|l| l.debug.as_ref().unwrap().end)
    };
    let x = end_of("x").expect("x ends with the loop body");
    assert_eq!((x.line, x.col), (30, 4), "{x:?}");
    assert_eq!(end_of("count"), None);
    let area = p
        .funcs
        .iter()
        .find(|f| f.symbol.ends_with("4area"))
        .unwrap();
    assert!(area
        .locals
        .iter()
        .filter_map(|l| l.debug.as_ref())
        .all(|d| d.end.is_none()));
}

#[test]
fn a_narrowed_number_stays_described() {
    // `numrep` stores the counter `n` as an integer; the description moves with it.
    let p = compile(false);
    let main = p
        .funcs
        .iter()
        .find(|f| f.symbol.ends_with("4main"))
        .unwrap();
    let described: Vec<Ty> = main
        .locals
        .iter()
        .filter(|l| l.name.as_deref() == Some("n") && l.debug.is_some())
        .map(|l| l.ty)
        .collect();
    assert_eq!(described.len(), 1, "{described:?}");
    assert_ne!(
        described[0],
        Ty::F64,
        "n was not narrowed; the test needs another counter"
    );
    assert_eq!(vars(&p, "4main")["n"].0, "number");
}

/// Std's functions describe no variables unless the build asks; the program's all do, also a
/// function std calls and a generic function of std's over a class of the program.
#[test]
fn std_describes_its_variables_only_when_asked() {
    const CALLED: &str = r#"class Named {
  name: string = "n";
}

function main() {
  const xs = [new Named(), new Named()];
  xs.sort((left, right) => {
    const order = left.name.localeCompare(right.name);
    return order;
  });
  console.log(xs.length);
}
"#;
    let std = |f: &velt_vir::vir::Function| f.symbol.starts_with("_V3std");
    let described = |p: &Program, in_std: bool| {
        let funcs = p.funcs.iter().filter(|f| std(f) == in_std);
        funcs
            .flat_map(|f| &f.locals)
            .filter(|l| l.debug.is_some())
            .count()
    };
    let plain = compile_opts(CALLED, false, true, false);
    let all = compile_opts(CALLED, false, true, true);
    assert_eq!(described(&plain, true), 0);
    assert!(described(&all, true) > 100, "{}", described(&all, true));
    assert_eq!(described(&plain, false), described(&all, false));
    let callback = plain.funcs.iter().filter(|f| !std(f)).find(|f| {
        let mut names = f
            .locals
            .iter()
            .filter(|l| l.debug.is_some())
            .filter_map(|l| l.name.as_ref());
        names.any(|n| n == "order")
    });
    let vars = vars_of(
        &plain,
        callback.expect("the callback describes its variables"),
    );
    let at = |name: &str| vars[name].clone();
    assert_eq!(at("left"), ("Named".into(), 7, true));
    assert_eq!(at("right"), ("Named".into(), 7, true));
    assert_eq!(at("order"), ("number".into(), 8, false));
}

#[test]
fn builds_that_only_run_describe_nothing() {
    // `velt run`, `velt test`: variables in memory would slow them for nothing.
    let p = compile_with(false, false);
    assert!(p.debug_types.is_empty());
    assert!(p
        .funcs
        .iter()
        .all(|f| f.locals.iter().all(|l| l.debug.is_none())));
}

#[test]
fn release_builds_describe_nothing() {
    let p = compile(true);
    assert!(p.debug_types.is_empty());
    assert!(p
        .funcs
        .iter()
        .all(|f| f.locals.iter().all(|l| l.debug.is_none())));
}

#[test]
fn types_that_contain_themselves_are_named_once() {
    let p = compile_source(MORE, false, true);
    velt_vir::verify(&p).unwrap();
    let main = vars(&p, "4main");
    let ty = |n: &str| main[n].0.as_str();
    assert_eq!(ty("tree"), "{ name: string; children: { … }[] }");
    assert_eq!(ty("list"), "{ value: number; next: { … } | null }");
    assert_eq!(ty("fns"), "function[]");
}

#[test]
fn sema_temporaries_are_hidden_and_user_names_are_not() {
    let p = compile_source(MORE, false, true);
    let names: Vec<String> = p
        .funcs
        .iter()
        .flat_map(|f| f.locals.iter())
        .filter(|l| l.debug.is_some())
        .filter_map(|l| l.name.clone())
        .collect();
    assert!(names.iter().any(|n| n == "__mine"), "{names:?}");
    assert!(
        names
            .iter()
            .all(|n| n.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')),
        "{names:?}"
    );
}

#[test]
fn closure_captures_are_not_params() {
    let p = compile_source(MORE, false, true);
    let closure = p
        .funcs
        .iter()
        .find(|f| {
            f.symbol.contains("closure")
                && f.locals.iter().any(|l| l.name.as_deref() == Some("base"))
        })
        .expect("the closure");
    let vars = vars(&p, &closure.symbol);
    assert!(vars["x"].2, "{vars:?}");
    assert!(!vars["base"].2, "{vars:?}");
}

/// One in this many goldens is in [`in_sample`]'s sample.
const SAMPLE_ONE_IN: u64 = 16;

/// Goldens the sample keeps by name: the one a bug was found through (#1760), and one that reaches
/// the branch the sample would otherwise miss (a string enum's members, in `debug_kind`).
const ALWAYS_SAMPLED: &[&str] = &[
    "lang/closure_nested_assigns_capture.velt",
    "lang/array_join_enum.velt",
];

/// Whether the golden at `rel` (relative to `tests/golden`, with `/`) is in the sample: chosen by
/// a hash of its path, so a new golden moves no other in or out, and the same on every machine.
fn in_sample(rel: &str) -> bool {
    let hash = rel.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    hash % SAMPLE_ONE_IN == 0 || ALWAYS_SAMPLED.contains(&rel)
}

#[test]
fn the_sample_is_a_fixed_fraction_by_name() {
    assert!(in_sample("lang/array_join_enum.velt"));
    assert!(in_sample("lang/closure_nested_assigns_capture.velt"));
    let sampled = (0..16_000)
        .filter(|i| in_sample(&format!("lang/g{i}.velt")))
        .count();
    assert!((800..1200).contains(&sampled), "{sampled} of 16,000");
}

/// How many test functions share the goldens of [`every_golden_compiles_with_variables`]: with
/// `VELT_DEBUG_VARS=all` one function checked them all and took 2384 s, then reached the
/// nightly's 2700 s limit (.config/nextest.toml), beside the WebAssembly goldens (2026-12-18).
/// The test runner spreads the shards over its threads and the nightly's test jobs.
const DEBUG_VARS_SHARDS: usize = 6;

/// The goldens one shard may check with `VELT_DEBUG_VARS=all` (about 1080 each of 6 on
/// 2026-12-24). One function checked all 5263 in 2384 s in the nightly's test job, about 0.45 s
/// each; with two shards side by side in each of the nightly's two test jobs, a shard at this
/// budget takes about 1600 x 2 x 0.45 = 1440 s, under the 2700 s limit with room for the goldens
/// to get slower to compile.
const DEBUG_VARS_SHARD_BUDGET: usize = 1600;

/// Every golden program, sorted.
fn golden_programs(root: &Path) -> Vec<PathBuf> {
    let mut programs = vec![];
    for category in std::fs::read_dir(root).unwrap().flatten() {
        let Ok(entries) = std::fs::read_dir(category.path()) else {
            continue;
        };
        for e in entries.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if path.extension().is_some_and(|x| x == "velt") && !name.starts_with('_') {
                programs.push(path);
            }
        }
    }
    programs.sort();
    programs
}

/// The goldens of shard `shard`: every [`DEBUG_VARS_SHARDS`]-th one of the sorted list.
fn debug_vars_shard(programs: &[PathBuf], shard: usize) -> Vec<PathBuf> {
    (programs.iter().enumerate())
        .filter(|(i, _)| i % DEBUG_VARS_SHARDS == shard)
        .map(|(_, p)| p.clone())
        .collect()
}

macro_rules! debug_vars_shards {
    ($($name:ident = $shard:literal),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                every_golden_compiles_with_variables($shard);
            }
        )*
        /// Every shard has a test function.
        const DEBUG_VARS_SHARD_TESTS: &[usize] = &[$($shard),*];
    };
}

debug_vars_shards! {
    every_golden_compiles_with_variables_shard_0 = 0,
    every_golden_compiles_with_variables_shard_1 = 1,
    every_golden_compiles_with_variables_shard_2 = 2,
    every_golden_compiles_with_variables_shard_3 = 3,
    every_golden_compiles_with_variables_shard_4 = 4,
    every_golden_compiles_with_variables_shard_5 = 5,
}

/// The shards together check every golden exactly once, and none more than
/// [`DEBUG_VARS_SHARD_BUDGET`] with `VELT_DEBUG_VARS=all`: the goldens grow, and a shard past it
/// fails here, in the gate, before the nightly's shards time out.
#[test]
fn the_debug_vars_shards_cover_every_golden_within_budget() {
    assert_eq!(
        DEBUG_VARS_SHARD_TESTS,
        (0..DEBUG_VARS_SHARDS).collect::<Vec<_>>()
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let programs = golden_programs(&root);
    let shards: Vec<Vec<PathBuf>> = (0..DEBUG_VARS_SHARDS)
        .map(|s| debug_vars_shard(&programs, s))
        .collect();
    let mut sharded = shards.concat();
    sharded.sort();
    assert_eq!(sharded, programs, "the shards miss a golden or repeat one");
    let sizes: Vec<usize> = shards.iter().map(Vec::len).collect();
    let largest = sizes.iter().copied().max().unwrap_or(0);
    assert!(
        largest <= DEBUG_VARS_SHARD_BUDGET,
        "a shard of every_golden_compiles_with_variables checks {largest} goldens, over \
         DEBUG_VARS_SHARD_BUDGET ({DEBUG_VARS_SHARD_BUDGET}): raise DEBUG_VARS_SHARDS and add its \
         tests to `debug_vars_shards!` (shards: {sizes:?})"
    );
}

/// Golden programs that compile also compile with variables described, and their VIR verifies
/// (the golden suite builds with `velt run`, which describes none), shard `shard` of them. A
/// program's std code describes most kinds of type, so most programs ask nearly the same
/// question: this checks [`in_sample`]'s sample and the goldens a change touches (`VELT_GOLDEN`,
/// as for the goldens themselves), which together reach every branch of `lower/debug_vars.rs`
/// that any golden reaches. `VELT_DEBUG_VARS=all` checks all of them: the nightly gate sets it,
/// and `cargo xtask check` and the merge queue do when the code describing variables changes. No
/// constant spells out a place of the function that uses it, either (`velt_vir::plain_places`).
fn every_golden_compiles_with_variables(shard: usize) {
    let all = std::env::var("VELT_DEBUG_VARS").is_ok_and(|v| v == "all");
    let touched = std::env::var("VELT_GOLDEN").unwrap_or_default();
    let touched: Vec<&str> = touched
        .split(',')
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let programs = golden_programs(&root);
    assert!(programs.len() > 100, "found {} goldens", programs.len());
    let mut programs = debug_vars_shard(&programs, shard);
    programs.retain(|path| {
        let rel = path.strip_prefix(&root).unwrap_or(path);
        let rel = rel.to_string_lossy().replace('\\', "/");
        let name = format!("tests/golden/{rel}");
        all || in_sample(&rel) || touched.iter().any(|f| name.contains(f))
    });
    let next = std::sync::atomic::AtomicUsize::new(0);
    let looked_at = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(vec![]);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(path) = programs.get(i) else { break };
                let opts = BuildOptions {
                    input: path.clone(),
                    debug_vars: true,
                    debug_std: true,
                    emit: veltc::cli::Emit::Obj,
                    ..BuildOptions::default()
                };
                let mut sess = Session::new();
                let problem = match driver::compile(&mut sess, &opts) {
                    Ok(p) => {
                        looked_at.fetch_add(p.funcs.len(), std::sync::atomic::Ordering::Relaxed);
                        let plain = velt_vir::plain_places(&p);
                        let plain = (!plain.is_empty()).then(|| {
                            let plain = plain.join("; ");
                            format!("texts with a place that are no positions: {plain}")
                        });
                        let invalid = velt_vir::verify(&p).err().map(|e| e.join("; "));
                        invalid.or(plain)
                    }
                    Err(driver::BuildError::Ice(msg)) => Some(msg),
                    // Programs that don't compile (expected errors, packages) are not this test's.
                    Err(_) => None,
                };
                if let Some(problem) = problem {
                    failures
                        .lock()
                        .unwrap()
                        .push(format!("{}: {problem}", path.display()));
                }
            });
        }
    });
    eprintln!("{} functions", looked_at.into_inner());
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Blocks lowered outside `block`: a `catch` body and a `switch` case.
const HANDLERS: &str = r#"class Oops extends Error {}

function risky(n: number): number throws Oops {
  if (n > 1) {
    throw new Oops("big");
  }
  return n;
}

function main() {
  let total = 0;
  try {
    total = risky(2);
  } catch (e) {
    const inCatch = 7;
    total = inCatch;
  } finally {
    total += 1;
  }
  const k = 2;
  switch (k) {
    case 2:
      const two = k * 2;
      total += two;
      break;
    default:
      total += 0;
  }
  console.log(total);
}
"#;

#[test]
fn catch_bodies_and_switch_cases_end_their_variables() {
    let p = compile_source(HANDLERS, false, true);
    velt_vir::verify(&p).unwrap();
    let main = p
        .funcs
        .iter()
        .find(|f| f.symbol.ends_with("4main"))
        .unwrap();
    let end_of = |name: &str| {
        main.locals
            .iter()
            .find(|l| l.name.as_deref() == Some(name) && l.debug.is_some())
            .unwrap_or_else(|| panic!("no {name}"))
            .debug
            .as_ref()
            .unwrap()
            .end
    };
    let line = |text: &str| HANDLERS.lines().position(|l| l.contains(text)).unwrap() as u32 + 1;
    // `inCatch` ends with the `catch` body, before `finally`; `two` with its case, before the
    // `switch` ends.
    let in_catch = end_of("inCatch").expect("inCatch ends");
    assert_eq!(in_catch.line, line("} finally {"), "{in_catch:?}");
    let two = end_of("two").expect("two ends");
    assert!(two.line < line("console.log"), "{two:?}");
    assert_eq!(end_of("total"), None);
}

/// A block lowering leaves out of the code: the branch of a condition it knows when compiling
/// (std's `stdUsed` of a name nothing notes), which is where std has them. `never` is declared
/// in it, inside `root`'s block, which code follows, and so is `inCase`, in a `switch` there.
/// Integers throughout: the debug pipeline
/// cleans up only the functions whose `number`s it narrows (velt_opt `debug_passes`), and a
/// function it leaves alone, as most of std's are, keeps the variable no code uses.
const LEFT_OUT: &str = r#"import { stdUsed } from "velt/lang/intrinsics";

function pick(n: i64): i64 {
  let total: i64 = 0;
  if (n > 0) {
    const root = n + 1;
    if (stdUsed("debug-vars-left-out") && root > 2) {
      const never = root * 2;
      total += never;
      switch (never) {
        case 1: {
          const inCase = root * 5;
          total += inCase;
          break;
        }
        default: {
          total += 2;
          break;
        }
      }
    }
    if (root > 5) {
      total += root;
    }
    total += 1;
  }
  total += n;
  return total;
}

function main() {
  console.log(pick(3));
}
"#;

/// Where [`LEFT_OUT`] is compiled as: a file of std (the intrinsic is std's).
fn left_out_input() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std/__debug_vars_left_out.velt")
}

/// A session that compiles its root as std code, as a generator host's root is.
fn std_session() -> Session {
    let mut sess = Session::new();
    sess.generator_build = true;
    sess
}

/// A variable of a block left out of the code still ends with its block: lowering never meets
/// the block, and a variable without an end would be in scope to the function's end, across
/// the end of the block around it (#3184: `dwarfdump --verify` found the overlap on macOS).
#[test]
fn a_block_left_out_of_the_code_ends_its_variables() {
    let opts = BuildOptions {
        input: left_out_input(),
        root_source: Some(LEFT_OUT.to_string()),
        debug_vars: true,
        emit: veltc::cli::Emit::Obj,
        ..BuildOptions::default()
    };
    let mut sess = std_session();
    let p = driver::compile(&mut sess, &opts)
        .unwrap_or_else(|e| panic!("{e:?}\n{}", sess.render_diagnostics()));
    velt_vir::verify(&p).unwrap();
    let pick = p
        .funcs
        .iter()
        .find(|f| f.symbol.ends_with("4pick"))
        .unwrap();
    let end_of = |name: &str| {
        (pick.locals.iter())
            .find(|l| l.name.as_deref() == Some(name) && l.debug.is_some())
            .unwrap_or_else(|| panic!("no {name}"))
            .debug
            .as_ref()
            .unwrap()
            .end
    };
    let line = |text: &str| LEFT_OUT.lines().position(|l| l.contains(text)).unwrap() as u32 + 1;
    let never = end_of("never").expect("never ends");
    assert_eq!(never.line, line("total += 2;") + 4, "{never:?}");
    // A `switch` with a `break` in every case is a match in a loop: its case's variable ends
    // with the case's block.
    let in_case = end_of("inCase").expect("inCase ends");
    assert_eq!(in_case.line, line("total += inCase") + 2, "{in_case:?}");
    let root = end_of("root").expect("root ends");
    assert_eq!(root.line, line("total += 1") + 1, "{root:?}");
}

/// `llvm-dwarfdump` (`dwarfdump` on macOS), if installed.
fn dwarfdump() -> Option<&'static str> {
    ["llvm-dwarfdump", "dwarfdump"].into_iter().find(|tool| {
        std::process::Command::new(tool)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// The debug info of programs with blocks lowered outside `block` (`catch` bodies, `switch`
/// cases, JSX components) or left out of the code passes `dwarfdump --verify`: no lexical block
/// overlaps a sibling (regressions: a `catch` body's variables lasted to the function's end, and
/// so did those of a block left out).
#[test]
fn dwarf_of_handlers_and_cases_verifies() {
    let Some(tool) = dwarfdump() else {
        eprintln!("note: no llvm-dwarfdump; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut programs: Vec<(String, BuildOptions)> = vec![
        (
            "handlers".into(),
            BuildOptions {
                input: dir.path().join("handlers.velt"),
                root_source: Some(HANDLERS.to_string()),
                ..BuildOptions::default()
            },
        ),
        (
            "left_out".into(),
            BuildOptions {
                input: left_out_input(),
                root_source: Some(LEFT_OUT.to_string()),
                ..BuildOptions::default()
            },
        ),
    ];
    for golden in [
        "lang/field_default_generic_throws",
        "lang/field_default_generic_siblings",
        "std/jsx_async",
        "std/jsx_render",
    ] {
        let input = goldens.join(format!("{golden}.velt"));
        programs.push((
            golden.replace('/', "_"),
            BuildOptions {
                input,
                ..BuildOptions::default()
            },
        ));
    }
    for (name, opts) in programs {
        let object = dir.path().join(format!("{name}.o"));
        let opts = BuildOptions {
            output: Some(object.clone()),
            emit: veltc::cli::Emit::Obj,
            debug_vars: true,
            ..opts
        };
        // `left_out` is std code (its intrinsic is std's).
        let mut sess = match name.as_str() {
            "left_out" => std_session(),
            _ => Session::new(),
        };
        driver::build(&mut sess, &opts)
            .unwrap_or_else(|e| panic!("{name}: {e:?}\n{}", sess.render_diagnostics()));
        let out = std::process::Command::new(tool)
            .arg("--verify")
            .arg(&object)
            .output()
            .expect("dwarfdump");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{name}: {text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// `bench/compile/stress.sh`'s program: `n` classes with a subclass each, all used from one
/// `main` of `n` declarations in a row.
fn long_main(n: usize) -> String {
    let mut src = String::from(
        "function count<T>(xs: T[]): i64 {
  return xs.length as i64;
}
",
    );
    for i in 0..n {
        src += &format!(
            "class C{i} {{
  id: i64;
  constructor(id: i64) {{
    this.id = id;
  }}
               area(): i64 {{
    return this.id;
  }}
}}
             class S{i} extends C{i} {{
  constructor(id: i64) {{
    super(id);
  }}
               override area(): i64 {{
    return this.id + 1;
  }}
}}
"
        );
    }
    src += "function main() {
  let t = 0;
";
    for i in 0..n {
        src += &format!(
            "  const b{i}: C{i} = new S{i}({i});
  t += b{i}.area() + count([b{i}]);
"
        );
    }
    src + "  console.log(t);
}
"
}

/// The object of a debug build grows with the program: twice the declarations in one function
/// make an object about twice as large (regression: every variable's scope was cut into a range
/// per later statement, so the ranges and their relocations grew with the square, and the
/// nightly build of a `main` of 16000 declarations ran out of memory). Sizes, not times.
#[test]
fn debug_info_of_a_long_function_grows_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let size = |n: usize| {
        let object = dir.path().join(format!("long_main_{n}.o"));
        let opts = BuildOptions {
            input: dir.path().join(format!("long_main_{n}.velt")),
            root_source: Some(long_main(n)),
            output: Some(object.clone()),
            emit: veltc::cli::Emit::Obj,
            debug_vars: true,
            ..BuildOptions::default()
        };
        let mut sess = Session::new();
        driver::build(&mut sess, &opts).unwrap_or_else(|e| {
            panic!(
                "{n}: {e:?}
{}",
                sess.render_diagnostics()
            )
        });
        std::fs::metadata(&object).unwrap().len()
    };
    let (small, large) = (size(150), size(300));
    assert!(
        large < small * 5 / 2,
        "150 declarations: {small} bytes, 300: {large} bytes"
    );
}

/// A Windows executable that MSVC's `link.exe` links has no line information, so it describes
/// no variables either (regression: they named the files the driver had dropped, an ICE in
/// every debug `velt build` on such a machine). Here the bundled linker has no Windows kit.
#[test]
fn a_build_without_line_information_describes_no_variables() {
    let opts = BuildOptions {
        input: PathBuf::from("main.velt"),
        root_source: Some(SRC.to_string()),
        target: Some("x86_64-pc-windows-msvc".into()),
        debug_vars: true,
        ..BuildOptions::default()
    };
    if opts.has_line_info() {
        eprintln!("note: this machine links Windows programs with the bundled lld; skipping");
        return;
    }
    let mut sess = Session::new();
    let p = driver::compile(&mut sess, &opts)
        .unwrap_or_else(|e| panic!("{e:?}\n{}", sess.render_diagnostics()));
    velt_vir::verify(&p).unwrap();
    assert!(p.files.is_empty());
    assert!(p.debug_types.is_empty());
}
