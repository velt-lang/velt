//! An object that leaves many fields of its type absent is made of zeros (lower/adt.rs
//! `sparse_literal`): the elements of an array of objects of `n` shapes have the fields of all of
//! them, and written one by one the array was `n * n` statements.

use super::*;

/// The number of statements and blocks that make an array of `n` objects of as many shapes.
fn size(n: usize) -> usize {
    let list: Vec<String> = (0..n).map(|i| format!("{{ k{i}: {i} }}")).collect();
    let v = lower_src(&format!(
        "function make(): number {{\n  const list = [{}];\n  return list.length;\n}}\n\
         console.log(make());\n",
        list.join(", ")
    ));
    let f = user_fn(&v, "make");
    f.blocks.iter().map(|b| b.stmts.len() + 1).sum()
}

#[test]
fn an_array_of_many_shapes_grows_with_its_objects() {
    let s = [24, 48, 72, 96].map(size);
    let (first, last) = (s[1] - s[0], s[3] - s[2]);
    assert!(
        last <= first + first / 10,
        "the code of 24, 48, 72 and 96 shapes is {s:?}"
    );
}
