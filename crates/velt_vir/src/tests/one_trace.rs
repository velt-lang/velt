//! In a program whose weak maps have keys held as `object`, the walk of a value held as `any` or as
//! an interface compares its table with every function type an `any` holds. It is one function for
//! all dynamic types and one for all interfaces (lower/glue/trace.rs `trace_in_glue`): one for each
//! interface was an eighth of a large program's debug code before optimizing (#7196).

use super::std_src::check_src;

/// `n` interfaces whose values are kept in fields and held as `any`, and `n` function types held as
/// `any`, in a program with weak `object` keys.
fn interfaces(n: usize) -> String {
    let mut s = String::from("const keys = new WeakMap<object, any>();\n");
    for i in 0..n {
        s += &format!(
            "interface I{i} {{ m{i}(): number; }}\n\
             class C{i} implements I{i} {{\n  next: I{i} | null = null;\n  held: any = null;\n  \
             other: unknown = null;\n  m{i}(): number {{ return {i}; }}\n}}\n\
             interface P{i} {{ p{i}: number; }}\n\
             function fill{i}(): void {{\n  const c = new C{i}();\n  const same: I{i} = c;\n  \
             c.next = same;\n  c.other = same;\n  \
             c.held = (p: P{i}) => {{ c.next = same; return p.p{i}; }};\n  \
             keys.set(c, same);\n}}\nfill{i}();\n"
        );
    }
    s
}

#[test]
fn one_walk_serves_every_interface() {
    let hir = check_src(&interfaces(12));
    let program = crate::lower(&hir);
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let walks: Vec<&str> = (program.funcs.iter())
        .map(|f| f.symbol.as_str())
        .filter(|s| s.starts_with("_Gtrace"))
        .collect();
    let of = |name: &str| walks.iter().filter(|s| s.contains(name)).count();
    assert_eq!(of("_Gtracetabled_"), 1, "{walks:#?}");
    // `dyn I0` itself, and `unknown` and `any`: by length, as symbols spell types.
    let own = |t: &str| of(&format!("_Gtracein_{}{t}", t.len()));
    let each = (0..12).map(|i| own(&format!("dyn_20I{i}"))).sum::<usize>();
    assert_eq!(each, 0, "{walks:#?}");
    let dynamic = walks.iter().filter(|s| {
        s.starts_with("_Gtracein_")
            && s.contains("dyn_20std_2fprelude_2fdynamic")
            && !s.contains("Option")
    });
    assert_eq!(dynamic.count(), 1, "{walks:#?}");
}
