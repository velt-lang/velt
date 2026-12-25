//! An object literal with a getter or setter whose key is known only at run time (#6005), which is
//! written as a call of std's `literalObject`. As a chain of calls, one for each property, it took
//! twice the time with every property (14 plain fields a minute).

use super::common::programs::load_src;
use super::{check_work, serial};

/// Such a literal with `n` more properties of each kind: values, arrows, accessors with an
/// expression as the key, and each of them. (The tests' loader serves no demand: the module of
/// `literalObject` is imported.)
fn shapes(n: usize) -> [(&'static str, String); 4] {
    let literal = |prop: &dyn Fn(usize) -> String| {
        let props: String = (0..n).map(prop).collect();
        format!(
            "import \"velt/lang/hooks/proxy_literal\";\nconst k = String(1);\nconst o: any = {{ get [k]() {{ return 1; }}, {props}}};\nconsole.log(o, new Proxy({{}}, {{}}));\n"
        )
    };
    let get = |i: usize| format!("get [k + {i}]() {{ return {i}; }}, ");
    [
        ("values", literal(&|i| format!("a{i}: {i}, "))),
        ("arrows", literal(&|i| format!("a{i}: () => {i}, "))),
        ("accessors", literal(&get)),
        (
            "mixed",
            literal(&|i| match i % 3 {
                0 => format!("a{i}: {{ b: {i} }}, "),
                1 => get(i),
                _ => format!("...{{ c{i}: {i} }}, "),
            }),
        ),
    ]
}

#[test]
fn each_property_beside_a_run_time_accessor_is_checked_once() {
    let sizes = [2, 5, 11, 20, 40];
    let _serial = serial();
    for shape in 0..shapes(1).len() {
        let mut checks: Vec<u64> = vec![];
        for (i, &n) in sizes.iter().enumerate() {
            let (name, src) = &shapes(n)[shape];
            let loaded = load_src(src);
            let start = check_work().expr_checks;
            let (program, diags) = loaded.check();
            let c = check_work().expr_checks - start;
            assert!(program.is_some(), "{name}: {}", loaded.render(&diags));
            eprintln!("{name}, {n:>2} properties: {c} expressions checked");
            checks.push(c);
            if i < 2 {
                continue;
            }
            // Stops at the first size where a property costs more than those before it.
            let slope =
                |a: usize, b: usize| (checks[b] - checks[a]) as f64 / (sizes[b] - sizes[a]) as f64;
            let (before, now) = (slope(i - 2, i - 1), slope(i - 1, i));
            assert!(
                now <= 1.5 * before,
                "{name}: expressions checked per property grew from {before:.0} to {now:.0} at {n}"
            );
        }
    }
}
