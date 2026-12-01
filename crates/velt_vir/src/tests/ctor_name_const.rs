//! `x.constructor.name` of a class no class extends is a constant (velt_sema `ctor_name.rs`,
//! #4129): no dispatch over the program's classes, as for a class with a subclass.

use super::*;
use crate::vir::Terminator;

const SRC: &str = "class Leaf {}\nclass Base {}\nclass Mid extends Base {}\n\
    function f(l: Leaf): string {\n  return l.constructor.name;\n}\n\
    function g(b: Base): string {\n  return b.constructor.name;\n}\n\
    console.log(f(new Leaf()), g(new Mid()));\n";

#[test]
fn a_class_no_class_extends_names_its_constructor_by_a_constant() {
    let v = lower_src(SRC);
    let f = user_fn(&v, "f");
    let calls = |f: &vir::Function| {
        (f.blocks.iter())
            .filter(|b| matches!(b.term, Terminator::Call { .. } | Terminator::Branch { .. }))
            .count()
    };
    assert_eq!(f.blocks.len(), 1, "`f` is not one block:\n{v}");
    assert_eq!(calls(f), 0, "`f` calls or branches:\n{v}");
    // A class with a subclass is read at run time.
    assert!(calls(user_fn(&v, "g")) > 0, "`g` reads no class:\n{v}");
}
