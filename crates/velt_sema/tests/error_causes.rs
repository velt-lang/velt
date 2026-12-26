//! Which programs give an error a `cause` (`names_cause.rs` `gives_cause`), which decides what an
//! error may hold: a value sent to another task, a weak collection, an edge of the cycle graph.

mod common;

use common::programs::ok_src;

fn gives(body: &str) -> bool {
    ok_src(&format!(
        "function use(e: Error): string {{ return e.message; }}\n{body}"
    ))
    .gives_cause
}

#[test]
fn a_program_that_gives_no_error_a_cause() {
    for body in [
        "function main() { console.log(use(new Error(\"a\")), use(new TypeError())); }",
        "function main() { const e = new Error(\"a\"); console.log(e.cause === undefined); }",
        "function main() { const { cause } = new Error(\"a\"); console.log(typeof cause); }",
        "class E extends Error { constructor(m: string, public code: number) { super(m); } }
         function main() { console.log(use(new E(\"a\", 1))); }",
        "function main() { const o: any = {}; o.other = 1; o[\"more\"] = 2; const xs: any = [1]; xs[0] = 3; console.log(o, xs, use(new Error(\"a\"))); }",
        // By a key known only at run time: such a write of a `cause` is a `TypeError`.
        "function put(o: any, k: string) { o[k] = 1; } function main() { const e = new Error(\"a\"); put(e, \"c\"); use(e); }",
        "function main() { const e = new Error(\"a\"); Reflect.set(e, \"c\" + \"d\", 1); use(e); }",
    ] {
        assert!(!gives(body), "{body}");
    }
}

#[test]
fn a_program_that_may_give_one() {
    let mut missed = vec![];
    for body in [
        "function main() { use(new Error(\"a\", { cause: 1 })); }",
        "function main() { const cause = 1; use(new RangeError(\"a\", { cause })); }",
        "function main() { const e = new Error(\"a\"); e.cause = 1; use(e); }",
        "function main() { const e = new TypeError(\"a\"); e.cause = 1; use(e); }",
        "function main() { const e: any = new Error(\"a\"); e.cause = 1; use(e as Error); }",
        "function main() { const o: any = JSON.parse(\"{}\"); use(new Error(\"a\", o)); }",
        "function make(o?: ErrorOptions): Error { return new Error(\"a\", o); } function main() { use(make()); }",
        "function main() { const from = { cause: 1 }; use(new Error(\"a\", { ...from })); }",
        "function mk(): any { return 1; } class H { e = new Error(\"a\", mk()); } function main() { use(new H().e); }",
        "function mk(): any { return 1; } class H { static e: Error = new Error(\"a\", mk()); } function main() { use(H.e); }",
        "function mk(): any { return 1; } export const ge: Error = new Error(\"a\", mk()); function main() { use(ge); }",
        "function mk(): any { return 1; } let ge: Error = new Error(\"a\", mk()); function main() { use(ge); }",
        "function mk(): any { return 1; } class B { constructor(public e: Error = new Error(\"a\", mk())) {} } function main() { use(new B().e); }",
        "function make(C: new (m: string, o?: any) => Error, o: any): Error { return new C(\"a\", o); } function main() { use(make(Error, 1 as any)); }",
        "function make(C: new (m: string, o?: any) => Error, o: any): Error { return new C(\"a\", o); } function main() { use(make(RangeError, 1 as any)); }",
        "class E extends Error {} function main() { const C: new (m: string, o?: any) => Error = E; const o: any = 1; use(new C(\"a\", o)); }",
    ] {
        if !gives(body) {
            missed.push(body);
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

/// What the setter is given is in the error: an async closure that changes a capture stays here.
#[test]
fn a_closure_assigned_as_a_cause_is_looked_at_when_the_error_crosses() {
    // No type says which error holds what: it stops the program as it crosses (golden
    // lang/error_cause_closure_panics).
    ok_src(
        "async function run(e: Error): Promise<string> { return typeof e.cause; }
        async function main() {
          let n = 0;
          const e = new Error(\"m\");
          e.cause = async () => { await Promise.resolve(); n++; };
          console.log(await spawn(run(e)), n);
        }",
    );
}
