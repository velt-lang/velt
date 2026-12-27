//! What a function type written without `throws` throws goes up a chain of stored functions with no
//! check of the program more, however long the chain is and in whatever order it is written, also
//! through what a `catch` reads and throws on (`body::expr::errors::untested`). Each step took a
//! check of its own once.
//! The round counter is the process's: this file has one test.

mod common;

use common::programs::ok_src;

/// A chain of `n` stored functions, each written before the one it calls. `step`: the body of one that
/// calls the one below, `CALL`.
fn chain(n: usize, step: &str, asynchronous: bool) -> String {
    let (a, ret) = match asynchronous {
        true => ("async ", "Promise<number>"),
        false => ("", "number"),
    };
    let mut s = String::from(
        "class Bad extends Error {}\nlet seen = 0;\nfunction log(e: unknown): void {\n  seen++;\n}\n",
    );
    for i in 0..n {
        s += &format!(
            "class S{i} {{\n  f: (k: number) => {ret} = {a}(k) => k;\n}}\nconst s{i} = new S{i}();\n"
        );
    }
    for i in (1..n).rev() {
        let below = format!("s{}.f(k)", i - 1);
        s += &format!(
            "s{i}.f = {a}(k) => {{ {} }};\n",
            step.replace("CALL", &below)
        );
    }
    s += &format!("s0.f = {a}(k) => {{ if (k > 5) throw new Bad(\"x\"); return k; }};\n");
    s + &format!("s{}.f(1);\n", n - 1)
}

fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    velt_sema::check_rounds() - before
}

/// Programs whose `throw e` stands where `e` is narrowed, in a closure: `f` throws an `A` alone.
const NARROWED: [&str; 2] = [
    "const g = e instanceof A ? (): never => { throw e; } : null; if (g) g(); return -1;",
    "const g = (): never => { assertA(e); throw e; }; return g();",
];

#[test]
fn a_chain_takes_the_same_rounds_however_long() {
    let steps = [
        ("try { return CALL; } catch (e) { throw e; }", false),
        ("try { return CALL; } catch (e) { log(e); throw e; }", false),
        (
            "try { return await CALL; } catch (e) { log(e); throw e; }",
            true,
        ),
    ];
    for (step, asynchronous) in steps {
        for n in [3, 10, 20] {
            assert_eq!(rounds(&chain(n, step, asynchronous)), 1, "{step} of {n}");
        }
    }
    // In the same test, as the counter above counts every check.
    for body in NARROWED {
        ok_src(&format!(
            "class A extends Error {{\n  kind = \"a\";\n}}\nclass B extends Error {{\n  kind = \"b\";\n}}\n\
             function log(e: unknown): void {{}}\n\
             function assertA(e: unknown): asserts e is A {{ if (!(e instanceof A)) process.exit(0); }}\n\
             function t(n: number): number {{ if (n === 1) throw new A(\"a\"); if (n === 2) throw new B(\"b\"); return n; }}\n\
             function f(n: number): number throws A {{ try {{ return t(n); }} catch (e) {{ log(e); {body} }} }}\n\
             try {{ f(0); }} catch (e) {{}}\n"
        ));
    }
}
