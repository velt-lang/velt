//! The limit of the inference of function types' errors (`FN_SITE_ROUNDS`, the golden
//! `errors/throws_fn_type_limit`) in a program with a proxy whose trap throws (#6066): an error
//! that reaches it is reported, or, a trap's own, which is never a compile error, is what a
//! warning is about. Tests of the check rather than goldens: such a program is checked from the
//! start several times over, 33 times each, and a build of one with errors checks it twice.

mod common;

use common::programs::{err_src, load_src};

/// Thirty-four functions, each passing on a closure that catches what the one given throws and
/// throws it again through another variable, which moves the error one function type per check.
fn chain() -> String {
    let mut s = String::new();
    for i in 0..33 {
        s += &format!(
            "function f{i}(g: () => number): number {{
               return f{}(() => {{ try {{ return g() + 1; }} catch (e) {{ const x = e; throw x; }} }});
             }}\n",
            i + 1
        );
    }
    s + "function f33(g: () => number): number { return g(); }\n"
}

const PROXY: &str = "interface Conf { port: number; name: string }
    const conf: Conf = new Proxy({ port: 1, name: \"n\" } as Conf, {
      get(t: Conf, k: any): any { if (k === \"name\") throw new RangeError(\"no name\"); return (t as any)[k]; },
    });\n";

const LIMIT: &str = "that inference hit its limit (33 checks of the program) here";

/// With a function that throws held as `any` too, what the trap throws may be anything, and
/// every closure's error counted as a trap's: the program compiled, and the `catch` missed it.
#[test]
fn an_error_past_the_limit_is_reported_beside_a_proxy_and_a_throwing_any() {
    let e = err_src(&format!(
        "class End extends Error {{}}\n{}{PROXY}
         const boom: any = (n: number) => {{ if (n < 0) throw new RangeError(\"neg\"); return n; }};
         function main() {{
           try {{ f0(() => {{ throw new End(\"end\"); }}); }} catch (e) {{ console.log(\"caught\"); }}
           try {{ boom(-1); console.log(conf.name); }} catch (e) {{ console.log(\"caught\"); }}
         }}",
        chain()
    ));
    assert!(e.contains("error: this function throws `End`"), "{e}");
    assert!(e.contains(LIMIT), "{e}");
}

/// The trap's own error down the chain: the program compiles, with a warning where the inference
/// stops, as a `catch` around the chain's call misses the error.
#[test]
fn a_traps_error_past_the_limit_is_a_warning() {
    let l = load_src(&format!(
        "{}{PROXY}function main() {{
           try {{ f0(() => conf.port); }} catch (e) {{ console.log(\"caught\"); }}
         }}",
        chain()
    ));
    let (p, d) = l.check();
    let d = l.render(&d);
    assert!(p.is_some(), "{d}");
    let missed = "warning: a `catch` misses what a proxy's trap throws through this function";
    assert_eq!(d.matches(missed).count(), 1, "{d}");
    assert!(d.contains(LIMIT), "{d}");
}
