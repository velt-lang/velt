//! A kept check (`velt_sema::kept`, dev-warm-front-end.md step 3 "C2"): the checking context of a
//! check, kept with everything it borrows. It reads its modules through its borrows after the
//! check and the driver's handles are gone, and it takes over only the very modules it borrows.

mod common;

use common::programs::load_src;
use velt_common::give_up::Pause;
use velt_sema::generated::GenInput;
use velt_sema::{check_generating_kept, CheckOptions, Checked, KeptCheck, PendingKept};

/// Check `src` asking for a kept check: the pending kept check, if any, and the modules checked.
fn pending(src: &str) -> (Option<PendingKept>, Vec<velt_sema::SourceModule>) {
    let l = load_src(src);
    let modules = l.modules;
    let opts = CheckOptions::default();
    let input = GenInput::default();
    let ((out, diags), pending) =
        check_generating_kept(&modules, l.root, opts, &input, &[], None, None);
    assert!(
        matches!(out, Some(Checked::Program(_))),
        "the program checks: {diags:?}"
    );
    (pending, modules)
}

/// The kept check of `src`, and what it should read: the paths and the item count of the
/// modules, taken before they were handed over.
fn kept(src: &str) -> (KeptCheck, Vec<String>, usize) {
    let (pending, modules) = pending(src);
    let paths: Vec<String> = modules.iter().map(|m| m.path.clone()).collect();
    let items = modules.iter().map(|m| m.ast.items.len()).sum::<usize>();
    let pending = pending.expect("a kept check");
    // SAFETY: `modules` is the vector the check was given, alive and unchanged since.
    let kept = unsafe { pending.adopt(modules, vec![], None) };
    let kept = kept.ok().expect("the same modules");
    (kept, paths, items)
}

#[test]
fn a_kept_check_reads_its_modules_after_the_check() {
    let (kept, paths, items) = kept(
        "function twice(n: i64): i64 { return n * 2; }
         function main() { console.log(twice(2)); }",
    );
    // Every module the driver gave, then nothing it did not (no std loaded on demand here).
    assert_eq!(kept.module_paths(), paths);
    assert!(kept.items() >= items, "{} < {items}", kept.items());
    assert!(kept.definitions() > 0);
    assert!(!kept.owns_rewritten_modules());
    assert!(kept.borrows_only_what_it_owns());
}

#[test]
fn a_kept_check_owns_the_rewritten_modules_it_borrows() {
    // A closure nested in a closure and an overload make the source rewrites copy the modules:
    // the context then borrows the copy, which the kept check owns.
    let (kept, paths, _) = kept(
        "function pick(x: number): number;
         function pick(x: string): string;
         function pick(x: number | string): number | string { return x; }
         function main() {
           const outer = (n: number) => { const inner = (k: number) => k + n; return inner(1); };
           console.log(outer(2), pick(\"a\"));
         }",
    );
    assert!(kept.owns_rewritten_modules());
    assert!(kept.borrows_only_what_it_owns());
    let read = kept.module_paths().len();
    assert_eq!(read, paths.len());
    assert!(kept.items() > 0);
}

/// Whichever rewrite copied the modules last, the check is kept: one that is not makes every
/// save of the program cold.
#[test]
fn a_check_is_kept_after_each_source_rewrite() {
    for (rewrite, src) in [
        ("module_destructure", "const { a, b } = { a: 1, b: 2 };\nfunction main() { console.log(a + b); }"),
        ("namespaces", "namespace N { export type A = number; }\nfunction main() { const a: N.A = 1; console.log(a); }"),
        (
            "interface_merge",
            "interface I { a: number }\ninterface I { b: number }\nfunction main() { const i: I = { a: 1, b: 2 }; console.log(i.b); }",
        ),
        ("generic_arrows", "const id = <T>(x: T): T => x;\nfunction main() { console.log(id(1)); }"),
        (
            "overloads",
            "function f(x: number): number;\nfunction f(x: string): string;\nfunction f(x: number | string): number | string { return x; }\nfunction main() { console.log(f(1)); }",
        ),
        ("init_this", "class C { a = 1; b = this.a + 1; }\nfunction main() { console.log(new C().b); }"),
        (
            "param_copies",
            "function main() { const next = (n: number) => { n = n + 1; return n; }; console.log(next(1)); }",
        ),
        (
            "nested_closures",
            "function main() { const f = (n: number) => { const g = (k: number) => k + n; return g(1); }; console.log(f(2)); }",
        ),
    ] {
        assert!(pending(src).0.is_some(), "{rewrite}");
    }
}

#[test]
fn a_kept_check_takes_over_only_the_modules_it_borrows() {
    let (pending, modules) = pending("function main() { console.log(1); }");
    let pending = pending.expect("a kept check");
    // The same program loaded again, at another address, is refused and comes back.
    let copy = load_src("function main() { console.log(1); }").modules;
    // SAFETY: refused before anything reads through it (another vector, at another address,
    // while the one checked is alive).
    let Err(back) = (unsafe { pending.adopt(copy, vec![], None) }) else {
        panic!("a copy of the modules was taken over");
    };
    assert_eq!(back.input.len(), modules.len());
}

#[test]
fn a_check_not_asked_to_keep_keeps_nothing() {
    let l = load_src("function main() { console.log(1); }");
    let (out, _) = velt_sema::check_generating(
        &l.modules,
        l.root,
        CheckOptions::default(),
        &GenInput::default(),
        &[],
        None,
        None,
    );
    assert!(matches!(out, Some(Checked::Program(_))));
    // The request is per check: a later check that asks gets its own.
    let (pending, _) = pending("function main() { console.log(2); }");
    assert!(pending.is_some());
}

/// A program with the constructs a body's check records: closures (nested, and a callback),
/// inferred results, a class with methods, a generic function, a `Map`, an error thrown and
/// caught, template strings.
const BODIES: &str = "
class Counter {
  n: number;
  constructor() { this.n = 0; }
  bump(by: number) { this.n += by; return this.n; }
}
function twice<T>(x: T): T[] { return [x, x]; }
function parse(text: string): number {
  const n = Number(text);
  if (Number.isNaN(n)) { throw new Error(`bad ${text}`); }
  return n;
}
function total(rows: string[]) {
  const m = new Map<string, number>();
  let sum = 0;
  rows.forEach((r) => {
    const add = (k: number) => { sum += k; return sum; };
    m.set(r, add(parse(r)));
  });
  return sum + m.size;
}
function main() {
  const c = new Counter();
  c.bump(2);
  try { console.log(total([\"1\", \"2\"]), twice(\"a\").length, c.n); }
  catch (e) { console.log(\"failed\"); }
}
";

/// `p` printed with every hash map and set as its sorted entries (their order is a hash's).
fn canonical(mut p: Box<velt_sema::hir::Program>) -> String {
    let mut maps = vec![];
    macro_rules! sorted {
        ($($f:ident),*) => {$(
            let mut v: Vec<String> = p.$f.iter().map(|e| format!("{e:?}")).collect();
            v.sort();
            maps.push(format!("{}: {v:#?}", stringify!($f)));
            p.$f.clear();
        )*};
    }
    sorted!(
        anon_shapes,
        union_shapes,
        union_templates,
        fn_shapes,
        type_ops,
        throwing_ops,
        tested_reads,
        super_calls,
        upcasts,
        upcast_impls,
        cpu_targets,
        type_names,
        generic_dyn_methods,
        arg_free_generic_fns,
        fresh_closures,
        fn_wrappers,
        extension_impls,
        dyn_bounds,
        lock_free_callbacks,
        ends_uncaught,
        viewless_callbacks,
        unchecked,
        generated,
        decorators,
        assigned_objects,
        unset_fields,
        changes_held,
        closure_changes,
        runs_code,
        code_written,
        glue_bodies
    );
    for (name, set) in [
        (
            "dyn_members",
            p.dyn_members
                .take()
                .map(|m| m.into_iter().map(|e| format!("{e:?}")).collect::<Vec<_>>()),
        ),
        (
            "live",
            p.live
                .take()
                .map(|m| m.into_iter().map(|e| format!("{e:?}")).collect::<Vec<_>>()),
        ),
    ] {
        let mut v = set.unwrap_or_default();
        v.sort();
        maps.push(format!("{name}: {v:#?}"));
    }
    format!("{p:#?}\n{}", maps.join("\n"))
}

/// The checked program of `src` and its kept check.
fn program_and_kept(src: &str) -> (Box<velt_sema::hir::Program>, KeptCheck) {
    let l = load_src(src);
    let modules = l.modules;
    let input = GenInput::default();
    let ((out, diags), pending) = check_generating_kept(
        &modules,
        l.root,
        CheckOptions::default(),
        &input,
        &[],
        None,
        None,
    );
    let Some(Checked::Program(program)) = out else {
        panic!("the program checks: {diags:?}");
    };
    let pending = pending.expect("a kept check");
    // SAFETY: `modules` is the vector the check was given, alive and unchanged since.
    let kept = unsafe { pending.adopt(modules, vec![], None) };
    (program, kept.ok().expect("the same modules"))
}

#[test]
fn a_reload_of_unchanged_bodies_gives_the_program_the_check_gave() {
    let (cold, kept) = program_and_kept(BODIES);
    let names = kept.own_functions();
    let warm = kept
        .reload_unchanged(&names, CheckOptions::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let (a, b) = (canonical(cold), canonical(warm));
    if a != b {
        let line = (a.lines().zip(b.lines()))
            .position(|(x, y)| x != y)
            .unwrap_or(0);
        let show = |t: &str| {
            t.lines()
                .skip(line.saturating_sub(3))
                .take(30)
                .collect::<Vec<_>>()
                .join("\n")
        };
        std::fs::write(std::env::temp_dir().join("cold.txt"), &a).ok();
        std::fs::write(std::env::temp_dir().join("warm.txt"), &b).ok();
        panic!(
            "the reload differs at line {line}:\ncold:\n{}\nwarm:\n{}",
            show(&a),
            show(&b)
        );
    }
}

/// The cold check of `edited` against a warm reload of the kept check of `BODIES` with
/// `functions` checked again from `edited`'s modules: equal programs.
fn assert_warm_reload_matches(edited: &str, functions: &[&str]) {
    assert_warm_reload_matches_spans(edited, functions, true);
}

/// [`assert_warm_reload_matches`]; `spans`: compare source positions too (an edit that keeps
/// the text's length), else leave them out (positions after a longer or shorter edit move in
/// the cold check, not in the kept one: lowering shifts them).
fn assert_warm_reload_matches_spans(edited: &str, functions: &[&str], spans: bool) {
    assert_warm_reload_from(BODIES, edited, functions, spans);
}

/// The copy made ahead for the next reload (`KeptCheck::prepare`) is the kept context: reloads
/// from it give what one from a copy made then gives, and each uses its own.
#[test]
fn a_reload_from_the_copy_made_ahead_gives_the_same_program() {
    let edits = [
        ("bad ${text}", "BAD ${text}"),
        ("sum + m.size", "sum - m.size"),
    ];
    let (_, kept) = program_and_kept(BODIES);
    assert!(!kept.is_prepared());
    for ((from, to), name) in edits.into_iter().zip(["parse", "total"]) {
        let l = load_src(&BODIES.replace(from, to));
        let names = [("main".to_string(), name.to_string())];
        let reload = || {
            let r = kept.reload(&l.modules, l.root, &names, CheckOptions::default());
            canonical(r.unwrap_or_else(|e| panic!("{e}")).0)
        };
        let copied_then = reload();
        kept.prepare(&Default::default());
        assert!(kept.is_prepared());
        assert!(reload() == copied_then, "{to}: from the copy made ahead");
        assert!(!kept.is_prepared(), "used once");
    }
    // The kept context itself is as it was.
    kept.prepare(&Default::default());
    assert!(kept.borrows_only_what_it_owns());
    drop(kept);
}

/// The passes' answers are made between saves, and left for the next time where a save comes
/// meanwhile: the reload has its copy, and asks the whole program.
#[test]
fn a_save_that_comes_meanwhile_stops_the_making_of_the_answers() {
    let (_, kept) = program_and_kept(BODIES);
    let l = load_src(&BODIES.replace("bad ${text}", "BAD ${text}"));
    let names = [("main".to_string(), "parse".to_string())];
    let asked = |waits: bool| {
        kept.prepare(&std::sync::Arc::new(waits.into()));
        assert!(kept.is_prepared());
        let r = kept.reload(&l.modules, l.root, &names, CheckOptions::default());
        r.unwrap_or_else(|e| panic!("{e}"));
        kept.over_the_whole_program()
    };
    assert_eq!(asked(true).as_deref(), Some("no answers are kept"));
    assert_eq!(asked(false), None);
    assert_eq!(asked(true), None, "made once");
}

/// What [`BODIES`] has nothing of: objects, functions and writes through `any`, types that depend on type
/// parameters, a lock, a promise.
const VIEWS: &str = "
interface Shape { name: string; area(k: number): number; }
interface Part { name?: string; side?: number; }
class Square implements Shape { name = \"q\"; side = 2; area(k: number): number { return this.side * k; } }
type Told<T> = T extends string ? number : T;
class Box<T> { held: T; constructor(x: T) { this.held = x; } told(t: Told<T>): Told<T> { return t; } }
function pick<T, K extends keyof T>(x: T, k: K): T[K] { return x[k]; }
function views(it: any, f: any): number {
  const s = it as Shape;
  s.name = \"r\";
  const p = it as Part;
  const add = f as (k: number) => number;
  return s.area(2) + add(3) + (p.side ?? 0);
}
async function later(n: number): Promise<number> { return n; }
async function main() {
  const m = shared(new Mutex<number>(1));
  m.with((v) => v + 1);
  const b = new Box<string>(\"b\");
  const part: Part = { name: \"p\" };
  const o = { name: \"o\", area: (k: number) => k };
  console.log(views(new Square(), (k: number) => k + 1), views(o, (k: number) => k), b.told(1), pick({ a: 1 }, \"a\"), part.name);
  console.log(await later(2));
}
";

/// The finding of the answers may stand still at any point for a save, which gives what it gives of a check
/// nobody finds any of: and the answers, found to the end around the saves, are those of a check left alone.
#[test]
fn answers_found_around_saves_are_those_found_at_once() {
    found_around_saves(BODIES, ("sum + m.size", "sum - m.size"), "total");
}

#[test]
fn answers_found_around_saves_beside_views_are_those_found_at_once() {
    found_around_saves(VIEWS, ("+ add(3)", "- add(3)"), "views");
}

/// Stops the finding of what `base` answers at every place there is, and has `edit`, one of `function`,
/// reloaded at each.
fn found_around_saves(base: &str, edit: (&str, &str), function: &str) {
    let l = load_src(&base.replace(edit.0, edit.1));
    let names = [("main".to_string(), function.to_string())];
    let reload = |kept: &KeptCheck| {
        let r = kept.reload(&l.modules, l.root, &names, CheckOptions::default());
        let program = canonical(r.unwrap_or_else(|e| panic!("{e}")).0);
        (program, kept.over_the_whole_program())
    };
    let nobody = Default::default();
    let (_, alone) = program_and_kept(base);
    let (expected, why) = reload(&alone);
    assert_eq!(why.as_deref(), Some("no answers are kept"));
    alone.prepare(&nobody);
    assert_eq!(alone.has_answers().map(|took| took.stood), Some(0));
    let (now, why) = reload(&alone);
    let views = alone.views_over_the_whole_program();
    eprintln!("WHY {why:?} views {views:?} same {}", now == expected);
    if now != expected {
        let (a, b) = (format!("{expected:?}").replace(", ", ",\n"), format!("{now:?}").replace(", ", ",\n"));
        std::fs::write("/tmp/s734-kc-a.txt", a).unwrap();
        std::fs::write("/tmp/s734-kc-b.txt", b).unwrap();
        panic!("differs");
    }
    assert!(why.is_none(), "found at once");

    let (_, kept) = program_and_kept(base);
    let mut stood = 0;
    loop {
        // Every place of the compiler's source it comes by, and some points of those it comes by often.
        kept.prepare_standing_at(&nobody, Pause::at_each_place(4999));
        if let Some(took) = kept.has_answers() {
            assert_eq!(took.stood, stood);
            break;
        }
        stood += 1;
        assert!(
            kept.is_prepared(),
            "the copy for the save is made all the same"
        );
        let (program, why) = reload(&kept);
        assert_eq!(why.as_deref(), Some("no answers are kept"));
        assert!(program == expected, "where it stood the {stood}th time");
    }
    assert!(stood > 40, "it stood only {stood} times");
    assert!(
        reload(&kept) == (expected, None),
        "found around {stood} saves"
    );
}

/// A kept check that goes while the finding of its answers stands still takes that along.
#[test]
fn a_kept_check_goes_while_its_answers_are_found() {
    let nobody = Default::default();
    for stood in [1, 2, 20, 40] {
        let (_, kept) = program_and_kept(BODIES);
        for _ in 0..stood {
            kept.prepare_standing_at(&nobody, Pause::at_each_place(4999));
        }
        assert!(kept.has_answers().is_none(), "found after {stood}");
        drop(kept);
    }
}

/// A cold check ends the finding of the answers where it stands; after one that failed the kept check
/// is still there, and they are found anew.
#[test]
fn the_finding_of_the_answers_ends_for_a_cold_check() {
    let nobody = Default::default();
    let (_, kept) = program_and_kept(BODIES);
    kept.stop_finding();
    for _ in 0..20 {
        kept.prepare_standing_at(&nobody, Pause::at_each_place(4999));
    }
    kept.stop_finding();
    assert!(kept.has_answers().is_none());
    kept.prepare(&nobody);
    let found = |kept: &KeptCheck| kept.has_answers().map(|took| took.stood);
    assert_eq!(found(&kept), Some(0), "begun anew");
    kept.stop_finding();
    assert_eq!(found(&kept), Some(0), "what is found stays");
}

/// [`assert_warm_reload_matches_spans`] from the kept check of `base`.
fn assert_warm_reload_from(base: &str, edited: &str, functions: &[&str], spans: bool) {
    let (_, kept) = program_and_kept(base);
    let (cold, _) = program_and_kept(edited);
    let l = load_src(edited);
    let names: Vec<(String, String)> = (functions.iter())
        .map(|s| ("main".to_string(), s.to_string()))
        .collect();
    let (warm, _) = kept
        .reload(&l.modules, l.root, &names, CheckOptions::default())
        .unwrap_or_else(|e| panic!("{e}"));
    // A closure the edit adds, and the types only it uses, get other ids in the reload (made
    // last) than in the cold check (made in order): named by what they are.
    let (cold_names, warm_names) = (id_names(&cold), id_names(&warm));
    let (mut cold, mut warm) = (cold, warm);
    // Their definitions too are in another order: compared as a set, by what they say.
    let defs =
        |p: &mut velt_sema::hir::Program, names: &(Vec<String>, Vec<String>)| -> Vec<String> {
            let mut v: Vec<String> = (p.defs.iter())
                .map(|d| without_positions(&with_names(&format!("{d:#?}"), names)))
                .collect();
            v.sort();
            p.defs.clear();
            v
        };
    let (cold_defs, warm_defs) = match spans {
        true => (vec![], vec![]),
        false => (defs(&mut cold, &cold_names), defs(&mut warm, &warm_names)),
    };
    if cold_defs != warm_defs {
        let at = (cold_defs.iter().zip(&warm_defs))
            .position(|(x, y)| x != y)
            .unwrap_or(0);
        let (x, y) = (cold_defs.get(at), warm_defs.get(at));
        panic!(
            "a definition differs:\ncold: {}\nwarm: {}",
            without_positions(x.map_or("", |s| s)),
            without_positions(y.map_or("", |s| s))
        );
    }
    let (mut a, mut b) = (canonical(cold), canonical(warm));
    if !spans {
        a = with_names(&a, &cold_names);
        b = with_names(&b, &warm_names);
    }
    if !spans {
        // The rest (the definitions are compared above): maps keyed by position sort otherwise
        // once positions are left out, so as sorted lines.
        let lines = |t: &str| -> String {
            let mut v: Vec<&str> = t.lines().collect();
            v.sort_unstable();
            v.join("\n")
        };
        (a, b) = (lines(&without_positions(&a)), lines(&without_positions(&b)));
    }
    if a != b {
        let line = (a.lines().zip(b.lines()))
            .position(|(x, y)| x != y)
            .unwrap_or(0);
        let show = |t: &str| {
            t.lines()
                .skip(line.saturating_sub(3))
                .take(20)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let (x, y): (
            std::collections::BTreeSet<&str>,
            std::collections::BTreeSet<&str>,
        ) = (a.lines().collect(), b.lines().collect());
        let only_cold: Vec<_> = x.difference(&y).take(5).collect();
        let only_warm: Vec<_> = y.difference(&x).take(5).collect();
        panic!("the reload differs at line {line} ({} against {} lines); only cold: {only_cold:#?}; only warm: {only_warm:#?}\ncold:\n{}\nwarm:\n{}", a.lines().count(), b.lines().count(), show(&a), show(&b));
    }
}

#[test]
fn a_reload_of_an_edited_message_gives_the_edited_program() {
    // The same length: every other span stays where it was.
    assert_warm_reload_matches(&BODIES.replace("bad ${text}", "BAD ${text}"), &["parse"]);
}

#[test]
fn a_reload_of_an_edited_result_gives_the_edited_program() {
    assert_warm_reload_matches(&BODIES.replace("return n;", "return 7;"), &["parse"]);
}

#[test]
fn a_reload_of_an_edit_inside_a_closure_gives_the_edited_program() {
    assert_warm_reload_matches(&BODIES.replace("sum += k;", "sum -= k;"), &["total"]);
}

/// [`BODIES`] with `main` first, so that `total` is the last definition: an edit of its length
/// moves nothing.
fn main_first() -> String {
    let at = BODIES.find("function main()").expect("main");
    format!("{}{}", &BODIES[at..], &BODIES[..at])
}

#[test]
fn a_reload_of_an_edit_adding_a_closure_gives_the_edited_program() {
    let base = main_first();
    let edited = base.replace(
        "return sum + m.size;",
        "const f = (x: number) => x * 2; return f(sum) + m.size;",
    );
    assert_warm_reload_from(&base, &edited, &["total"], false);
}

#[test]
fn a_reload_of_a_longer_edit_of_the_last_definition_gives_the_edited_program() {
    let base = main_first();
    let edited = base.replace("let sum = 0;", "let sum = 0 + 0 * 1;");
    assert_warm_reload_from(&base, &edited, &["total"], true);
}

#[test]
fn a_reload_of_a_longer_edit_moving_later_definitions_is_refused() {
    // The definitions after `parse` would keep their old positions: the cold check.
    let edited = BODIES.replace("bad ${text}", "not a number: ${text}");
    let (_, kept) = program_and_kept(BODIES);
    let l = load_src(&edited);
    let names = [("main".to_string(), "parse".to_string())];
    let why =
        (kept.reload(&l.modules, l.root, &names, CheckOptions::default())).expect_err("refused");
    assert!(why.contains("moves other definitions"), "{why}");
}

#[test]
fn a_reload_of_an_edited_method_and_constructor_gives_the_edited_program() {
    let edited =
        (BODIES.replace("this.n += by;", "this.n -= by;")).replace("this.n = 0;", "this.n = 5;");
    assert_warm_reload_matches(&edited, &["Counter.constructor", "Counter.bump"]);
}

#[test]
fn a_reload_of_an_edit_changing_an_inferred_result_falls_back_or_matches() {
    // `total`'s result is inferred: returning a string changes its interface, which callers'
    // checks read. The reload must not give a program the cold check would not.
    let edited = BODIES.replace("return sum + m.size;", "return `${sum}`;");
    let (_, kept) = program_and_kept(BODIES);
    let l = load_src(&edited);
    let names = vec![("main".to_string(), "total".to_string())];
    if let Ok((warm, _)) = kept.reload(&l.modules, l.root, &names, CheckOptions::default()) {
        let (cold, _) = program_and_kept(&edited);
        assert_eq!(canonical(cold), canonical(warm));
    }
}

#[test]
fn a_reload_of_an_unknown_function_is_refused() {
    let (_, kept) = program_and_kept(BODIES);
    let l = load_src(BODIES);
    for (m, f) in [
        ("main", "nothing"),
        ("nowhere", "parse"),
        ("main", "Counter.gone"),
    ] {
        let names = vec![(m.to_string(), f.to_string())];
        assert!(kept
            .reload(&l.modules, l.root, &names, CheckOptions::default())
            .is_err());
    }
}

/// What each definition and type id of `p` stands for: a definition by its name, a type by its
/// kind, with the ids inside named in turn.
fn id_names(p: &velt_sema::hir::Program) -> (Vec<String>, Vec<String>) {
    let defs: Vec<String> = (0..p.defs.len())
        .map(|i| match p.def(velt_sema::hir::DefId(i as u32)) {
            velt_sema::hir::Def::Fn(f) => format!("fn {}", f.name),
            other => format!("{other:?}").chars().take(60).collect(),
        })
        .collect();
    let mut tys: Vec<String> = vec![];
    for i in 0..p.types.len() {
        let kind = format!("{:?}", p.types.kind(velt_sema::hir::TyId(i as u32)));
        tys.push(replace_ids(&kind, "TyId(", &|n| {
            tys.get(n).cloned().unwrap_or_else(|| format!("ty{n}"))
        }));
    }
    let tys = tys
        .iter()
        .map(|t| replace_ids(t, "DefId(", &|n| defs.get(n).cloned().unwrap_or_default()))
        .collect();
    (defs, tys)
}

/// `text` with every `DefId(n)` and `TyId(n)` replaced by what it stands for (`id_names`).
fn with_names(text: &str, (defs, tys): &(Vec<String>, Vec<String>)) -> String {
    let t = replace_ids(text, "DefId(", &|n| {
        defs.get(n).cloned().unwrap_or_default()
    });
    replace_ids(&t, "TyId(", &|n| tys.get(n).cloned().unwrap_or_default())
}

/// `text` with each `<open>n)` (whitespace allowed around `n`, as `{:#?}` prints it) replaced
/// by `name(n)`.
fn replace_ids(text: &str, open: &str, name: &dyn Fn(usize) -> String) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(open) {
        out.push_str(&rest[..at]);
        let after = &rest[at + open.len()..];
        let digits: String = after
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let close = after.find(')');
        match (digits.parse::<usize>(), close) {
            (Ok(n), Some(c)) => {
                out.push('<');
                out.push_str(&name(n));
                out.push('>');
                rest = &after[c + 1..];
            }
            _ => {
                out.push_str(open);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `text` without source positions (`lo: n, hi: m`, on one line or as `{:#?}` prints them).
fn without_positions(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("lo: ") && !l.trim_start().starts_with("hi: "))
        .collect();
    let mut out = String::new();
    for l in lines {
        let mut l = l.to_string();
        while let Some(at) = l.find("lo: ") {
            let end = l[at..].find('}').map(|e| at + e).unwrap_or(l.len());
            l.replace_range(at..end, "");
        }
        out.push_str(&l);
        out.push('\n');
    }
    out
}

/// Whether a function casts to the type of one of its parameters decides what the function it gives
/// back throws (`throws::wrappers`), which its callers' checks read.
#[test]
fn a_reload_of_an_edit_adding_a_wrapper_s_cast_is_refused() {
    let base = "function main(): void {\n  console.log(same((n: number) => n)(1));\n}\nfunction same<T extends (...a: any[]) => any>(f: T): T {\n  const g: any = (...a: any[]) => f(...a);\n  return f     ;\n}\n";
    let edited = base.replace("return f     ;", "return g as T;");
    assert_eq!(base.len(), edited.len());
    let (_, kept) = program_and_kept(base);
    let l = load_src(&edited);
    let names = vec![("main".to_string(), "same".to_string())];
    let e =
        (kept.reload(&l.modules, l.root, &names, CheckOptions::default())).expect_err("refused");
    assert!(e.contains("returns or throws"), "{e}");
}

/// So does giving back a value of type `any` as that type, which only the types tell
/// (`throws::wrappers::found`).
#[test]
fn a_reload_of_an_edit_giving_back_an_any_as_a_wrapper_is_refused() {
    let base = "const held = new Map<string, any>();\nfunction main(): void {\n  console.log(same((n: number) => n)(1));\n}\nfunction same<T extends (...a: any[]) => any>(f: T): T {\n  return f            ;\n}\n";
    let edited = base.replace("return f            ;", "return held.get(\"x\");");
    assert_eq!(base.len(), edited.len());
    let (_, kept) = program_and_kept(base);
    let l = load_src(&edited);
    let names = vec![("main".to_string(), "same".to_string())];
    let e =
        (kept.reload(&l.modules, l.root, &names, CheckOptions::default())).expect_err("refused");
    assert!(e.contains("returns or throws"), "{e}");
}

/// Whether `"tag" in it` asks more of an object than its type tells depends on the program's views
/// (`view_refusal/early.rs`), and a reload doesn't check its function again when another one brings
/// the first view: the cold check then decides. An edit beside views the kept check knew is warm.
#[test]
fn a_reload_of_an_edit_bringing_the_first_view_is_refused() {
    let has = "(it as unknown as Tagged).tag = \"t\";";
    let views = format!(
        "interface Named {{ name(): string }}\ninterface Tagged {{ tag?: string }}\n\
         const p: any = new Proxy({{}} as any, {{ get: () => 3 }});\n\
         const it: Named = {{ name(): string {{ return \"i\"; }} }};\n\
         function asks(): boolean {{ return \"tag\" in it; }}\n\
         function other(): number {{ try {{ {has} }} catch {{ }} return 1; }}\n\
         function main(): void {{ console.log(other(), asks(), p.q); }}\n"
    );
    let base = views.replace(has, &" ".repeat(has.len()));
    let (_, kept) = program_and_kept(&base);
    let l = load_src(&views);
    let names = vec![("main".to_string(), "other".to_string())];
    // For the std code views need, or the answer about views itself, whichever is looked at first.
    let reload = kept.reload(&l.modules, l.root, &names, CheckOptions::default());
    assert!(
        reload.is_err(),
        "a reload over a body checked without views"
    );
    assert_warm_reload_from(
        &views,
        &views.replace("return 1;", "return 2;"),
        &["other"],
        true,
    );
}

/// Whether the program writes a `[Symbol.toStringTag]` decides what a `toString` of an `any` calls,
/// also in the functions an edit leaves as they are: one that writes the first is checked whole,
/// whichever way it names the symbol.
#[test]
fn a_reload_of_an_edit_writing_the_first_string_tag_is_refused() {
    let base = |line: &str| {
        format!(
            "function main(): void {{\n  const o = made(1);\n  console.log(o.toString());\n}}\n\
             function made(n: number): any {{\n  const o: any = {{ n }};\n  {line:<64}\n  return o;\n}}\n"
        )
    };
    let (_, kept) = program_and_kept(&base("o.other = 1;"));
    let reload = |line: &str| {
        let l = load_src(&base(line));
        let names = vec![("main".to_string(), "made".to_string())];
        kept.reload(&l.modules, l.root, &names, CheckOptions::default())
            .map(|_| ())
    };
    assert_eq!(reload("o.another = 1;"), Ok(()));
    for line in [
        "o[Symbol.toStringTag] = \"T\";",
        "o.held = { [Symbol.toStringTag]: \"T\" };",
        "Object.defineProperty(o, Symbol.toStringTag, { value: \"T\" });",
        "const k = Symbol.toStringTag; o[k] = \"T\";",
        "Reflect.set(o, Symbol.toStringTag, \"T\");",
        "const S: any = Symbol; o[S.toStringTag] = \"T\";",
    ] {
        assert!(reload(line).is_err(), "not refused: {line}");
    }
    // The name alone counts as one, though no scan of the source tells it apart.
    let why = reload("o.toStringTag = \"T\";").expect_err("refused");
    assert!(why.contains("first `[Symbol.toStringTag]`"), "{why}");
}
