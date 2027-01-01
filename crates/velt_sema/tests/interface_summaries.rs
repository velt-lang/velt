//! Interface summaries (`velt_sema::interface`): two versions of a program that differ in one
//! function's body have the same summaries, except where the edit changes what other code
//! observes of that function or a program-wide fact.

mod common;

use common::programs::ok_src;
use velt_sema::hir::Def;
use velt_sema::interface::{is_closure_of, plainly_same, Change, Summary, MARKS};

/// The changes from the program `before` to the program `after`; two that are plainly the same have
/// none.
fn changes(before: &str, after: &str) -> Vec<Change> {
    let (before, after) = (ok_src(before), ok_src(after));
    let found = Summary::of(&before).changes(&Summary::of(&after));
    let plainly = plainly_same(&before, &after);
    assert!(!plainly || found.is_empty(), "plainly the same: {found:?}");
    found
}

fn changed_fn(name: &str) -> Change {
    Change::Fn(name.to_string())
}

#[test]
fn the_same_program_has_the_same_summary() {
    let src = "function f(xs: i64[]): i64 { return xs.length; }
               function main() { console.log(f([1, 2])); }";
    assert_eq!(changes(src, src), vec![]);
}

#[test]
fn a_body_edit_that_keeps_the_interface_changes_nothing() {
    // The edit makes types the other version doesn't have (a tuple, an array of them, a map
    // instance) before `g` is checked: their type ids move, the summaries don't.
    let main = "function main() { const m = new Map<string, i64>(); m.set(\"a\", 1);
                  console.log(g(f(m.size)), h(2)); }";
    let before = format!(
        "function f(n: i64): string {{ return `${{n}}`; }}
         function g(s: string): i64 {{ return s.length; }}
         function h(n: i64) {{ const t: [string, boolean, i64] = [\"a\", n > 0, n]; return t; }}
         {main}"
    );
    let after = format!(
        "function f(n: i64): string {{
           const m = new Map<string, [i64, boolean]>();
           m.set(\"a\", [n, true]);
           const t: [boolean, i64] = [false, m.size];
           return `${{n}} ${{t[1]}}`;
         }}
         function g(s: string): i64 {{ return s.length; }}
         function h(n: i64) {{ const t: [string, boolean, i64] = [\"a\", n > 0, n]; return t; }}
         {main}"
    );
    assert_eq!(changes(&before, &after), vec![]);
}

/// Edits of what a body says that make no type: known without a summary (`interface/same.rs`), also where
/// the text's length moves every place after it (a default's, an object type's, a closure's).
#[test]
fn an_edit_of_a_literal_is_plainly_the_same() {
    let program = |text: &str, step: &str| {
        format!(
            "class P {{ x: number = 0; get twice(): number {{ return this.x * 2; }} }}
             enum E {{ A, B }}
             interface Named {{ name(): string }}
             class Q implements Named {{ name(): string {{ return \"{text}\"; }} }}
             function step(p: P): void {{ p.x += {step}; }}
             function by(n: number, times = 2): {{ all: number }} {{ return {{ all: n * times }}; }}
             function main() {{
               const p = new P();
               const more = (n: number, of = 3): number => n * of + p.x;
               step(p);
               const named: Named = new Q();
               console.log(p.twice, by(1).all, more(1), named.name(), E.B);
             }}"
        )
    };
    let was = ok_src(&program("a", "1"));
    for (text, step) in [
        ("a", "1"),
        ("a", "2"),
        ("a longer text", "1"),
        ("a", "1000 / 8"),
    ] {
        let now = ok_src(&program(text, step));
        assert!(plainly_same(&was, &now), "{text}, {step}");
        assert_eq!(Summary::of(&was).changes(&Summary::of(&now)), vec![]);
    }
    // And what others see of a function isn't.
    for (from, to) in [
        ("times = 2", "times: number"),
        ("p.x +=", "p.x = p.twice +"),
        ("by(1)", "by(1, 2)"),
    ] {
        let text = program("a", "1");
        assert!(text.contains(from), "{from}");
        let now = text
            .replace(from, to)
            .replace("times: number", "times?: number");
        let now = match from {
            "times = 2" => now.replace("n * times", "n * (times ?? 2)"),
            _ => now,
        };
        let found = changes(&text, &now);
        assert_eq!(from == "times = 2", !found.is_empty(), "{from}: {found:?}");
    }
}

#[test]
fn reaching_more_of_std_is_a_program_wide_change() {
    let before = "function f(n: i64): string { return `${n}`; }
                  function main() { console.log(f(1)); }";
    let after = "function f(n: i64): string { const m = new Map<string, i64>(); m.set(\"a\", n);
                   return `${m.size}`; }
                 function main() { console.log(f(1)); }";
    let found = changes(before, after);
    assert!(found.contains(&Change::Fact("reached std")), "{found:?}");
    // Newly checked std functions are part of the fact, not listed one by one (with their
    // closures). Functions checked in both versions may still change: whether a callback is
    // lock-free depends on all the code the program reaches.
    let listed = |name: &str| {
        found
            .iter()
            .any(|c| matches!(c, Change::Fn(n) if n.starts_with(name)))
    };
    assert!(!listed("std/prelude/map::Map.set"), "{found:?}");
    assert!(!listed("std/lang/map/"), "{found:?}");
}

#[test]
fn an_inferred_return_type_is_part_of_the_interface() {
    // `main` prints the same in both versions: printing a number and a string reach
    // different std hooks, which is another change.
    let before = "function f() { return 1; }
                  function main() { f(); console.log(\"x\"); }";
    let after = "function f() { return \"one\"; }
                 function main() { f(); console.log(\"x\"); }";
    assert_eq!(changes(before, after), vec![changed_fn("f")]);
}

#[test]
fn modifying_a_parameter_is_part_of_the_interface() {
    let before = "function f(xs: i64[]) { console.log(xs.length); }
                  function main() { const xs: i64[] = [1]; f(xs); console.log(xs); }";
    let after = "function f(xs: i64[]) { xs.push(2); }
                 function main() { const xs: i64[] = [1]; f(xs); console.log(xs); }";
    assert!(changes(before, after).contains(&changed_fn("f")));
}

#[test]
fn the_error_set_is_part_of_the_interface() {
    let before = "function f(n: i64): i64 { return n; }
                  function main() { try { console.log(f(1)); } catch (e) { console.log(e); } }";
    let after = "function f(n: i64): i64 { if (n > 0) { throw new Error(\"no\"); } return n; }
                 function main() { try { console.log(f(1)); } catch (e) { console.log(e); } }";
    assert!(changes(before, after).contains(&changed_fn("f")));
}

#[test]
fn assigning_a_field_in_a_body_changes_the_marks() {
    let before = "class P { x: i64 = 0; }
                  function f(p: P) { console.log(p.x); }
                  function main() { const p = new P(); f(p); }";
    let after = "class P { x: i64 = 0; }
                 function f(p: P) { p.x = 1; console.log(p.x); }
                 function main() { const p = new P(); f(p); }";
    let found = changes(before, after);
    assert!(found.contains(&Change::Fact(MARKS)), "{found:?}");
}

#[test]
fn a_hook_that_starts_writing_changes_the_marks() {
    // `C.toString` starts writing `this`: converting a `C` may write it now (`code_written`), so
    // `show<C>`, which converts its `T` (`runs_code` before and after), loses its param's
    // read-only mark (#4475). Only the hook's body changed: the types' marks carry the change.
    // `bump` assigns the field in both, so that only the hook's `this` moves.
    let rest = "function show<T>(q: T): number { return `${q}`.length; }
                function main() { const c = new C(); c.bump(); console.log(show(c)); }";
    let class = |hook: &str| {
        format!(
            "class C {{ n: i64 = 0; bump(): void {{ this.n = this.n + 1; }}
                       toString(): string {{ {hook}return \"c\" + this.n; }} }}\n{rest}"
        )
    };
    let (before, after) = (class(""), class("this.bump(); "));
    let found = changes(&before, &after);
    assert!(found.contains(&Change::Fact(MARKS)), "{found:?}");
    // No other function's summary moves (std's generic ones included): the fact carries it.
    let fns: Vec<_> = (found.iter())
        .filter(|c| **c != Change::Fact(MARKS))
        .collect();
    assert_eq!(fns, vec![&changed_fn("C.toString")]);
}

#[test]
fn a_closure_added_to_a_body_is_that_functions_own() {
    let before = "function f(xs: i64[]): i64 { return xs[0] + xs[1]; }
                  function main() { console.log(f([1, 2])); }";
    let after = "function f(xs: i64[]): i64 { const add = (a: i64, b: i64): i64 => a + b;
                   return add(xs[0], xs[1]); }
                 function main() { console.log(f([1, 2])); }";
    // The new closure, and that `f`, which calls a function value now, may throw, and so may `main`,
    // which calls it.
    let found = changes(before, after);
    let fns = found.iter().filter(|c| matches!(c, Change::Fn(_)));
    let expected = ["f", "f::{closure#0}", "main"].map(changed_fn);
    assert_eq!(fns.cloned().collect::<Vec<_>>(), expected);
}

#[test]
fn a_closure_type_in_a_signature_is_named_not_numbered() {
    // `f`'s new closure is defined before `mk`'s: `mk`'s closure moves to another `DefId`.
    let rest = "function mk() { const k = 2; return (x: i64): i64 => x * k; }
                function main() { console.log(f([1, 2]), mk()(3)); }";
    let before = format!("function f(xs: i64[]): i64 {{ return xs[0]; }}\n{rest}");
    let after = format!(
        "function f(xs: i64[]): i64 {{ const g = (i: i64): i64 => xs[i]; return g(0); }}\n{rest}"
    );
    let found = changes(&before, &after);
    // `f` calls a function value now, which may throw.
    assert_eq!(found, ["f", "f::{closure#0}"].map(changed_fn));
}

#[test]
fn closures_are_named_after_their_function() {
    assert!(is_closure_of("f::{closure#0}", "f"));
    assert!(is_closure_of("f::{closure#1}::{closure#0}", "f"));
    assert!(is_closure_of("std/fs::f::{closure#2}", "std/fs::f"));
    assert!(!is_closure_of("fg::{closure#0}", "f"));
    assert!(!is_closure_of("f", "f"));
}

#[test]
fn reading_a_member_of_an_any_changes_the_dynamic_tables() {
    let main = "function main() { f(1); }";
    let before = format!("function f(x: any) {{ console.log(x); }}\n{main}");
    let after = format!("function f(x: any) {{ console.log(x.a); }}\n{main}");
    // The `any` tables' member slots call every live class's methods by name, so std methods
    // only a call reached before are checked now (lazy_std `live_methods.rs`, #3580). None of
    // them makes a type the program didn't have: `Date`, whose texts do, isn't live in a program
    // that makes none (#4204). What an `any` can hold (`Program::any_held`) is told by the members
    // too, and is no fact of its own: what can throw is asked with it, and its answers are compared.
    // The member may be an error's `cause` (`noteStdUse("errorCause")`), so the block that keeps it
    // is in the errors' constructors now: how they take their options is told by what it calls.
    let mut found = changes(&before, &after);
    found.retain(|c| !matches!(c, Change::Fn(f) if f.starts_with("std/prelude/errors::")));
    assert_eq!(
        found,
        vec![Change::Fact("reached std"), Change::Made("dynamic members")]
    );
    let held = |src: &str| ok_src(src).any_held.map(|types| types.len());
    assert!(held(&before) < held(&after));
}

#[test]
fn a_closure_that_starts_assigning_what_it_captured_changes_its_capture_mode() {
    let main = "function main() { f(); }";
    let before =
        format!("function f() {{ let n = 0; const g = (): i64 => n; console.log(g()); }}\n{main}");
    let after = format!(
        "function f() {{ let n = 0; const g = (): i64 => {{ n += 1; return n; }}; console.log(g()); }}\n{main}"
    );
    assert_eq!(changes(&before, &after), vec![changed_fn("f::{closure#0}")]);
}

#[test]
fn a_write_through_a_shared_holder_makes_its_type_counted() {
    // `unused` shares an `Inner` held in an `Outer`, so the write in `main` that may replace
    // the holder is accepted, and lowering counts `Inner` (golden
    // lang/assign_target_shared_holder_unused).
    let held = "type Inner = { v: number };
                type Outer = { inner: Inner };
                function unused(o: Outer): Inner { const k = o.inner; o.inner.v = 1; return k; }";
    let main = |write: &str| {
        format!(
            "{held}
             function main() {{
               const o: Outer = {{ inner: {{ v: 0 }} }};
               const g = (): number => {{ o.inner = {{ v: 100 }}; return 13; }};
               {write}
             }}"
        )
    };
    let before = main("o.inner.v = 13; console.log(o.inner.v, g());");
    let after = main("o.inner.v = g(); console.log(o.inner.v);");
    assert_eq!(
        changes(&before, &after),
        vec![Change::Fact("counted types")]
    );
}

#[test]
fn reading_import_meta_adds_to_the_module_state() {
    let main = "function main() { f(); }";
    let before = format!("function f() {{ console.log(1); }}\n{main}");
    let after = format!("function f() {{ console.log(import.meta.url.length > 0); }}\n{main}");
    let found = changes(&before, &after);
    assert!(found.contains(&Change::Fact("module state")), "{found:?}");
    // `std/lang/import_meta` is loaded only for the second version: its functions are part of
    // the reached std, not listed one by one.
    assert!(found.contains(&Change::Fact("reached std")), "{found:?}");
    assert!(
        !found.iter().any(|c| matches!(c, Change::Fn(_))),
        "{found:?}"
    );
}

#[test]
fn a_callback_that_reaches_a_member_of_an_any_is_no_longer_lock_free() {
    // `twice` has properties (`setup`), so the module lock is taken around callbacks that may
    // reach them (lang_lock_free_callbacks.rs). Only the closure's lock-free mark changes.
    let program = |call: &str| {
        format!(
            "class Plain {{ n: number = 0; f: any = null; }}
             function readK(x: any): number {{ return x.k; }}
             function twice(n: number): number {{ return n * 2; }}
             function setup() {{ const d0: any = twice; d0.k = 1; }}
             function f(m: shared<Mutex<Plain>>) {{ m.with((b) => {{ b.n += {call}; }}); }}
             function main() {{ setup(); f(shared(new Mutex(new Plain()))); }}"
        )
    };
    let found = changes(&program("twice(1)"), &program("readK(b.f)"));
    assert_eq!(found, vec![changed_fn("f::{closure#0}")]);
}

#[test]
fn a_decorator_in_a_body_changes_the_decorators() {
    let dec = "declare decorator function mark(): FunctionDecorator;";
    let program = |mark: &str| {
        format!(
            "{dec}
             function f() {{ {mark} function g(): i64 {{ return 1; }} console.log(g()); }}
             function main() {{ f(); }}"
        )
    };
    assert_eq!(
        changes(&program(""), &program("@mark")),
        vec![Change::Fact("decorators")]
    );
}

#[test]
fn functions_of_the_same_name_are_all_compared() {
    // Names are unique, but one built from display text could repeat: a change of the first of
    // two functions of one name must not be hidden by the second.
    let src = "function f(): i64 { return 1; }
               function main() { console.log(f()); }";
    let with_twin = |change_first: bool| {
        let mut p = ok_src(src);
        let i = (p.defs.iter())
            .position(|d| matches!(d, Def::Fn(f) if f.name == "f"))
            .expect("f");
        let twin = p.defs[i].clone();
        if change_first {
            let Some(Def::Fn(f)) = p.defs.get_mut(i) else {
                unreachable!()
            };
            f.is_async = true;
        }
        p.defs.push(twin);
        Summary::of(&p)
    };
    let found = with_twin(false).changes(&with_twin(true));
    assert_eq!(found, vec![changed_fn("f")]);
}

#[test]
fn storing_a_parameter_changes_its_pass_mode() {
    // Borrowed, then owned (moved into `keep`); the parameter is modified in neither.
    let cls = "class P { x: i64 = 0; }
               let keep: P[] = [];";
    let program = |body: &str| {
        format!("{cls}\nfunction f(p: P) {{ {body} }}\nfunction main() {{ f(new P()); }}")
    };
    let found = changes(&program("console.log(p.x);"), &program("keep.push(p);"));
    assert!(found.contains(&changed_fn("f")), "{found:?}");
}

#[test]
fn using_a_captured_variable_after_the_closure_makes_the_capture_share() {
    // The closure escapes either way (its capture is owned); used afterwards, the enclosing
    // variable is shared with it instead of moved into it.
    let program = |after: &str| {
        format!(
            "let fs: (() => i64)[] = [];
             function f() {{ const s = \"ab\"; const g = (): i64 => s.length; fs.push(g); {after} }}
             function main() {{ f(); }}"
        )
    };
    let found = changes(&program(""), &program("console.log(s);"));
    assert!(found.contains(&changed_fn("f::{closure#0}")), "{found:?}");
}

#[test]
fn a_std_module_loaded_for_one_version_only_is_reached_std() {
    // Even where lazy std checks every function of the new module, so the unchecked set
    // doesn't tell: the second version's unchecked set is made the first one's here.
    let main = "function main() { f(); }";
    // Both print a boolean: printing a number reaches other std hooks.
    let before = ok_src(&format!("function f() {{ console.log(1 > 0); }}\n{main}"));
    let mut after = ok_src(&format!(
        "function f() {{ console.log(import.meta.url.length > 0); }}\n{main}"
    ));
    // Lazy std leaves functions and module constants unchecked.
    let name = |p: &velt_sema::hir::Program, i: usize| match &p.defs[i] {
        Def::Fn(f) => Some(f.name.clone()),
        Def::Global(g) => Some(g.name.clone()),
        _ => None,
    };
    let unchecked: std::collections::HashSet<String> = (before.unchecked.iter())
        .filter_map(|d| name(&before, d.0 as usize))
        .collect();
    after.unchecked = (0..after.defs.len())
        .filter(|&i| name(&after, i).is_some_and(|n| unchecked.contains(&n)))
        .map(|i| velt_sema::hir::DefId(i as u32))
        .collect();
    let found = Summary::of(&before).changes(&Summary::of(&after));
    assert!(found.contains(&Change::Fact("reached std")), "{found:?}");
    assert!(
        !found.iter().any(|c| matches!(c, Change::Fn(_))),
        "{found:?}"
    );
}

#[test]
fn calling_a_generators_throw_changes_the_flags() {
    // `Program::generator_throw`: resume functions then handle an error thrown in at each yield.
    let program = |body: &str| {
        format!(
            "function* g(): Generator<number> {{ yield 1; }}
             function f() {{ const it = g(); {body} }}
             function main() {{ f(); }}"
        )
    };
    // Both print what they catch, so both reach the same std (`console.log`'s line breaking),
    // and both put an `Error` into an `any`, which may make a view (std's table of views).
    let before = program(
        "const err: any = new Error(\"x\"); try { it.next(); } catch (e) { console.log(e, err); }",
    );
    let after = program(
        "const err: any = new Error(\"x\"); try { it.throw(err); } catch (e) { console.log(e); }",
    );
    assert!(changes(&before, &after).contains(&Change::Fact("flags")));
}

#[test]
fn the_first_any_in_a_body_changes_the_flags() {
    // (`impl<T> any for T`, `Program::any_impl`, exists in every program: std uses `any`.)
    let main = "function main() { f(); }";
    let before = format!("function f() {{ const x = 1; console.log(x); }}\n{main}");
    let after = format!("function f() {{ const x: any = 1; console.log(x); }}\n{main}");
    let found = changes(&before, &after);
    // (In what they say of the hooks of std the program needs.)
    assert!(found.contains(&Change::News("flags")), "{found:?}");
}

/// A function that returns another object type than before is changed however deep and large the
/// difference is: a large part of an unnamed type isn't written out in its name, by which the
/// summary knows it (#7285).
#[test]
fn a_difference_deep_in_a_large_object_type_is_seen() {
    for fields in [5, 30, 45, 120, 450] {
        let many: String = (0..fields).map(|i| format!("f{i}: {i}, ")).collect();
        let with = |returned: &str| {
            format!(
                "const a = {{ p: {{ {many}z: 1 }} }};
                 const b = {{ p: {{ {many}z: \"s\" }} }};
                 function pick() {{ return {returned}; }}
                 function main() {{ console.log(pick().p.f0, a.p.f1, b.p.f1); }}"
            )
        };
        assert_eq!(changes(&with("a"), &with("a")), vec![], "{fields} fields");
        let found = changes(&with("a"), &with("b"));
        assert!(
            found.contains(&changed_fn("pick")),
            "{fields} fields: {found:?}"
        );
    }
}

/// The digest of a part left out ends where the type reaches itself, and is the same in every check.
#[test]
fn a_large_object_type_that_reaches_itself_gets_a_name() {
    let many: String = (0..45).map(|i| format!("f{i}: number; ")).collect();
    let with = |last: &str| {
        format!(
            "type Part = {{ {many}next: Part | null; list: Part[]; z: {last} }};
             function wrap(p: Part) {{ return {{ first: {{ p, more: [p] }}, n: 1 }}; }}
             function main() {{ console.log(wrap.name); }}"
        )
    };
    assert_eq!(changes(&with("number"), &with("number")), vec![]);
    let found = changes(&with("number"), &with("string"));
    assert!(found.contains(&changed_fn("wrap")), "{found:?}");
}

/// Nothing refers to what is left of a closure that is gone: neither its number, nor its type, nor the function
/// it was in, nor whether there is one says anything of the program.
#[test]
fn a_leftover_of_a_closure_says_nothing() {
    let with = |name: &str, gives: &str| {
        let src = format!("function f(n: i64): {gives} {{ throw new Error(`${{n}}`); }} function main() {{ f(1); }}");
        let mut p = ok_src(&src);
        let is_f = |d: &Def| matches!(d, Def::Fn(f) if f.name.ends_with("f") && f.name.len() < 8);
        let at = p.defs.iter().position(is_f);
        let Some(Def::Fn(f)) = at.and_then(|i| p.defs.get_mut(i)) else {
            panic!("no f");
        };
        f.name = name.to_string();
        Summary::of(&p)
    };
    let was = with("g::{taken out#7}", "i64");
    for (name, gives) in [
        ("g::{taken out#9}", "i64"),
        ("g::{taken out#7}", "string"),
        ("h::{taken out#7}", "i64"),
    ] {
        assert_eq!(was.changes(&with(name, gives)), vec![], "{name}: {gives}");
    }
    // A function with another name is compared by its type.
    let was = with("g::left", "i64");
    assert_eq!(
        was.changes(&with("g::left", "string")),
        [changed_fn("g::left")]
    );
}

/// The mark of such a leftover in a module's path is part of its functions' names.
#[test]
fn a_module_named_like_a_leftover_has_its_functions() {
    let with = |a: &str, b: &str| {
        let src = format!("function aa(): {a} {{ throw new Error(\"\"); }} function bb(): {b} {{ throw new Error(\"\"); }} function main() {{ aa(); bb(); }}");
        let mut p = ok_src(&src);
        for i in 0..p.defs.len() {
            let Some(Def::Fn(f)) = p.defs.get_mut(i) else {
                continue;
            };
            for name in ["aa", "bb"] {
                if f.name == name || f.name.ends_with(&format!("::{name}")) {
                    f.name = format!("part::{{taken out}}::{name}");
                }
            }
        }
        Summary::of(&p)
    };
    let changes = with("i64", "string").changes(&with("string", "i64"));
    let both = ["aa", "bb"].map(|f| changed_fn(&format!("part::{{taken out}}::{f}")));
    assert_eq!(changes, both);
    assert!(!changes.iter().any(|c| c.is_in(&["part"])));
}

/// A type only one version has, and one of std's that newly reached code assigns, say nothing of what the program
/// declares.
#[test]
fn what_only_one_version_has_is_told_apart() {
    let with = |body: &str| {
        format!(
            "class P {{ x: i64 = 0; }}
             function f(p: P, s: string): i64 {{ {body} return p.x; }}
             function main() {{ console.log(f(new P(), \"a\")); }}"
        )
    };
    let own = |body: &str| -> Vec<Change> {
        let found = changes(&with(""), &with(body));
        assert!(!found.is_empty(), "{body}");
        let edited = Change::Fn("f".into());
        (found
            .into_iter()
            .filter(|c| !c.is_undeclared() && *c != edited))
        .collect()
    };
    assert_eq!(
        own("const m = new Map<string, i64>(); m.set(s, 1);"),
        vec![]
    );
    assert_eq!(own("const o = { s, y: 1 }; o.y = 2;"), vec![]);
    assert_eq!(own("p.x = 1;"), vec![Change::Fact(MARKS)]);
}
