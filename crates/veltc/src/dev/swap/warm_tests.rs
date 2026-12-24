//! The warm path against the cold one (dev-warm-front-end.md step 3): a reload from the kept
//! check and the kept lowering (the splice, then the changed functions alone optimized, "E")
//! either refuses or gives exactly the program, and the diagnostics, of a cold build of the
//! edited sources. Hand-written edits for each way a reload once went wrong, and random body edits
//! of programs from the golden tests.

use std::path::Path;

use crate::dev::edits::{located, located_since, Snapshot};
use crate::driver::{self, BuildOptions, Session};

use super::warm_harness::{by_content, lines, mutate, Rng};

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
    /// The running version's sources (`Carried::own`): a body edited back to the kept check's
    /// text is still lowered again (`edits::located_since`).
    last_own: Option<Snapshot>,
    /// The cold builds compared with have no room for edits (`velt_common::Room`): the program is
    /// then the one of the text as written. Otherwise they have the kept build's, as names the
    /// compiler makes (`<generator@1704>`) hold the offsets the room changes.
    roomless: bool,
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
    /// when it fails.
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
        let kept = sess.kept.take();
        assert!(kept.is_some(), "a dev build keeps its check");
        let last = sess.debug_kept.take().map(|k| (built, k));
        Some(Differential {
            base: Snapshot::of_build(&sess, &opts.input),
            cold_files: driver::copy_files(&sess.sm),
            dir,
            opts,
            kept,
            lowering: sess.kept_lowering.take(),
            last,
            spliced: 0,
            whole: None,
            last_own: None,
            roomless: false,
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
                let roomless = self.roomless;
                *self = Differential { roomless, ..next };
            }
            return Reload::Refused(why);
        };
        let whole = warm.splice_refused.take();
        self.spliced += usize::from(whole.is_none());
        self.whole = whole;
        // What the next version starts from, as `swap::reload_with` carries it.
        self.lowering = warm.kept_lowering.take();
        self.last = warm.debug_kept.take().map(|k| (program.clone(), k));
        self.last_own = Some(Snapshot::of_build(&warm, &self.opts.input));
        let mut cold = Session::new();
        cold.counted_seed = Some(velt_vir::CountedSeed::default());
        if !self.roomless {
            cold.edit_room = Some(velt_loader::EditRoom::of(&self.cold_files));
        }
        let built = driver::compile_for_jit(&mut cold, &self.opts);
        let diags = cold.render_diagnostics();
        let built = built.unwrap_or_else(|e| panic!("warm, but cold fails: {e:?}\n{diags}"));
        let warm_diags = warm.render_diagnostics();
        assert_eq!(
            warm_diags, diags,
            "{files:?}: the warm diagnostics, then the cold ones"
        );
        // A kept program keeps the functions nothing reaches any more (the ids are the kept
        // lowering's), and numbers new static data after the kept data: compared without them.
        let comparable = |mut p: velt_vir::vir::Program| {
            velt_opt::remove_unused_functions(&mut p);
            (by_content(&p.to_string()), lines(&p))
        };
        let ((warm, warm_lines), (cold, cold_lines)) = (comparable(program), comparable(built));
        if warm != cold {
            if let Some(dir) = std::env::var_os("VELT_SPLICE_DUMP") {
                let dir = std::path::PathBuf::from(dir);
                std::fs::write(dir.join("warm.vir"), &warm).expect("written");
                std::fs::write(dir.join("cold.vir"), &cold).expect("written");
            }
            let first = (warm.lines().zip(cold.lines())).find(|(w, c)| w != c);
            panic!("{files:?}: the warm program is not the cold one: {first:?}");
        }
        for (name, places) in &cold_lines {
            let now = warm_lines.get(name).unwrap_or(places);
            assert_eq!(
                now, places,
                "{files:?}: the line table of {name}, warm and cold"
            );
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
    assert!(matches!(getter[0], Reload::Warm), "{getter:?}");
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

/// An edit that changes a body's length takes it from the body's room: what follows in the file
/// keeps its code, with the lines and columns it has now (in panics' texts and line tables,
/// compared with the cold build's), whether the lines after it move or, on its own line, only
/// columns. Longer and shorter, one after the other.
#[test]
fn a_length_changing_edit_reloads_warm() {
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
    let longer = src.replace("return \"x\";", "const pad = \"y\";\n\n  return pad;");
    let shorter = src.replace("\n  return \"x\";\n", "return \"\";");
    let as_written = |before: &str, edits: &[String]| {
        let mut d = Differential::start(&[("main.velt", before)]).expect("the program builds");
        d.roomless = true;
        for e in edits {
            let out = d.reload(&[("main.velt", e)]);
            assert!(matches!(out, Reload::Warm), "{out:?}");
        }
    };
    as_written(src, &[longer.clone(), shorter, longer, src.to_string()]);
    let one_line = "const handlers: Array<(n: number) => number> = [];
function register(): void { handlers.push((n) => n + 1); } function f(xs: number[]): number { return xs[0]; }
function main() { register(); console.log(handlers[0](1), f([1])); }
";
    let edited = one_line.replace(
        "handlers.push((n) => n + 1);",
        "let k = 5; handlers.push((n) => n + k); k = 6;",
    );
    as_written(one_line, &[edited, one_line.to_string()]);
}

/// A body that outgrows the room it has moves what follows it: refused, and the cold build that
/// follows makes new room.
#[test]
fn an_edit_that_outgrows_its_room_refuses() {
    let src = "function a(): number {
  return 1;
}
function main() { console.log(a()); }
";
    let grown = src.replace(
        "return 1;",
        &format!("/* {} */\n  return 2;", "x".repeat(5000)),
    );
    let more = grown.replace("return 2;", "const n = 2;\n  return n + 1;");
    let out = reloads(src, &[grown, more]);
    refused(&out, "moves");
    assert!(matches!(out[1], Reload::Warm), "{out:?}");
}

/// An edit in a function literal of a variable's or static field's initializer checks that
/// initializer again: a render function or a handler kept at module level, in the edited file
/// or used from another.
#[test]
fn an_edit_in_an_initializers_function_literal_reloads_warm() {
    let main = "import { App, on, T, add } from \"./app\";
function main() {
  console.log(App.draw(2), on.a(1), on.b(2), T.make(3), add(1, 2));
}
";
    let app = "export class View {
  f: (n: number) => string;
  constructor(f: (n: number) => string) { this.f = f; }
  draw(n: number): string { return this.f(n); }
}
export function view(f: (n: number) => string): View { return new View(f); }
export const App = view((n) => {
  const twice = [n].map((x) => x * 2);
  return `<p>${twice[0]}</p>`;
});
export const on = { a: (n: number) => n + 1, b: (n: number) => { return n + 2; } };
export class T { static make = (n: number): number => { return n * 3; }; }
export const add = (a: number, b: number): number => a + b;
export function last(xs: number[]): number { return xs[7]; }
";
    let edits = [
        (
            "  return `<p>",
            "  const more = [1, 2].map((x) => x + n);\n  return `<b>${more[1]}</b><p>",
        ),
        ("n + 1,", "(n + 10) * 2,"),
        ("return n + 2;", "const k = 4; return n + k;"),
        ("return n * 3;", "return n * 30;"),
        ("=> a + b;", "=> a - b - 1;"),
    ];
    let mut d = Differential::start(&[("main.velt", main), ("app.velt", app)]).expect("builds");
    let mut now = app.to_string();
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("app.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
        // (One more function passed to `map` is one more its parameter may be: lowered whole.)
        let whole = d.whole.clone().unwrap_or_default();
        assert_eq!(
            whole.contains("may reach a function value"),
            to.contains("map"),
            "{from}: {whole}"
        );
    }
    assert!(matches!(d.reload(&[("app.velt", app)]), Reload::Warm));
}

/// The views of an app as a UI library has them written: exported variables holding what the
/// library's `component` makes of a setup arrow, whose parameter is destructured, which keeps
/// state and returns the arrow that renders, with a component of the package in its JSX. An
/// edited text, of the same length or another, in one of several of a file.
#[test]
fn an_edited_text_in_a_views_jsx_reloads_warm() {
    let runtime = |name: &str| golden(&format!("_jsx_test_provider/{name}"));
    let (jsx, render, types) = (runtime("jsx-runtime"), runtime("render"), runtime("types"));
    let kit = "import { Element } from \"./render\";
import { jsx } from \"./jsx-runtime\";
export { render } from \"./render\";
export class Signal {
  value: number;
  constructor(value: number) { this.value = value; }
}
export type Setup = { signal: (value: number) => Signal; name: string };
export function component(setup: (ctx: Setup) => () => Element): () => Element {
  return setup({ signal: (value) => new Signal(value), name: \"view\" });
}
export function Card(props: { title: string }): Element {
  return jsx(\"b\", [], [], [props.title], null);
}
";
    let app = "import { component, Card } from \"kit\";
export const Buttons = component(({ signal }) => {
  const count = signal(1);
  const add = () => { count.value += 1; };
  return () => {
    add();
    return <section><h2>Buttons</h2><Card title=\"Primary\" /><p>{count.value} clicks</p></section>;
  };
});
export const Links = component(({ signal, name }) => {
  const seen = signal(5);
  return () => <nav class={name}>Links: {seen.value}</nav>;
});
export function last(xs: number[]): number { return xs[2]; }
";
    let main = "import { render } from \"kit\";
import { Buttons, Links, last } from \"./buttons\";
async function main() {
  console.log(await render(Buttons()), await render(Links()), last([1, 2, 3]));
}
";
    let files = [
        ("main.velt", main),
        ("buttons.velt", app),
        (
            "package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"gallery\",
  version: \"0.1.0\",
  dependencies: { kit: { path: \"_kit\" } },
  jsx: { importSource: \"kit\" },
};
",
        ),
        (
            "_kit/package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"kit\", version: \"0.1.0\" };
",
        ),
        ("_kit/index.velt", kit),
        ("_kit/jsx-runtime.velt", &jsx),
        ("_kit/render.velt", &render),
        ("_kit/types.velt", &types),
    ];
    let mut d = Differential::start(&files).expect("the program builds");
    let mut now = app.to_string();
    for (from, to) in [
        (">Buttons<", ">Bottoms<"),
        (">Bottoms<", ">All of the buttons<"),
        ("\"Primary\"", "\"One\""),
        (" clicks</p>", " clicks</p>\n      <hr />"),
        (">Links: ", ">Where to go: "),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("buttons.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
    }
}

/// A module the source rewrites change (a generic arrow made a function, a parameter that is
/// assigned): the edited code is checked as they leave it, here and in the functions beside it.
#[test]
fn an_edit_in_a_module_the_rewrites_change_reloads_warm() {
    let src = "const id = <T>(x: T): T => x;
function count(n: number): number {
  n = n + 1;
  const twice = () => { n = n * 2; };
  twice();
  return n;
}
function other(xs: number[]): number { return xs[1]; }
function main() { console.log(id(\"a\"), count(1), other([1, 2])); }
";
    let out = edit(src, "return n;", "const more = 3;\n  return n + more;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    let out = edit(src, "return xs[1];", "return xs[0] + xs[1];");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// Which array literals hold any value is told by a whole module's code: an edit that first
/// writes another function's array through `any` changes how that function is checked.
#[test]
fn an_edit_writing_anothers_array_through_any_refuses() {
    let src = "function make(): any {
  const d: any = [1, 2];
  return d;
}
function main() {
  const d: any = make();
  console.log(d.length);
}
";
    let out = edit(
        src,
        "console.log(d.length);",
        "d[0] = \"s\"; console.log(d.length);",
    );
    refused(&out, "array literals");
}

/// What other code sees of a variable that holds a function literal: the type of what it gives,
/// and what it throws. An edit that changes either refuses.
#[test]
fn an_edit_changing_what_a_function_literal_gives_or_throws_refuses() {
    let src = "const f = (n: number) => { return n; };
const g = (n: number) => { return n; };
function main() {
  console.log(f(1));
  try { console.log(g(1)); } catch (e) { console.log(\"caught\"); }
}
";
    let given = src.replacen("return n;", "return \"n\" + n;", 1);
    refused(&reloads(src, &[given]), "sees of");
    let thrown = src.replacen(
        "g = (n: number) => { return n; }",
        "g = (n: number) => { if (n > 0) throw new Error(\"x\"); return n; }",
        1,
    );
    refused(&reloads(src, &[thrown]), "sees of");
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
        let out = d.reload(&[("util.velt", &util.replacen(from, to, 1))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        reasons.push(d.whole.clone().unwrap_or_default());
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
