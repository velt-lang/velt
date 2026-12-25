//! Types that mention the same types over and over: union aliases that name each other (#5837)
//! and a generic object type at itself (#5998). A union orders its members by a spelling of each,
//! which wrote every mention out in full: twice the work per alias of a ring, four times per
//! level of `Pair<Pair<…>>`.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work};

/// `n` union aliases, each naming the next one (the last one the first) and itself.
fn ring(n: usize) -> String {
    let alias = |i: usize| {
        let next = (i + 1) % n;
        format!("type T{i} = string | (T{next} | number)[] | (T{i} | string)[];\n")
    };
    let aliases: String = (0..n).map(alias).collect();
    format!("{aliases}function main() {{\n  const t: T0 = [\"a\", 1, [\"b\"]];\n  console.log(t);\n}}\n")
}

/// `Pair` at itself, `n` levels deep, in a union.
fn pairs(n: usize) -> String {
    let levels: String = (1..n)
        .map(|i| format!("type P{i} = Pair<P{}>;\n", i - 1))
        .collect();
    format!(
        "type Pair<A> = {{ a: A; b?: A; both?: (x: A) => A }};\ntype P0 = Pair<number>;\n{levels}\
         function deep(p: P{} | null): string {{ return p === null ? \"none\" : \"some\"; }}\n\
         function main() {{ console.log(deep(null)); }}\n",
        n - 1
    )
}

#[test]
fn a_type_mentioned_over_and_over_is_spelled_once() {
    let parts = || [check_work().type_spelling];
    // Below the first size a spelling in full is short enough to be kept.
    assert_linear_counted(&[14, 20], |n| load_src(&ring(n)), ["ring"], parts, 1.5);
    assert_linear_counted(&[8, 11], |n| load_src(&pairs(n)), ["pairs"], parts, 1.5);
}
