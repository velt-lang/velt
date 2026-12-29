//! The exits errors take out of a function share the drops they run (lower/error_exits.rs), and a
//! routed read of a proxy's field is a call (`Glue::ProxyGetTry`): the code of a literal whose
//! every field may throw grows with the number of fields, not with its square. They share the
//! `finally` blocks on the way too.

use super::*;

/// The number of statements and blocks of `over`, a literal of `n` fields.
fn size(n: usize, field: &str, prelude: &str) -> usize {
    let list = |f: &dyn Fn(usize) -> String| (0..n).map(f).collect::<Vec<_>>().join(", ");
    let src = format!(
        "type S = {{ {} }};\n{prelude}\n\
         function over(a: S, b: S, at: number): S {{\n  return {{ {} }};\n}}\n\
         try {{ console.log(over(base as S, base as S, 1)); }} \
         catch (e) {{ console.log((e as Error).message); }}\n",
        list(&|i| format!("f{i}?: string")),
        list(&|i| format!("f{i}: {}", field.replace('#', &i.to_string()))),
    );
    let v = lower_src(&src);
    let f = user_fn(&v, "over");
    f.blocks.iter().map(|b| b.stmts.len() + 1).sum()
}

/// Asserts that eight fields more cost the same after 8 fields as after 24, and at most `each`
/// statements and blocks a field.
fn assert_linear(field: &str, prelude: &str, each: usize) {
    let s = [8, 16, 24, 32].map(|n| size(n, field, prelude));
    let (first, last) = (s[1] - s[0], s[3] - s[2]);
    assert!(
        last <= 8 * each,
        "{field}: a field costs {} statements and blocks",
        last / 8
    );
    assert!(
        last <= first + first / 10,
        "{field}: the code of 8, 16, 24 and 32 fields is {s:?}"
    );
}

#[test]
fn a_literal_of_calls_that_throw_grows_with_its_fields() {
    let may = "const base: any = {};\n\
        function may(at: number, n: number): string {\n\
          if (at === n) { throw new Error(\"step\" + n); }\n  return \"s\" + n;\n}";
    assert_linear("may(at, #)", may, 20);
}

#[test]
fn a_literal_of_reads_through_a_proxy_grows_with_its_fields() {
    let proxy = "const base: any = new Proxy({ f1: \"x\" } as any, {\n\
          get(t: any, k: any, r: any): any { \
          if (k === \"f2\") { throw new Error(\"boom\"); } return Reflect.get(t, k, r); } });";
    assert_linear("b.f# ?? a.f#", proxy, 120);
}

#[test]
fn a_routed_read_of_a_proxy_is_a_call() {
    let src = "interface P { name: string; }\n\
        const p: any = new Proxy({ name: \"n\" } as any, {\n\
          get(t: any, k: any, r: any): any { throw new Error(\"boom\"); } });\n\
        function show(p: P): string { return p.name; }\n\
        try { console.log(show(p as P)); } catch (e) { console.log((e as Error).message); }\n";
    let v = lower_src(src);
    let called: Vec<&str> = (user_fn(&v, "show").blocks.iter())
        .filter_map(|b| match &b.term {
            crate::vir::Terminator::Call {
                callee: crate::vir::Callee::Func(f),
                ..
            } => Some(v.funcs[f.0 as usize].symbol.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        called.iter().any(|s| s.starts_with("_Gproxygettry_")),
        "`show` calls {called:?}"
    );
}

/// The function `f` of `v` calls these, by symbol.
fn calls_of<'v>(v: &'v crate::vir::Program, f: &crate::vir::Function) -> Vec<&'v str> {
    (f.blocks.iter())
        .filter_map(|b| match &b.term {
            crate::vir::Terminator::Call {
                callee: crate::vir::Callee::Func(f),
                ..
            } => Some(v.funcs[f.0 as usize].symbol.as_str()),
            _ => None,
        })
        .collect()
}

/// Std's method tests a record for a view of a proxy and hands on what the trap throws: where the
/// program reads there is the call of the method alone, also in a program whose records may have
/// accessors.
#[test]
fn a_read_of_a_record_that_may_be_a_proxy_is_one_call() {
    let accessor = "const own: any = { get c(): any { return 1; } };\nconsole.log(read(own));\n";
    for more in ["", accessor] {
        let src = format!(
            "const p: any = new Proxy({{ a: 1 }} as any, {{\n\
               get(t: any, k: any, r: any): any {{ throw new Error(\"boom\"); }} }});\n\
             function read(r: Record<string, any>): any {{ return r.a; }}\n\
             try {{ console.log(read(p)); }} catch (e) {{ console.log(e.message); }}\n{more}"
        );
        let v = lower_src(&src);
        let read = calls_of(&v, user_fn(&v, "read"));
        let of = |calls: &[&str], what: &str| calls.iter().any(|s| s.contains(what));
        assert!(of(&read, "recordGet"), "`read` calls {read:?}");
        for once_more in ["_Gproxygettry_", "recordGetKeyProxy"] {
            assert!(!of(&read, once_more), "`read` calls {read:?}");
        }
        let trap = |f: &&crate::vir::Function| of(&calls_of(&v, f), "_Gproxygettry_");
        let methods = v.funcs.iter().filter(|f| f.symbol.contains("recordGet"));
        assert!(methods.filter(trap).count() > 0, "no method calls the trap");
    }
}

/// How often `over`, a function with the body `body`, calls `mark`.
fn marks(body: &str) -> usize {
    let src = format!(
        "function may(n: number): number {{ if (n > 90) throw new Error(\"big\"); return n; }}\n\
         function mark(): void {{ console.log(\"in\"); }}\n\
         function over(n: number): number {{\n{body}\n  return 0;\n}}\nconsole.log(over(1));\n"
    );
    let v = lower_src(&src);
    let calls = user_fn(&v, "over").blocks.iter().filter(|b| match &b.term {
        crate::vir::Terminator::Call {
            callee: crate::vir::Callee::Func(f),
            ..
        } => v.funcs[f.0 as usize].symbol.contains("mark"),
        _ => false,
    });
    calls.count()
}

/// One copy where the `try` ends, and one per kind of exit: not one per call that may throw.
#[test]
fn a_finally_block_is_lowered_once_per_kind_of_exit() {
    let calls = "may(n);".repeat(9);
    assert_eq!(
        marks(&format!("try {{ {calls} }} finally {{ mark(); }}")),
        2
    );
    let returns = "if (may(n) === 5) return n;".repeat(9);
    assert_eq!(
        marks(&format!("try {{ {returns} }} finally {{ mark(); }}")),
        3
    );
    let jumps = "if (may(n) === 5) continue; if (n === 6) break;".repeat(9);
    let each = format!("for (let i = 0; i < n; i++) {{ try {{ {jumps} }} finally {{ mark(); }} }}");
    assert_eq!(marks(&each), 4);
}

/// The innermost of `finally` blocks in one another, each reached by nine calls that may throw.
#[test]
fn nested_finally_blocks_do_not_multiply_by_the_calls() {
    let calls = "may(n);".repeat(9);
    let nested = |depth: usize| {
        let inner = (0..depth).fold("mark();".to_string(), |inner, _| {
            format!("try {{ {calls} }} finally {{ {calls} {inner} }}")
        });
        marks(&inner)
    };
    assert_eq!([1, 2, 3, 4].map(nested), [2, 4, 8, 16]);
}

/// The number of statements and blocks of the state machine of `body`, `n` lines of `line` with
/// `#` for the number of each, in the async function or generator that `head` starts.
fn machine_size(n: usize, (head, name): (&str, &str), line: &str, main: &str) -> usize {
    let body: String = (0..n).map(|i| line.replace('#', &i.to_string())).collect();
    let v = lower_src(&format!(
        "async function one(n: number): Promise<number> {{ await yieldNow(); return n; }}\n\
         {head} {{\n{body}}}\n{main}\n"
    ));
    let named = |s: &str| s.contains(name) && s.contains('$');
    let sizes = (v.funcs.iter().filter(|f| named(&f.symbol)))
        .map(|f| f.blocks.iter().map(|b| b.stmts.len() + 1).sum::<usize>());
    sizes.max().expect("no state machine")
}

/// A value alive at each `await` or `yield` after it is dropped there when the function is
/// cancelled or the generator closed: those drops are shared, not written out at each.
#[test]
fn a_state_machine_grows_with_the_values_alive() {
    let machines = [
        (
            ("async function many(): Promise<void>", "4many"),
            "  const a# = [\"s\"]; await one(a#.length);\n",
            "await many();",
        ),
        (
            ("function* many(): Generator<number>", "4many"),
            "  const a# = [\"s\"]; yield a#.length;\n",
            "for (const x of many()) console.log(x);",
        ),
    ];
    for (head, line, main) in machines {
        let s = [8, 16, 24, 32].map(|n| machine_size(n, head, line, main));
        let (first, last) = (s[1] - s[0], s[3] - s[2]);
        assert!(
            last <= first + first / 10,
            "{}: the code of 8, 16, 24 and 32 lines is {s:?}",
            head.0
        );
    }
}
