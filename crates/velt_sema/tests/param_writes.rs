//! A function that may run a known one changing a param it only borrows counts as running code
//! that may write that param's type (`Program::runs_code`, `code_written`), whatever the way to it
//! (#5375). Lowering marks no param of such a type read-only or frozen there: the param written, or
//! another one that is the same object, is read again after the call.

mod common;

use common::programs::ok_src;
use velt_sema::hir::{Def, DefId, Program};

const CLASSES: &str = "\
class A { n: number = 0; xs: number[] = [1]; }
class B extends A {}
const w = (q: A, k: number): void => { q.n = q.n + k; };
";

fn def(p: &Program, name: &str) -> DefId {
    let named = |d: &Def| match d {
        Def::Fn(f) => f.name == name,
        Def::Adt(a) => a.name == name,
        _ => false,
    };
    DefId(p.defs.iter().position(named).expect("a definition") as u32)
}

/// That `name` may run code that writes an `A`, in the program `CLASSES` + `src`.
fn written(src: &str, name: &str) -> bool {
    let p = ok_src(&format!("{CLASSES}{src}"));
    p.runs_code.contains(&def(&p, name)) && p.code_written.contains(&def(&p, "A"))
}

#[test]
fn a_write_through_an_upcast_writes_the_param() {
    let main = "function main() { const b = new B(); f(b, 1); console.log(b.n); }\n";
    for body in [
        "function f(q: B, k: number) { w(q, k); }",
        "function f(q: B, k: number) { (q as A).n = k; }",
        "function f(q: B, k: number) { (q as A).n++; }",
        "function f(q: B, k: number) { (q as A).xs.push(k); }",
        "function f(q: B, k: number) { (q as A).xs[(q as A).xs.length] = k; }",
        "function f<T extends A>(q: T, k: number) { q.n = q.n + k; }",
        "function f<T extends A>(q: T, k: number) { q.xs.push(k); }",
        "function g<T extends A>(p: T, k: number) { p.n = k; }\nfunction f(q: B, k: number) { g(q, k); }",
    ] {
        assert!(written(&format!("{body}\n{main}"), "f"), "{body}");
    }
    let reads = "function f(q: B, k: number) { console.log((q as A).n + k); }";
    assert!(!written(&format!("{reads}\n{main}"), "f"), "a read");
}

/// The override that writes is declared before and after the caller, and below the class called.
#[test]
fn a_virtual_call_writes_what_any_method_of_the_slot_writes() {
    let classes = "\
class O { go(p: A, k: number): void {} }
class O1 extends O {}
class O2 extends O1 { override go(p: A, k: number): void { w(p, k); } }
";
    let caller = "\
function f(o: O1, q: A, k: number) { o.go(q, k); }
function g(o: O1, q: A, k: number) { f(o, q, k); }
";
    let main = "function main() { const a = new A(); g(new O2(), a, 1); g(new O1(), a, 1); console.log(a.n); }\n";
    for src in [
        format!("{classes}{caller}{main}"),
        format!("{caller}{main}{classes}"),
    ] {
        assert!(written(&src, "f") && written(&src, "g"), "{src}");
    }
}

#[test]
fn a_constructor_writes_its_arguments() {
    let src = "\
class C { v: number; constructor(p: A, k: number) { w(p, k); this.v = k; } }
class D extends C { constructor(p: A, k: number) { super(p, k); } }
function f(q: A, k: number): number { return new C(q, k).v; }
function g(q: A, k: number): number { return new D(q, k).v; }
function main() { const a = new A(); console.log(f(a, 1), g(a, 2), a.n); }
";
    assert!(written(src, "f") && written(src, "g"));
}

/// A closure that writes its param only that way passes it on to the function calling it.
#[test]
fn a_closure_passes_on_what_a_constructor_or_a_slot_writes() {
    let src = "\
class C { v: number; constructor(p: A, k: number) { w(p, k); this.v = k; } }
class O { go(p: A, k: number): void {} }
class O1 extends O { override go(p: A, k: number): void { w(p, k); } }
const made = (p: A, k: number): void => { console.log(new C(p, k).v); };
const sent = (o: O, p: A, k: number): void => { o.go(p, k); };
function f(q: A, k: number) { made(q, k); }
function g(o: O, q: A, k: number) { sent(o, q, k); }
function main() { const a = new A(); f(a, 1); g(new O1(), a, 1); g(new O(), a, 1); console.log(a.n); }
";
    assert!(written(src, "f") && written(src, "g"));
}

#[test]
fn a_local_that_is_the_param_writes_it() {
    let src = "\
const c = (q: A, k: number): void => { const r = q; r.n = r.n + k; };
function f(q: A, k: number) { c(q, k); }
function main() { const a = new A(); f(a, 1); console.log(a.n); }
";
    assert!(written(src, "f"));
}

#[test]
fn a_param_past_the_64th_is_written() {
    let params: Vec<String> = (0..66).map(|i| format!("a{i}: number")).collect();
    let args = vec!["1"; 66].join(", ");
    let src = format!(
        "function big({}, p: A) {{ w(p, a0); }}\n\
         function f(q: A) {{ big({args}, q); }}\n\
         function main() {{ const a = new A(); f(a); console.log(a.n); }}\n",
        params.join(", ")
    );
    assert!(written(&src, "f"));
}

/// A param the callee only assigns as a whole is its own local: the caller's is not written.
#[test]
fn a_param_assigned_as_a_whole_is_not_written_by_the_caller() {
    let src = "\
function g(p: A, k: number): number { if (k > 0) { p = new A(); } return p.n; }
function f(q: A, k: number): number { return g(q, k) + q.n; }
function main() { const a = new A(); console.log(f(a, 1), a.n); }
";
    assert!(!written(src, "f"));
}

/// The object is written through another param of the same function, itself or below it.
#[test]
fn another_param_that_may_be_the_object_is_written() {
    let src = "\
class H { a: A = new A(); }
function f(b: A, c: A, k: number): number { w(c, k); return b.n; }
function g(b: A, h: H, k: number): number { w(h.a, k); return b.n; }
function r(b: A, c: A, k: number): number { return k > 0 ? r(b, c, k - 1) : f(b, c, k); }
function only(b: A): number { return b.n; }
function main() { const h = new H(); const a = h.a; console.log(f(a, a, 1), g(a, h, 1), r(a, a, 2), only(a)); }
";
    for name in ["f", "g", "r"] {
        assert!(written(src, name), "{name}");
    }
    assert!(!written(src, "only"));
}

/// An array has no definition to be in `code_written`.
#[test]
fn a_written_array_is_told_apart() {
    let main = "function main() { const xs = [1]; f(xs, xs); console.log(xs.length); }\n";
    let values = |f: &str| ok_src(&format!("{f}\n{main}")).code_writes_values;
    assert!(values(
        "const add = (q: number[]): void => { q.push(1); };\n\
         function f(b: number[], c: number[]) { add(c); console.log(b.length); }"
    ));
    assert!(!values(
        "const len = (q: number[]): number => q.length;\n\
         function f(b: number[], c: number[]) { console.log(len(c), b.length); }"
    ));
}

/// What is known here only for lowering refuses no program: a closure hands an alias of what it
/// captures to a function that writes it, while the call that runs the closure is given the same
/// object (a router's `next`).
#[test]
fn an_alias_written_in_a_closure_is_no_conflict() {
    ok_src(
        "\
class C { res: string = \"\"; }
type Next = () => Promise<void>;
type Step = (c: C, next: Next) => Promise<void>;
class Router {
  steps: Step[] = [];
  async dispatch(c: C, i: i64): Promise<void> {
    if (i >= this.steps.length) { c.res += \"handled\"; return; }
    const step = this.steps[i];
    await step(c, async (): Promise<void> => {
      const rest = c;
      await this.dispatch(rest, i + 1);
    });
  }
}
async function main() {
  const r = new Router();
  const c = new C();
  await r.dispatch(c, 0);
  console.log(c.res);
}
",
    );
}

/// What a function value does to the object it is given counts by the values the program has, not
/// by the call: one that only reads leaves the params that may hold the object read-only. A
/// function value given a part of the object counts for the whole, whose memory the part is in.
#[test]
fn a_call_of_a_function_value_writes_what_the_values_of_the_program_write() {
    let program = |call: &str, param: &str, value: &str| {
        format!(
            "\
class In {{ n: number = 0; }}
class P {{ i: In = new In(); n: number = 0; }}
class H {{ cb: (x: {param}) => number; constructor(cb: (x: {param}) => number) {{ this.cb = cb; }} }}
function step(p: P, h: H): void {{ {call} }}
function run(p: P, h: H): void {{ step(p, h); }}
function main() {{ const p = new P(); run(p, new H((x) => {value})); console.log(p.n, p.i.n); }}
"
        )
    };
    let writes_p = |src: &str| {
        let p = ok_src(src);
        let written = p.code_written.contains(&def(&p, "P"));
        written && p.runs_code.contains(&def(&p, "run"))
    };
    for call in [
        "h.cb(p);",
        "const q = p; h.cb(q);",
        "const f = () => { h.cb(p); }; f();",
    ] {
        let src = program(call, "P", "{ x.n = x.n + 1; return 1; }");
        assert!(writes_p(&src), "{src}");
        let src = program(call, "P", "{ x.i.n = x.i.n + 1; return 1; }");
        assert!(writes_p(&src), "{src}");
    }
    for call in ["h.cb(p);", "const q = p; h.cb(q);"] {
        let src = program(call, "P", "x.i.n");
        assert!(!writes_p(&src), "{src}");
    }
    for call in [
        "h.cb(p.i);",
        "const i = p.i; h.cb(i);",
        "const f = () => { h.cb(p.i); }; f();",
        "const f = h.cb; f(p.i);",
    ] {
        let src = program(call, "In", "{ x.n = x.n + 1; return 1; }");
        assert!(writes_p(&src), "{src}");
    }
}

/// An array a function value owns may be a param all the same: it may lend it to a function that
/// calls the function value again.
#[test]
fn an_array_a_function_value_owns_counts() {
    assert!(
        ok_src(
            "function make(q: number[]): () => number {
               const own = q.slice();
               return () => { own.push(1); return own.length; };
             }
             function main() { console.log(make([2, 3])()); }\n"
        )
        .code_writes_values
    );
}

/// The error that carries a thrown value which is no `Error` is a subclass of `Error`, whose methods
/// read that value through `any`. Nothing makes one in a program that throws errors only: it isn't
/// there, and neither is the code of std for `any`, by which any array counted as written (#7066).
#[test]
fn a_program_that_throws_errors_only_has_no_other_thrown_value() {
    let program = |thrown: &str| {
        ok_src(&format!(
            "const len = (q: number[]): number => q.length;
             function f(b: number[], v: any) {{ if (len(b) > 2) {{ throw {thrown}; }} }}
             function main() {{ try {{ f([1], 1); }} catch (e) {{ console.log(\"caught\"); }} }}\n"
        ))
    };
    let absent = |p: &velt_sema::hir::Program| {
        let class = p.defs.iter().find_map(|d| match d {
            velt_sema::hir::Def::Adt(a) if a.name.ends_with("::ThrownValue") => Some(a),
            _ => None,
        });
        class.is_none_or(|a| a.absent && a.base.is_none())
    };
    // Of an interface's implementations a program that holds an `any` has all.
    let compares = |p: &velt_sema::hir::Program| {
        let name = "std/prelude/compare::f16.compareTo";
        let named =
            |d: &velt_sema::hir::Def| matches!(d, velt_sema::hir::Def::Fn(f) if f.name == name);
        let at = p
            .defs
            .iter()
            .position(named)
            .expect("a method of the prelude");
        !p.unchecked.contains(&velt_sema::hir::DefId(at as u32))
    };
    let errors = program("new Error(\"long\")");
    assert!(absent(&errors));
    assert!(!errors.code_writes_values);
    let arrow = ok_src("const f = (n: number) => n + 1;\nfunction main() { console.log(f(1)); }\n");
    assert!(absent(&arrow) && !compares(&arrow));
    let any = program("v");
    assert!(!absent(&any) && compares(&any));
}
