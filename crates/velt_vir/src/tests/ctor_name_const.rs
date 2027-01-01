//! `x.constructor.name` of a class no class extends is a constant (velt_sema `ctor_name.rs`,
//! #4129): no dispatch over the program's classes, as for a class with a subclass.

use std::fmt::Write;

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
    // A class with a subclass is read at run time, in place where its subclasses are few.
    let g = user_fn(&v, "g");
    assert!(calls(g) > 0, "`g` reads no class:\n{v}");
    let called = |b: &vir::BasicBlock| matches!(b.term, Terminator::Call { .. });
    assert!(!g.blocks.iter().any(called), "`g` calls:\n{v}");
}

/// What asks a value for its class at run time is a call of one function of the program, which has
/// the dispatch over the classes: written in place it grew with every class (#7066: a method of 15
/// lines was 430,000 lines of LLVM's text in a large program, and its compile didn't fit 15 GB).
#[test]
fn a_read_of_the_class_held_has_one_size_whatever_the_classes() {
    let size = |classes: usize, proxy: &str| -> Vec<(&'static str, usize)> {
        let mut src = String::from(
            "class Part {\n  n: i64 = 1;\n}\nclass Wind extends Part {}\n\
             function title(p: Part): string {\n  return p.constructor.name;\n}\n\
             function named(v: any): string {\n  return v.constructor.name;\n}\n\
             function tagged(v: any): string {\n  return Object.prototype.toString.call(v);\n}\n\
             function plain(v: any): boolean {\n  return Object.getPrototypeOf(v) === Object.prototype;\n}\n\
             function made(v: any): any {\n  return v.constructor;\n}\n",
        );
        let mut all = String::new();
        for i in 0..classes {
            let _ = writeln!(src, "class Other{i} {{\n  x{i}: i64 = {i};\n}}");
            let _ = write!(all, ", new Other{i}()");
        }
        let _ = writeln!(
            src,
            "{proxy}const all: any[] = [new Wind(){all}];\nfor (const v of all) {{\n  \
             console.log(named(v), tagged(v), plain(v), made(v) === Part);\n}}\n\
             console.log(title(new Wind()));"
        );
        let v = lower_src(&src);
        let statements =
            |f: &vir::Function| -> usize { f.blocks.iter().map(|b| b.stmts.len() + 1).sum() };
        ["title", "named", "tagged", "plain", "made"]
            .map(|name| (name, statements(user_fn(&v, name))))
            .to_vec()
    };
    for proxy in ["", "console.log(new Proxy({ a: 1 }, {}).a);\n"] {
        assert_eq!(size(3, proxy), size(60, proxy), "{proxy}");
    }
}
