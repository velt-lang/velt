//! The exits errors take out of a function share the drops they run (lower/error_exits.rs), and a
//! routed read of a proxy's field is a call (`Glue::ProxyGetTry`): the code of a literal whose
//! every field may throw grows with the number of fields, not with its square.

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
