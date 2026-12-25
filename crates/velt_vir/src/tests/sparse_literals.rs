//! An object that leaves many fields of its type absent is made of zeros (lower/adt.rs
//! `sparse_literal`): the elements of an array of objects of `n` shapes have the fields of all of
//! them, and written one by one the array was `n * n` statements.

use super::*;
use crate::LowerOptions;

/// `src` lowered for a debug build (`shapes`) or an optimized one, and what the next version of it
/// starts from.
fn lower(src: &str, shapes: bool) -> (vir::Program, crate::CountedSeed) {
    let hir = std_src::check_src(src);
    let opts = LowerOptions {
        shapes,
        ..Default::default()
    };
    let (v, seed) = crate::lower_seeded(&hir, &opts).expect("lowered");
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    (v, seed)
}

/// The number of statements and blocks that make an array of `n` objects of as many shapes.
fn size(n: usize, shapes: bool) -> usize {
    let list: Vec<String> = (0..n).map(|i| format!("{{ k{i}: {i} }}")).collect();
    let src = format!(
        "function make(): number {{\n  const list = [{}];\n  return list.length;\n}}\n\
         console.log(make());\n",
        list.join(", ")
    );
    let (v, _) = lower(&src, shapes);
    let f = user_fn(&v, "make");
    f.blocks.iter().map(|b| b.stmts.len() + 1).sum()
}

#[test]
fn an_array_of_many_shapes_grows_with_its_objects() {
    for (shapes, from) in [(true, 24), (false, 110)] {
        let s = [from, from + 24, from + 48, from + 72].map(|n| size(n, shapes));
        let (first, last) = (s[1] - s[0], s[3] - s[2]);
        assert!(
            last <= first + first / 10,
            "the code of {from} shapes and 24, 48 and 72 more is {s:?}"
        );
    }
}

/// How many fields a literal leaves out changes no type's layout: an array type of an absent field
/// is counted as one of a field written by itself is.
#[test]
fn a_literal_made_of_zeros_counts_the_same_types() {
    let counted = |fields: usize| {
        let more: Vec<String> = (0..fields).map(|i| format!("f{i}?: number")).collect();
        let src = format!(
            "type T = {{ id: number; list?: boolean[]; {} }};\n\
             function make(i: number): number {{\n  const o: T = {{ id: i }};\n  return o.id;\n}}\n\
             console.log(make(1));\n",
            more.join("; ")
        );
        lower(&src, true).1.names("bool[]")
    };
    assert!(counted(3), "each absent field is written by itself");
    assert!(counted(30), "the literal is made of zeros");
}
