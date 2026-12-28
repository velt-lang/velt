//! Names, literals and values of type number, string and boolean are asked fewer questions
//! (body/expr/plain_values.rs, `FnCx::expr_kind`). Every other expression is asked them all.

mod common;

use common::programs::ok_src;

#[test]
fn a_value_that_may_be_nothing_or_anything_is_read_as_anything() {
    // `Map.get` gives an `any | undefined`, which is an `any` in the program.
    ok_src(
        "function read(m: Map<string, any>): number { const v = m.get(\"a\"); const n: number = v; return n; }
         function main() { console.log(read(new Map<string, any>([[\"a\", 3]]))); }",
    );
}

#[test]
fn a_push_gives_nothing_where_nothing_is_wanted() {
    // As the whole result, and in the branches of a `?:`.
    ok_src(
        "const add = (xs: number[]): void => xs.push(1);
         function each(xs: number[], ys: number[]): void {
           xs.forEach((x) => (x > 1 ? ys.push(x) : ys.push(0)));
         }
         function main() { const xs = [1]; add(xs); each(xs, []); }",
    );
}
