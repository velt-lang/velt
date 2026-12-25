//! The warm path against the cold one (dev-warm-front-end.md step 3): a reload from the kept
//! check and the kept lowering (the splice, then the changed functions alone optimized, "E")
//! either refuses or gives exactly the program, and the diagnostics, of a cold build of the
//! edited sources. Hand-written edits for each way a reload once went wrong, and random body edits
//! of programs from the golden tests.

use std::path::Path;

use crate::dev::edits::{located, located_since, Snapshot};
use crate::driver::{self, BuildOptions, Session};

use super::compare::comparable;
use super::warm_harness::{mutate, Rng};

mod lazy_return;

/// A cold build kept, and the reloads of edits from it, each compared with a cold build.
struct Differential {
    dir: tempfile::TempDir,
    opts: BuildOptions,
    kept: Option<velt_sema::KeptCheck>,
    base: Snapshot,
    cold_files: velt_common::SourceMap,
    /// The kept lowering, the last version's optimized program and what its optimizer kept, as
    /// the dev loop carries them from one version to the next (`Carried`).
    lowering: Option<velt_vir::KeptLowering>,
    last: Option<(velt_vir::vir::Program, velt_opt::DebugKept)>,
    /// How many warm reloads were spliced into the kept lowering (the rest lowered whole).
    spliced: usize,
    /// Why the last warm reload lowered the program whole, if it did.
    whole: Option<String>,
    /// The running version's interfaces (`Carried::interfaces`).
    interfaces: Option<velt_sema::interface::Summary>,
    /// The running version's sources (`Carried::own`): a body edited back to the kept check's
    /// text is still lowered again (`edits::located_since`).
    last_own: Option<Snapshot>,
}

/// What one reload did.
#[derive(Debug)]
enum Reload {
    /// The warm program, which is the cold one.
    Warm,
    /// The cold front end, and why.
    Refused(String),
}

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(path, text).expect("written");
    }
}

/// The files of `dir` (not its subdirectories), by name, the root `main.velt` first.
fn sources(dir: &Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = (std::fs::read_dir(dir).expect("a directory"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().to_string();
            Some((name, std::fs::read_to_string(&p).ok()?))
        })
        .collect();
    files.sort_by_key(|(name, _)| (name != "main.velt", name.clone()));
    files
}

impl Differential {
    /// A cold build of `files` (relative path, text; the root `main.velt` first), kept; `None`
    /// when it fails, or keeps no check (a top-level `let` moved into `main` for a lock's callback
    /// starts the check over): every save of such a program is cold.
    fn start(files: &[(&str, &str)]) -> Option<Differential> {
        let dir = tempfile::tempdir().expect("a temporary directory");
        write(dir.path(), files);
        let opts = BuildOptions {
            input: dir.path().join("main.velt"),
            ..BuildOptions::default()
        };
        // A check in which a generator ran is not kept: the next build uses its code from the
        // cache.
        let cold_build = || {
            let mut sess = Session::new();
            sess.keep_check = true;
            sess.keep_lowering = true;
            sess.interfaces = Some(Default::default());
            sess.counted_seed = Some(velt_vir::CountedSeed::default());
            let built = driver::compile_for_jit(&mut sess, &opts).ok();
            (sess, built)
        };
        let (mut sess, built) = cold_build();
        let mut built = built?;
        if sess.kept.is_none() {
            let again = cold_build();
            (sess, built) = (again.0, again.1?);
        }
        let Some(kept) = sess.kept.take() else {
            eprintln!("no check kept: {}", files[0].1.lines().next().unwrap_or(""));
            return None;
        };
        let last = sess.debug_kept.take().map(|k| (built, k));
        Some(Differential {
            base: Snapshot::of_build(&sess, &opts.input),
            cold_files: driver::copy_files(&sess.sm),
            dir,
            opts,
            kept: Some(kept),
            lowering: sess.kept_lowering.take(),
            last,
            spliced: 0,
            whole: None,
            interfaces: sess.interfaces.take(),
            last_own: None,
        })
    }

    /// The sources as `files` now (the others as they were): the warm reload from the kept
    /// check, compared with a cold build. A warm program must be the cold one, with nothing to
    /// report; a reload may refuse, but never by an internal error.
    fn reload(&mut self, files: &[(&str, &str)]) -> Reload {
        write(self.dir.path(), files);
        let mut warm = Session::new();
        warm.kept = self.kept.take();
        warm.kept_lowering = self.lowering.take();
        if let Some((program, kept)) = self.last.take() {
            warm.dev_program = Some(program);
            warm.debug_kept = Some(kept);
        }
        warm.interfaces = Some(Default::default());
        warm.running = self.interfaces.clone();
        warm.counted_seed = Some(velt_vir::CountedSeed::default());
        let (base, input) = (self.base.clone(), self.opts.input.clone());
        let last_own = self.last_own.clone();
        let edited = move |s: &Session| {
            located_since(&base, last_own.as_ref(), &Snapshot::of_build(s, &input))
        };
        let out = driver::compile_for_jit_warm(&mut warm, &self.opts, &self.cold_files, edited);
        let out = out.unwrap_or_else(|e| panic!("{e:?}"));
        let why = warm.warm_refused.take().unwrap_or_default();
        assert!(
            !why.contains("the warm front end failed"),
            "{files:?}: {why}"
        );
        self.kept = warm.kept.take();
        assert!(
            self.kept.is_some(),
            "the kept check stays for the next reload"
        );
        let Some(program) = out else {
            // The dev loop builds this version cold and keeps a new check and lowering; a version
            // that fails to build keeps the running one's.
            let now = sources(self.dir.path());
            let now: Vec<(&str, &str)> = (now.iter())
                .map(|(p, t)| (p.as_str(), t.as_str()))
                .collect();
            if let Some(next) = Differential::start(&now) {
                *self = next;
            }
            return Reload::Refused(why);
        };
        let whole = warm.splice_refused.take();
        self.spliced += usize::from(whole.is_none());
        self.whole = whole;
        // What the next version starts from, as `swap::reload_with` carries it.
        self.lowering = warm.kept_lowering.take();
        self.interfaces = warm.interfaces.take();
        self.last = warm.debug_kept.take().map(|k| (program.clone(), k));
        self.last_own = Some(Snapshot::of_build(&warm, &self.opts.input));
        let mut cold = Session::new();
        // As the dev loop builds it: a lowering that is kept makes one pass less (`passes.rs`).
        cold.keep_lowering = true;
        cold.counted_seed = Some(velt_vir::CountedSeed::default());
        let built = driver::compile_for_jit(&mut cold, &self.opts);
        let diags = cold.render_diagnostics();
        let built = built.unwrap_or_else(|e| panic!("warm, but cold fails: {e:?}\n{diags}"));
        let warm_diags = warm.render_diagnostics();
        assert_eq!(
            warm_diags, diags,
            "{files:?}: the warm diagnostics, then the cold ones"
        );
        let whole = (std::env::var_os("VELT_SPLICE_DUMP").is_some())
            .then(|| (program.to_string(), built.to_string()));
        let (warm, cold) = (comparable(program), comparable(built));
        if warm != cold {
            if let Some(dir) = std::env::var_os("VELT_SPLICE_DUMP") {
                let dir = std::path::PathBuf::from(dir);
                if let Some((w, c)) = &whole {
                    std::fs::write(dir.join("warm.whole.vir"), w).expect("written");
                    std::fs::write(dir.join("cold.whole.vir"), c).expect("written");
                }
                std::fs::write(dir.join("warm.vir"), &warm).expect("written");
                std::fs::write(dir.join("cold.vir"), &cold).expect("written");
            }
            let first = (warm.lines().zip(cold.lines())).find(|(w, c)| w != c);
            panic!("{files:?}: the warm program is not the cold one: {first:?}");
        }
        Reload::Warm
    }
}

/// `before` built cold, then each edit of `main.velt` (a whole new text) reloaded from it.
fn reloads(before: &str, edits: &[String]) -> Vec<Reload> {
    let mut d = Differential::start(&[("main.velt", before)]).expect("the program builds");
    (edits.iter())
        .map(|e| d.reload(&[("main.velt", e.as_str())]))
        .collect()
}

/// `before` edited by replacing `from` with `to`, reloaded, then the edit undone.
fn edit(before: &str, from: &str, to: &str) -> Vec<Reload> {
    assert!(before.contains(from), "{from}");
    reloads(before, &[before.replacen(from, to, 1), before.to_string()])
}

/// The first reload of `out` refused, for a reason that says `why`.
fn refused(out: &[Reload], why: &str) {
    assert!(
        matches!(&out[0], Reload::Refused(r) if r.contains(why)),
        "{out:?}, not `{why}`"
    );
}

/// The edits of [`a_body_edit_reaching_std_code_first_refuses`]: each edited function is the
/// last definition of its file (`main` first), so the edit moves nothing, and the first in the
/// program to reach that std code.
const FIRST_STD_USES: &[(&str, &str, &str)] = &[
    (
        "function main() { console.log(count([\"a\", \"bb\"])); }
function count(words: string[]): number {
  let n = 0;
  for (const w of words) n += w.length;
  return n;
}
",
        "n += w.length",
        "n += Math.max(w.length, 1)",
    ),
    (
        "function main() { console.log(size()); }
function size(): number { return 1; }
",
        "return 1;",
        "const m = new Map<string, number>(); m.set(\"a\", 2); return m.size;",
    ),
    (
        "function main() { console.log(shout(\"a\")); }
function shout(s: string): string { return s + \"!\"; }
",
        "return s + \"!\";",
        "return s.toUpperCase() + \"!\";",
    ),
    (
        "function main() { console.log(f([3, 1, 2])); }
function f(xs: number[]): number { return xs.length; }
",
        "return xs.length;",
        "return xs.slice().sort((a, b) => a - b)[0];",
    ),
    (
        "async function main() { console.log(await later()); }
function later(): Promise<number> {
  let c = 0;
  return new Promise<number>((resolve) => { resolve(c); });
}
",
        "{ resolve(c); }",
        "{ setTimeout(() => { c += 1; resolve(c); }, 1); }",
    ),
    (
        "async function main() {
  const out: number[] = [];
  await Promise.all([1, 2].map(async (x) => { out.push(x); }));
  console.log(out.length);
}
",
        "{ out.push(x); }",
        "{ await null; out.push(x * 2); }",
    ),
];

/// A body that first reaches a std function: its code was never checked or made live, so the
/// reload refuses (it once failed in lowering, killing `velt dev`).
#[test]
fn a_body_edit_reaching_std_code_first_refuses() {
    for (src, from, to) in FIRST_STD_USES {
        refused(&edit(src, from, to), "std");
    }
}

/// Which array literals an `any` writes later is told from the module's text, by where they are
/// in it: found again when an edit moves them, and an edit that changes it for a literal
/// elsewhere refuses, as the body with that literal was checked before.
#[test]
fn arrays_written_through_any_are_found_again() {
    let moved = "function main() { console.log(\"a\"); const d: any = [1]; d.push(\"x\"); console.log(d); }\n";
    let out = edit(moved, "\"a\"", "\"abc\"");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    let elsewhere = "function make(): any { const d: any = [1]; return d; }
const first: any = [make()];
function main() { const d: any = make(); first.push(1); console.log(d.length); }
";
    refused(
        &edit(
            elsewhere,
            "console.log(d.length)",
            "d.push(\"x\"); console.log(d)",
        ),
        "written through `any`",
    );
}

/// A function, class or enum declared in a function is a definition of its own, which the check of
/// the edited body uses as it is: an edit that changes one, or moves it, refuses (it once swapped
/// nothing, and the old code went on), and one after a type reloads.
#[test]
fn an_edit_of_a_declaration_in_a_function_refuses() {
    for (types, from, to) in [
        (
            "function f(): number { return 1; } const n = f();",
            "return 1",
            "return 2",
        ),
        ("class W { i = 1; } const n = new W().i;", "i = 1", "i = 2"),
        (
            "const W = class { i = 1; }; const n = new W().i;",
            "i = 1",
            "i = 2",
        ),
        (
            "enum E { A = 1, B } const n = E.B as number;",
            "A = 1",
            "A = 4",
        ),
        (
            "console.log(\"a\"); class W { i = 1; } const n = new W().i;",
            "\"a\"",
            "\"ab\"",
        ),
    ] {
        let src = format!("function main() {{ {types} console.log(n, \"end\"); }}\n");
        refused(&edit(&src, from, to), "a declaration in the body of `main`");
        // (Checked again with `main`, `f` has another interface: refused too.)
        if !types.starts_with("function") {
            let out = edit(&src, "\"end\"", "\"END\"");
            assert!(matches!(out[0], Reload::Warm), "{src}: {out:?}");
        }
    }
}

/// Where a closure was made is known only once it is made: the splice forgets it for the edited
/// functions, whose closures are asked about before that (keep_pretest.rs).
#[test]
fn a_closure_stored_in_a_read_callback_is_kept_as_in_a_cold_build() {
    let src = golden("rwlock_read_borrowed_closure_stores_closure");
    let out = edit(&src, "round < 3;", "round < 4;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// A setter beside its getter, and an instance method beside a static one of the same name:
/// the edited one is checked again, not the first of that name.
#[test]
fn an_edited_setter_or_same_named_method_reloads_its_own_body() {
    // `main` first: the edited members are the last definitions, whose length may change.
    let setter = "function main() { const t = new T(); t.v = 5; console.log(t.v); }
class T {
  _v: number = 0;
  get v(): number { return this._v; }
  set v(x: number) { this._v = x; }
}
";
    let out = edit(setter, "this._v = x;", "this._v = x * 100;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    let getter = edit(setter, "return this._v;", "return this._v + 1;");
    // The getter is followed by the setter, which the longer edit moves.
    assert!(
        matches!(&getter[0], Reload::Refused(why) if why.contains("moves")),
        "{getter:?}"
    );
    let methods = "function main() { console.log(K.make(), new K().make()); }
class K {
  static make(): number { return 1; }
  make(): number { return 2; }
}
";
    let out = edit(methods, "return 2;", "return 200;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    let out = edit(methods, "return 1;", "return 7;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

fn golden(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    std::fs::read_to_string(root.join(format!("{name}.velt"))).expect("a golden program")
}

/// Two functions edited in one reload: their first checks are undone together, so that neither
/// undoes what a third body's check added (once a closure lost a copy no edit touched).
#[test]
fn two_bodies_edited_at_once_leave_the_others_alone() {
    let src = golden("promise_resolve_stored");
    let both = (src.replacen(
        "setTimeout(() => done(), 0)",
        "setTimeout(() => done(), 1)",
        1,
    ))
    .replacen("\"finished\"", "\"finisheZ\"", 1);
    assert_ne!(both, src);
    let out = reloads(&src, &[both, src.clone()]);
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// An edit that changes a body's length moves what follows it in the file, whose kept code
/// holds the old positions: refused. The last definition of a file moves nothing.
#[test]
fn a_length_changing_edit_refuses_unless_nothing_follows() {
    let src = "function a(): string {
  return \"x\";
}
function b(xs: number[]): number {
  if (xs.length > 10) throw new Error(\"big\");
  return xs[3] * 2;
}
function main() {
  console.log(a());
  try { console.log(b([1, 2, 3, 4])); } catch (e) { console.log(String(e)); }
}
";
    refused(
        &edit(
            src,
            "return \"x\";",
            "const pad = 1;\n  return \"x\" + pad;",
        ),
        "moves",
    );
    // Even on its line: the next function's column moves.
    let callback = "const handlers: Array<(n: number) => number> = [];
function register(): void { handlers.push((n) => n + 1); } function f(): number { return 1; }
function main() { register(); console.log(handlers[0](1), f()); }
";
    let out = edit(
        callback,
        "handlers.push((n) => n + 1);",
        "let k = 5; handlers.push((n) => n + k); k = 6;",
    );
    refused(&out, "moves");
    let last = "function main() { console.log(twice(2)); }
function twice(n: number): number { return n * 2; }
";
    let out = edit(last, "return n * 2;", "const k = 2;\n  return n * k + 0;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// What the source scans find of the whole program follows the edit: a generator's `throw`
/// called for the first time compiles its `catch`.
#[test]
fn an_edit_changing_what_the_source_scans_find_refuses() {
    let src = "function main() { console.log(drive()); }
function* gen(): Generator<number> {
  try { yield 1; yield 2; } catch (e) { console.log(\"caught\"); }
}
function drive(): number {
  const g = gen();
  const r = g.next();
  return r.done ? 0 : r.value;
}
";
    let out = edit(
        src,
        "const r = g.next();",
        "g.next(); const r = g.throw(new Error(\"x\"));",
    );
    refused(&out, "scans");
}

/// The edited body's warnings are the reload's: it refuses, and the cold front end reports them.
#[test]
fn an_edit_with_a_warning_refuses() {
    let src = "function main() { console.log(f()); }
function f(x?: number): number {
  return x ?? 0;
}
";
    let out = edit(
        src,
        "return x ?? 0;",
        "if (x === null) return 1; return x ?? 0;",
    );
    refused(&out, "always false");
}

/// What a function throws is read by its callers' checks (a `catch` nothing reaches is left
/// out): an edit that changes it refuses. The edited function is the last definition, so that
/// nothing moves.
#[test]
fn an_edit_changing_what_a_function_throws_refuses() {
    let src = "function main() {
  try { console.log(risky(1)); } catch (e) {
    if (e instanceof MyErr) console.log(\"my\", e.code); else console.log(\"other\");
  }
}
class MyErr extends Error { code: number = 3; }
function risky(n: number): number { if (n > 0) throw new MyErr(\"boom\"); return n; }
";
    let from = "if (n > 0) throw new MyErr(\"boom\"); return n;";
    let to = format!("{:<1$}", "return n;", from.len());
    refused(&edit(src, from, &to), "throws");
    let to = format!(
        "{:<1$}",
        "if (n > 0) throw new Error(\"boom\"); return n;",
        from.len()
    );
    refused(&edit(src, from, &to), "throws");
}

/// Random body edits of programs from the golden tests, each reloaded from the first version's
/// kept check and compared with a cold build of it (`Differential::reload`), then undone.
#[test]
fn random_body_edits_reload_warm_to_the_cold_program() {
    let programs = [
        "promise_resolve_stored",
        "opt_number_arrays_doubles",
        "switch_nullable_case",
        "generator_methods",
        "instanceof_downcast",
        "narrow_typeof_printable",
        "callback_union_two_error_slots",
        "shared_fn_call",
        "generator_default_value",
    ];
    let (mut warm, mut refused, mut spliced) = (0, 0, 0);
    for (k, name) in programs.iter().enumerate() {
        let src = golden(name);
        let Some(mut d) = Differential::start(&[("main.velt", &src)]) else {
            continue;
        };
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ ((k as u64 + 1) * 0x1234_5678));
        let mut now = src.clone();
        for _ in 0..4 {
            let Some(next) = mutate(&now, &mut rng) else {
                continue;
            };
            now = next;
            match d.reload(&[("main.velt", &now)]) {
                Reload::Warm => warm += 1,
                Reload::Refused(_) => refused += 1,
            }
        }
        // Undone: warm, or refused where a refused edit on the way left a new kept check.
        d.reload(&[("main.velt", &src)]);
        spliced += d.spliced;
    }
    // The comparison means something only if some reloads were warm, and spliced.
    assert!(warm > 0, "{warm} warm, {refused} refused");
    assert!(spliced > 0, "{warm} warm, none spliced");
}

/// [`random_body_edits_reload_warm_to_the_cold_program`] over the `lang` goldens: every one whose
/// place in the sorted list is `VELT_WARM_SHARD` (`<k>/<n>`, all without it), `VELT_WARM_EDITS`
/// edits each (6). Prints how many reloads were warm and spliced. About 3 s an edit on one core.
/// `VELT_WARM_GUARD=off` leaves out the interface summaries, which send a warm check that is wrong
/// about the whole program to the cold one: what the check itself misses shows then.
#[test]
#[ignore = "long: the nightly runs a shard of it"]
fn random_body_edits_of_the_goldens_reload_warm_to_the_cold_program() {
    let var = |name: &str| std::env::var(name).ok();
    let shard = var("VELT_WARM_SHARD").and_then(|s| {
        let (k, n) = s.split_once('/')?;
        Some((k.parse::<usize>().ok()?, n.parse::<usize>().ok()?))
    });
    let (k, n) = shard.unwrap_or((0, 1));
    let guard = var("VELT_WARM_GUARD").is_none_or(|v| v != "off");
    let edits: usize = (var("VELT_WARM_EDITS").and_then(|e| e.parse().ok())).unwrap_or(6);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let mut names: Vec<_> = (std::fs::read_dir(dir).expect("the goldens"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "velt") && p.with_extension("out").exists())
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    let (mut warm, mut spliced, mut refused, mut bad) = (0, 0, 0, vec![]);
    for (at, name) in names.iter().enumerate().filter(|(i, _)| i % n == k) {
        let run = std::panic::AssertUnwindSafe(|| {
            let src = golden(name);
            let mut d = Differential::start(&[("main.velt", &src)])?;
            let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ ((at as u64 + 1) * 0x1234_5678));
            let (mut now, mut done) = (src.clone(), (0, 0));
            for _ in 0..edits {
                let Some(next) = mutate(&now, &mut rng) else {
                    continue;
                };
                now = next;
                d.interfaces = d.interfaces.take().filter(|_| guard);
                match d.reload(&[("main.velt", &now)]) {
                    Reload::Warm => done.0 += 1,
                    Reload::Refused(_) => done.1 += 1,
                }
            }
            Some((done, d.spliced))
        });
        match std::panic::catch_unwind(run) {
            Ok(Some(((w, r), s))) => {
                (warm, refused, spliced) = (warm + w, refused + r, spliced + s)
            }
            Ok(None) => {}
            Err(_) => bad.push(name.clone()),
        }
    }
    println!("{warm} warm reloads ({spliced} spliced), {refused} refused; wrong: {bad:?}");
    assert!(bad.is_empty(), "{bad:?}");
}

/// A generator with an `any` default used as a value goes through a wrapper made by the reading
/// body's check (`gen_value.rs`): an edit of that body makes the wrapper again, with the copy of
/// its argument's coercion (once the kept wrapper was reused without it).
#[test]
fn an_edit_of_a_body_reading_a_generator_value_remakes_its_wrapper() {
    let src = "function* gen(x: any = \"g\"): Generator<string> {
  yield `${x}`;
}
function main(): void {
  const gv = gen;
  console.log(gv(undefined).next().value, \"a\");
}
";
    let out = edit(src, "\"a\"", "\"b\"");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// `VELT_DEV_WARM=off` (`Carried::warm`) keeps every save on the cold front end, also under `-v`,
/// which keeps a check to measure it.
#[test]
fn warm_off_reloads_cold_though_a_check_is_kept() {
    let src = "function main() { console.log(twice(2)); }
function twice(n: number): number { return n * 2; }
";
    for warm in [true, false] {
        let dir = tempfile::tempdir().expect("a temporary directory");
        write(dir.path(), &[("main.velt", src)]);
        let opts = BuildOptions {
            input: dir.path().join("main.velt"),
            ..BuildOptions::default()
        };
        let mut sess = Session::new();
        sess.keep_check = true;
        sess.counted_seed = Some(velt_vir::CountedSeed::default());
        let first = driver::compile_for_jit(&mut sess, &opts).unwrap_or_else(|e| panic!("{e:?}"));
        let mut session =
            velt_codegen_cl::DevSession::new(&crate::dev::process_statics::symbol_table());
        session.load(&first).expect("load");
        let own = Snapshot::of_build(&sess, &opts.input);
        let mut carried = super::Carried {
            seed: sess.counted_seed.take(),
            own: Some(own.clone()),
            interfaces: None,
            kept: sess.kept.take(),
            kept_own: Some(own),
            kept_files: Some(driver::copy_files(&sess.sm)),
            warm,
            warm_reloads: 0,
            kept_lowering: None,
            dev_program: None,
        };
        assert!(carried.kept.is_some(), "a dev build keeps its check");
        write(dir.path(), &[("main.velt", &src.replace("n * 2", "n * 3"))]);
        let flags = super::Report {
            verbose: true,
            details: false,
        };
        let reloaded = super::reload_with(&mut session, &opts, flags, &mut carried, |_| Ok(()));
        assert!(
            !matches!(
                reloaded,
                crate::dev::handover::reload::Reloaded::Failed { .. }
            ),
            "{reloaded:?}"
        );
        assert_eq!(carried.warm_reloads, usize::from(warm), "warm: {warm}");
        assert!(carried.kept.is_some(), "a check is kept for the next save");
    }
}

/// A warning in code the edit leaves alone is reported on a warm reload too, as on every cold
/// one (`velt dev` prints each reload's diagnostics): the reload gives the kept check's warnings.
#[test]
fn a_warm_reload_reports_the_warnings_of_the_untouched_code() {
    let src = "function main() { console.log(f(), g()); }
function f(x?: number): number {
  if (x === null) return 1;
  return x ?? 0;
}
function g(): number { return 2; }
";
    let out = edit(src, "return 2;", "return 3 + 4;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    // The comparison (`Differential::reload`) checks the warm diagnostics against the cold ones;
    // here, also that there is one.
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let edited = src.replace("return 2;", "return 5;");
    write(d.dir.path(), &[("main.velt", &edited)]);
    let mut warm = Session::new();
    warm.kept = d.kept.take();
    warm.counted_seed = Some(velt_vir::CountedSeed::default());
    let (base, input) = (d.base.clone(), d.opts.input.clone());
    let located_now = move |s: &Session| located(&base, &Snapshot::of_build(s, &input));
    let out = driver::compile_for_jit_warm(&mut warm, &d.opts, &d.cold_files, located_now);
    assert!(matches!(out, Ok(Some(_))), "{:?}", warm.warm_refused);
    let said = warm.render_diagnostics();
    assert!(said.contains("is always false"), "{said}");
}

/// What lowering memoized of an edited function and read where it lowered callers in other
/// files: whether it runs user code (`quiet.rs`), and its state's layout when it is async. An
/// edit that changes either lowers the program whole: the callers kept would read the old.
#[test]
fn an_edit_changing_what_callers_were_lowered_with_lowers_whole() {
    let main = "import { first, work } from \"./util\";
function main() {
  const xs = [1, 2];
  console.log(first(xs));
  work().then((n) => console.log(n));
}
";
    // Each edited function is the last of its file: the edit's length moves nothing.
    let quiet = "export async function work(): Promise<number> {
  const a = 1;
  await Promise.resolve(0);
  return a;
}
export function first(xs: number[]): number { return xs[0]; }
";
    let state = "export function first(xs: number[]): number { return xs[0]; }
export async function work(): Promise<number> {
  const a = 1;
  await Promise.resolve(0);
  return a;
}
";
    let cases = [
        (
            quiet,
            "return xs[0];",
            "console.log(\"read\"); return xs[0];",
            "runs user code",
        ),
        (
            state,
            "  const a = 1;\n  await Promise.resolve(0);\n  return a;",
            "  const a = 1;\n  const b = [a];\n  await Promise.resolve(0);\n  return a + b[0];",
            "state of async",
        ),
    ];
    for (util, from, to, why) in cases {
        let mut d = Differential::start(&[("main.velt", main), ("util.velt", util)])
            .expect("the program builds");
        assert!(util.contains(from), "{from}");
        let out = d.reload(&[("util.velt", &util.replacen(from, to, 1))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        let whole = d.whole.clone().unwrap_or_default();
        assert!(whole.contains(why), "lowered whole for `{why}`? {whole:?}");
        assert!(matches!(d.reload(&[("util.velt", util)]), Reload::Warm));
    }
}

/// What an edited callee stores is read where callers in other files were lowered: the base of
/// `rows[0][idx(0)]` is held across the index's call when that call may replace it (#1527). A
/// callee that already ran user code (`note()`) and now stores lowers the program whole, and the
/// program is the cold build's (once the kept caller read without the hold).
#[test]
fn an_edit_changing_what_a_callee_stores_lowers_whole() {
    let cases = [
        (
            "import { rows, always, idx } from \"./util\";
function tick(i: number): void {
  rows[0] = [\"a\", \"b\"];
  console.log(\"tick\", i, rows[0][idx(0)]);
}
function main() { console.log(rows[1][always(0)]); tick(0); }
",
            "export const rows: string[][] = [[\"a\", \"b\"], [\"c\", \"d\"]];
export let count = 0;
export function always(i: number): number {
  rows[1] = [\"X\", \"Y\"];
  return i;
}
export function note(): void { count += 1; }
export function idx(i: number): number { note(); return i + 0; }
",
            "note(); return i + 0;",
            "note(); rows[0] = [\"L0\", \"L1\"]; return i;",
        ),
        (
            "import { cur, pick } from \"./util\";
function main() { console.log(cur[pick()]); }
",
            "export let cur: number[] = [1, 2, 3];
export let count = 0;
export function note(): void { count += 1; }
export function pick(): number { note(); return 0; }
",
            "note(); return 0;",
            "note(); cur = [4, 5, 6]; return 0;",
        ),
        (
            "import { box, peek } from \"./util\";
function main() { console.log(box.xs[peek()]); }
",
            "export class Box { xs: number[] = [1, 2]; }
export const box = new Box();
export let count = 0;
export function note(): void { count += 1; }
export function peek(): number { note(); return 0; }
",
            "note(); return 0;",
            "note(); box.xs = [4, 5]; return 0;",
        ),
    ];
    let mut reasons = vec![];
    for (main, util, from, to) in cases {
        let mut d = Differential::start(&[("main.velt", main), ("util.velt", util)])
            .expect("the program builds");
        assert!(util.contains(from), "{from}");
        // Compared with the cold build (`Differential::reload`): warm, spliced or lowered whole.
        // Without the summary, which says that the program's declarations changed (a field is
        // assigned now) and leaves the save to the cold front end: this is about the lowering.
        d.interfaces = None;
        let out = d.reload(&[("util.velt", &util.replacen(from, to, 1))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        reasons.push(d.whole.clone().unwrap_or_default());
        d.interfaces = None;
        assert!(matches!(d.reload(&[("util.velt", util)]), Reload::Warm));
    }
    // The array element's case: what `idx` stores is all that changes for lowering.
    assert!(reasons[0].contains("stores"), "{reasons:?}");
}

/// A closure that captures something more gets another environment: the splice lowers the
/// program whole (once it lowered the closure against the old environment, an internal error).
#[test]
fn an_edit_changing_a_closures_captures_lowers_whole() {
    let src = "function main() { console.log(run()); }
function run(): number {
  const a = 1;
  const b = [2, 3];
  const f = () => a;
  return f() + [5].map((x) => x + a)[0];
}
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let out = d.reload(&[("main.velt", &src.replace("() => a;", "() => a + b[1];"))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let whole = d.whole.clone().unwrap_or_default();
    assert!(whole.contains("captures"), "{whole:?}");
}

/// A function that only returns a CPU check is a check the build answers (cpu_checks.rs), and its
/// callers keep only the branch it takes: an edit of that function changes their code, in the
/// edited file and in others, and lowers the program whole (once the callers kept the old
/// branch and the swap changed nothing).
#[test]
fn an_edit_of_a_cpu_check_lowers_whole() {
    let main = "import { fast } from \"./util\";
function main() { if (fast()) console.log(\"fast\"); else console.log(\"slow\"); }
";
    let util = "import { u32x4 } from \"velt/simd\";
export function fast(): bool { return u32x4.hasShaArm(); }
";
    let one = "import { u32x4 } from \"velt/simd\";
function main() { if (fast()) console.log(\"fast\"); else console.log(\"slow\"); }
function fast(): bool { return u32x4.hasShaArm(); }
";
    let (from, to) = ("return u32x4.hasShaArm();", "return !u32x4.hasShaArm();");
    let cases = [
        vec![("main.velt", main), ("util.velt", util)],
        vec![("main.velt", one)],
    ];
    for files in cases {
        let mut d = Differential::start(&files).expect("the program builds");
        let (name, text) = *files.last().expect("a file");
        let out = d.reload(&[(name, &text.replace(from, to))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        let whole = d.whole.clone().unwrap_or_default();
        assert!(whole.contains("CPU check"), "{whole:?}");
        assert!(matches!(d.reload(&[(name, text)]), Reload::Warm));
    }
}

/// `velt_main`, which a splice never builds again, runs a synchronous `main` as a root task that
/// drains the scheduler when the program starts promises or tasks (entry.rs): an edit that first
/// starts one lowers the program whole (once the started promises never ran).
#[test]
fn an_edit_starting_the_first_task_lowers_whole() {
    let one = "async function work(): Promise<number> { console.log(\"w\"); return 1; }
async function unused(): Promise<number> { return await work(); }
function main() { for (let i = 0; i < 3; i++) { g(i); } console.log(\"end\"); }
function g(i: number): void { console.log(\"g\", i); }
";
    let main = "import { g } from \"./util\";
function main() { for (let i = 0; i < 3; i++) { g(i); } console.log(\"end\"); }
";
    let util = "export async function work(): Promise<number> { console.log(\"w\"); return 1; }
export async function unused(): Promise<number> { return await work(); }
export function g(i: number): void { console.log(\"g\", i); }
";
    let (from, to) = (
        "{ console.log(\"g\", i); }",
        "{ const p = work(); console.log(\"g\", i); }",
    );
    let cases = [
        vec![("main.velt", one)],
        vec![("main.velt", main), ("util.velt", util)],
    ];
    for files in cases {
        let mut d = Differential::start(&files).expect("the program builds");
        let (name, text) = *files.last().expect("a file");
        assert!(text.contains(from));
        let out = d.reload(&[(name, &text.replace(from, to))]);
        match out {
            // Refused by warm sema or lowering, or lowered whole for the tasks: the cold build.
            Reload::Refused(_) => {}
            Reload::Warm => {
                let whole = d.whole.clone().unwrap_or_default();
                assert!(whole.contains("tasks"), "{whole:?}");
            }
        }
    }
}
