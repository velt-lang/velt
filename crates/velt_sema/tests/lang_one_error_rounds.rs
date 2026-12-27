//! What a program with one error type for all takes no round of its own for (#7066).
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use common::programs::{err_src, ok_src};

/// The rounds the check of `src` takes.
fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    (velt_sema::check_rounds() - before) as usize
}

#[test]
fn errors_of_any_values_cost_no_round() {
    // A type parameter's value that may hold a promise, which may reject.
    let id = "async function id<T>(x: T): Promise<T> { return x; }\n";
    // A caught error tested for a generic class, whose own members `Error` has.
    let of = "class P<V> extends Error {}\n\
              function f(): void { throw new P<number>(\"x\"); }\n\
              try { f(); } catch (e) { if (e instanceof P) { console.log(e.name, e.message); } }\n";
    // A callback that gives a value or a promise, by the type its call through `any` has.
    let either = "const lib: any = { load: (x: string): number => { if (x === \"\") throw new RangeError(x); return x.length; } };\n\
                  async function either<T>(body: () => T | Promise<T>): Promise<T> { return await body(); }\n\
                  console.log(await either(() => lib.load(\"a\")), await either(async () => lib.load(\"b\")));\n";
    for (src, what) in [
        (
            format!("{id}const a: Promise<any> = id(\"s\");\nconsole.log(await a);\n"),
            "any",
        ),
        (
            format!("{id}const a: any = 1;\nconsole.log(await id(a), await id(2));\n"),
            "an any given",
        ),
        (of.to_string(), "a generic class"),
        (either.to_string(), "a value or a promise"),
    ] {
        assert_eq!(rounds(&src), 1, "{what}:\n{src}");
    }
    // An error of the program's own: nothing that throws is left out for it in a check more.
    let before = velt_sema::check_rounds();
    let said = err_src(
        "function make(n: number | string): number[] {\n  return new Array(n).fill(7);\n}\n\
         console.log(make(2));\n",
    );
    let taken = velt_sema::check_rounds() - before;
    assert_eq!(taken, 1, "{said}");
}
