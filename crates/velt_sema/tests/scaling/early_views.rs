//! Views looked for once the bodies are checked (`view_refusal/early.rs`) ask of each pair of types
//! whether an accessor of the object may throw. Before throws are inferred that looks at all the
//! accessor calls: 400 classes with a getter and as many casts took 3.4 s. With one error type for all
//! none is looked at: a view was refused there because the error ended the program past the `catch`,
//! and it reaches the `catch` now (velt_vir any_threw.rs `getter_catches`).

use super::common::programs::load_src;
use super::{check_work, serial};

/// `n` classes with a getter that calls a function, each cast through `any` to an interface of its own.
fn program(n: usize) -> String {
    let mut out = String::from(
        "const p: any = new Proxy({ q: 1 }, {});\nconsole.log(p.q);\nfunction dep(x: number): number {\n  return x;\n}\nlet s = 0;\n",
    );
    for i in 0..n {
        out += &format!(
            "class C{i} {{\n  a = 1;\n  get v(): number {{\n    return dep({i});\n  }}\n}}\n\
             interface V{i} {{\n  v: number;\n  a?: number;\n}}\n\
             function f{i}(): void {{\n  const a: any = new C{i}();\n  s += (a as V{i}).v;\n}}\nf{i}();\n"
        );
    }
    out + "console.log(s);\n"
}

#[test]
fn an_accessor_of_many_casts_is_not_looked_at() {
    let _one = serial();
    for n in [10, 20] {
        let l = load_src(&program(n));
        let before = check_work().early_accessors;
        let (p, d) = l.check();
        assert!(p.is_some(), "{}", l.render(&d));
        let asked = check_work().early_accessors - before;
        assert_eq!(asked, 0, "accessors looked at for {n} classes and casts");
    }
}
