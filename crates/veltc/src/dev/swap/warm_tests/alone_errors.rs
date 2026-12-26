//! Programs with an error, of which one function is a stub first, or lacks the statement the error is
//! in: the save that gives the function its body has the error, which the check of that function alone has to find or leave to the check
//! of the whole program.

use super::super::warm_harness::bodies;
use super::{Differential, Reload};
use crate::driver::{self, BuildOptions, Session};

/// `src` with the body at `at` a stub of the same length and lines, so that nothing after it moves,
/// which gives and throws what callers see of the body where its type is written: nothing, or it
/// never ends. `None` when it has no room for one.
fn stubbed(src: &str, at: (usize, usize)) -> Option<String> {
    let before = src[..at.0].trim_end();
    let nothing = before.ends_with(')') || before.ends_with(": void");
    let nothing = nothing || before.ends_with(": Promise<void>");
    let stub = if nothing { "{ " } else { "{ while (true) {} " };
    let body = &src[at.0..at.1];
    if !body.starts_with('{') || body.len() <= stub.len() {
        return None;
    }
    let mut out = String::from(stub);
    let rest = body
        .bytes()
        .skip(stub.len())
        .take(body.len() - stub.len() - 1);
    out.extend(rest.map(|b| if b == b'\n' { '\n' } else { ' ' }));
    Some(format!("{}{out}}}{}", &src[..at.0], &src[at.1..]))
}

/// Where a cold check of `src` finds its errors.
fn errors(src: &str) -> Vec<usize> {
    let mut sess = Session::new();
    let opts = BuildOptions {
        input: "main.velt".into(),
        root_source: Some(src.to_string()),
        ..BuildOptions::default()
    };
    let _ = driver::compile_for_jit(&mut sess, &opts);
    let main = |s: &velt_common::Span| sess.sm.get(s.file).path.ends_with("main.velt");
    let mut at: Vec<usize> = (sess.diagnostics.iter())
        .filter(|d| d.is_error())
        .filter_map(|d| d.labels.first().map(|l| l.span).filter(main))
        .map(|s| s.lo as usize)
        .collect();
    at.sort_unstable();
    at.dedup();
    at
}

/// `src` without the statements that its errors `at` are in, spaces in their place: the innermost
/// ones, or with `up` as many further out. Only statements of functions, whose bodies a save edits.
fn without(src: &str, at: &[usize], up: usize) -> Option<String> {
    use velt_syntax::{ast, visit};
    struct Statements(Vec<(usize, usize)>);
    impl<'a> visit::Visit<'a> for Statements {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            self.0.push((s.span.lo as usize, s.span.hi as usize));
        }
    }
    let (module, _) = velt_syntax::parse_file(velt_common::FileId(0), src);
    let mut all = Statements(vec![]);
    visit::walk_module(&module, &mut all);
    let bodies = bodies(src);
    let mut out = src.as_bytes().to_vec();
    for &e in at {
        let has = |&&(lo, hi): &&(usize, usize)| lo <= e && e < hi;
        let body = bodies.iter().find(has)?;
        let mut around: Vec<_> = (all.0.iter().filter(has))
            .filter(|s| s.0 > body.0 && s.1 < body.1)
            .collect();
        around.sort_unstable_by_key(|s| s.1 - s.0);
        let &&(lo, hi) = around.get(up)?;
        out[lo..hi]
            .iter_mut()
            .filter(|b| **b != b'\n')
            .for_each(|b| *b = b' ');
    }
    String::from_utf8(out).ok().filter(|_| !at.is_empty())
}

/// How the save of `src` over each of its versions without the error that builds went: how many, and
/// those of them taken warm (`Differential` stops where the cold build has an error).
fn saves(src: &str, name: &str) -> (usize, Vec<String>) {
    let (mut tried, mut wrong) = (0, vec![]);
    let at = errors(src);
    let line = |at: usize| src[..at].lines().count();
    let first = at.first().map_or(0, |&at| line(at));
    let mut befores: Vec<_> = (0..3)
        .filter_map(|up| Some((first, without(src, &at, up)?)))
        .collect();
    let stubs = bodies(src).into_iter().take(6);
    befores.extend(stubs.filter_map(|at| Some((line(at.0), stubbed(src, at)?))));
    befores.dedup_by(|a, b| a.1 == b.1);
    for (line, before) in befores {
        let Some(mut d) = Differential::start_with(&[("main.velt", &before)], "main.velt", true)
        else {
            continue;
        };
        tried += 1;
        let run = std::panic::AssertUnwindSafe(|| d.reload(&[("main.velt", src)]));
        match std::panic::catch_unwind(run) {
            Ok(Reload::Refused(why)) => eprintln!("{name}:{line}: {why}"),
            Ok(Reload::Warm) => eprintln!("{name}:{line}: warm, and it builds"),
            Err(_) => wrong.push(format!("{name}:{line}")),
        }
    }
    (tried, wrong)
}

/// The programs of the goldens with an error (`<name>.err`), by `VELT_WARM_SHARD` (`<k>/<n>`).
#[test]
#[ignore = "long: run by shards"]
fn the_errors_of_the_goldens_are_found_by_a_check_alone() {
    let shard = std::env::var("VELT_WARM_SHARD").ok().and_then(|s| {
        let (k, n) = s.split_once('/')?;
        Some((k.parse::<usize>().ok()?, n.parse::<usize>().ok()?))
    });
    let (k, n) = shard.unwrap_or((0, 1));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let dirs = std::fs::read_dir(root).expect("the goldens");
    let mut files: Vec<_> = (dirs.filter_map(|d| std::fs::read_dir(d.ok()?.path()).ok()))
        .flat_map(|files| files.filter_map(|f| f.ok().map(|f| f.path())))
        .filter(|p| p.extension().is_some_and(|e| e == "velt") && p.with_extension("err").exists())
        .collect();
    files.sort();
    let (mut tried, mut wrong) = (0, vec![]);
    for (_, file) in files.iter().enumerate().filter(|(i, _)| i % n == k) {
        let src = std::fs::read_to_string(file).expect("a golden");
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let (t, w) = saves(&src, &name);
        tried += t;
        wrong.extend(w);
    }
    println!("{tried} saves with an error; taken all the same: {wrong:?}");
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// What a function throws itself, beside a call through `any` whose errors no clause names.
#[test]
fn an_error_beside_a_call_through_any_is_said_at_once() {
    let src = "function check(x: number): number {
  if (x < 0) { throw new RangeError(\"neg \" + x); }
  return x;
}
const table: any = { check };
function mixed(x: number): number throws RangeError {
  if (x > 9) { throw new TypeError(\"big\"); }
  return table.check(x) as number;
}
console.log(mixed(1));
";
    let (tried, wrong) = saves(src, "mixed");
    assert!(tried > 0 && wrong.is_empty(), "{tried} {wrong:?}");
}

/// A callback given to a `Mutex` that reaches module state through a function the save doesn't edit.
#[test]
fn a_lock_whose_callback_reaches_module_state_is_refused() {
    let src = "let hits = 0;
const m = new Mutex<number[]>([]);
function count(): number { return hits; }
function add(): number {
  return m.with((xs) => { xs.push(count()); return xs.length; });
}
function main() { hits++; console.log(add(), count()); }
";
    assert_eq!(saves(src, "locked"), (1, vec![]));
}

/// An edit in one file whose error is in another: what the function tells its callers is another
/// thing, so the check of it alone leaves the save to the check of the whole program, which says
/// the error with this save and not with a later one.
#[test]
fn an_error_in_another_file_than_the_edited_one_is_said_at_once() {
    // The function as it is, as it is edited, and the code of the other file with the error.
    let edits = [
        (
            "export function f(n: number) { return n; }",
            "export function f(n: number) { return `${n}`; }",
            "const x: number = f(1); console.log(x);",
        ),
        (
            "export function f(n: number): number { return n; }",
            "export function f(n: number): number { if (n > 5) { throw new RangeError(\"big\"); } return n; }",
            "function g(): number throws TypeError { return f(1); } console.log(g());",
        ),
        (
            "let n = 0; export function f(): number { return 1; } export function h(): void { n++; }",
            "let n = 0; export function f(): number { return n; } export function h(): void { n++; }",
            "import { h } from \"./util\"; const m = new Mutex<number[]>([]); h(); console.log(m.with((xs) => f() + xs.length));",
        ),
    ];
    let mut said: Vec<&str> = vec![];
    for (was, now, other) in edits {
        let main = format!("import {{ f }} from \"./util\";\n{other}\n");
        let files = [("main.velt", main.as_str()), ("util.velt", was)];
        let mut d = Differential::start_with(&files, "main.velt", true)
            .unwrap_or_else(|| panic!("it builds before: {was}\n{main}"));
        // A warm version is compared with the cold build, which fails: that panics.
        match d.reload(&[("util.velt", now)]) {
            Reload::Refused(_) => {}
            Reload::Warm => said.push(now),
        }
    }
    assert!(said.is_empty(), "no error with the save of {said:#?}");
}
