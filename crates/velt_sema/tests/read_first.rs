//! When a call through an `any` reads its member before the arguments (`Program::read_first`): a call that
//! needn't costs what it did.

mod common;

use common::programs::ok_src;
use velt_sema::hir::ReadFirst::{self, Given, Runs, Waits};

/// When `o.m(arg())` reads `m` first in a program with `code` beside it.
fn when(code: &str) -> Option<ReadFirst> {
    let p = ok_src(&format!(
        "const o: any = {{ m: (k: number): number => k + 1, n: 0 }};\nlet calls = 0;\n\
         function arg(): number {{ calls++; return calls; }}\n{code}\nconsole.log(o.m(arg()));\n"
    ));
    let mut of_m = p.read_first.iter().filter(|(n, _)| n == "m");
    of_m.next().map(|(_, when)| *when)
}

#[test]
fn a_member_is_read_first_only_where_an_argument_may_tell() {
    let f = "(k: number): number => k + 2";
    let class = "class Made { m: (k: number) => number; x = 0;";
    for (code, is) in [
        // Nothing writes one of that name, or only the code outside every function.
        (String::new(), None),
        ("o.n = 1;".into(), None),
        (format!("o.m = {f};"), Some(Waits)),
        (format!("if (calls > 5) {{ o[\"m\"] = {f}; }}"), Some(Waits)),
        // A constructor, to the object it makes, and to another.
        (
            format!("{class} constructor() {{ this.m = {f}; }} }}\nconst x: any = new Made();"),
            None,
        ),
        (
            format!("{class} constructor() {{ this.m = {f}; o.m = {f}; }} }}\nconst x: any = new Made();"),
            Some(Runs),
        ),
        // Code an argument may run.
        (
            format!("function swap(): void {{ o.m = {f}; }}\nswap();"),
            Some(Runs),
        ),
        (
            format!("const swap = (): void => {{ o.m = {f}; }};\nswap();"),
            Some(Runs),
        ),
        (format!("console.log((o.m = {f}, 1));"), Some(Runs)),
        (
            format!("function put(k: string): void {{ o[k] = {f}; }}\nput(\"m\");"),
            Some(Runs),
        ),
        // By a value's own type: a class's field, a static one; and defined.
        (
            format!("{class} constructor() {{ this.m = {f}; }} }}\nconst x = new Made();\nfunction put(): void {{ x.m = {f}; }}\nput();"),
            Some(Runs),
        ),
        (
            format!("class S {{ static m = {f}; }}\nfunction put(): void {{ S.m = {f}; }}\nput();"),
            Some(Runs),
        ),
        (
            format!("function put(): void {{ Object.defineProperty(o, \"m\", {{ value: {f} }}); }}\nput();"),
            Some(Runs),
        ),
        // In a parameter's pattern.
        (
            format!("function a({{ n = (o.m = {f}, 1) }}: {{ n?: number }}): number {{ return n; }}\na({{}});"),
            Some(Runs),
        ),
        // Code that gives the member.
        (
            "const g: any = { get m(): any { return null; } };".into(),
            Some(Given),
        ),
    ] {
        assert_eq!(when(&code), is, "{code}");
    }
}
