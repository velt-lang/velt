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

/// The display of a class holds the constant texts its dispatch gives (class_ids/texts.rs): the name of
/// its constructor and its tag, not the tag of a class with a tag of its own or below one.
#[test]
fn a_class_s_display_has_its_constant_texts() {
    let v = lower_src(
        "class Plain {}\nclass Tagged {\n  get [Symbol.toStringTag](): string {\n    return \"own\";\n  }\n}\n\
         class Below extends Tagged {}\nconst all: any[] = [new Plain(), new Tagged(), new Below(), 1];\n\
         for (const x of all) {\n  \
         console.log(x.constructor.name, Object.prototype.toString.call(x));\n}\n",
    );
    let text = |c: &vir::Const| -> String {
        let vir::Const::Static(object) = c else {
            panic!("a text that is no static: {c:?}")
        };
        let vir::Const::Static(bytes) = &v.statics[object.0 as usize].relocs[0].1 else {
            panic!("a string object without its text")
        };
        String::from_utf8_lossy(&v.statics[bytes.0 as usize].bytes).into_owned()
    };
    let found: Vec<Vec<(u32, String)>> = (v.statics.iter())
        .filter(|s| s.address_free && !s.relocs.is_empty() && !s.position)
        .map(|s| s.relocs.iter().map(|(at, c)| (*at, text(c))).collect())
        .collect();
    let named = |name: &str| found.iter().find(|d| d[0] == (0, name.to_string()));
    for (name, tag) in [
        ("Plain", Some("[object Object]")),
        ("Number", Some("[object Number]")),
        ("Tagged", None),
        ("Below", None),
    ] {
        let display = named(name).unwrap_or_else(|| panic!("no display names `{name}`: {found:?}"));
        let given = display.get(1).map(|(at, t)| (*at, t.as_str()));
        assert_eq!(given, tag.map(|t| (8, t)), "{name}");
    }
}

/// How a value's class is written as text or turned into a primitive is one of a few plans, each in
/// the function once: a class adds the test that picks its plan, not the plan's code (some 300
/// statements before), and nothing at all when its base has the same plan.
#[test]
fn a_class_adds_a_test_to_the_text_of_an_any_not_a_copy_of_the_code() {
    const HOOKS: [&str; 3] = ["anyString", "anyConcatText", "anyPrimitive"];
    let size = |classes: usize, class: &str| -> Vec<usize> {
        let mut src =
            String::from("class Root {\n  toString(): string {\n    return \"r\";\n  }\n}\n");
        let mut all = String::new();
        for i in 0..classes {
            let _ = writeln!(src, "class Other{i} {class}");
            let _ = write!(all, "new Other{i}(), ");
        }
        let _ = writeln!(
            src,
            "const all: any[] = [new Root(), {all}];\nfor (const v of all) {{\n  \
             console.log(String(v), v + \"\", v * 1);\n}}"
        );
        let v = lower_src(&src);
        (HOOKS.iter())
            .map(|hook| {
                let name = format!("{}{hook}", hook.len());
                let f = (v.funcs.iter())
                    .find(|f| f.symbol.ends_with(&name))
                    .unwrap_or_else(|| panic!("no `{hook}`"));
                f.blocks.iter().map(|b| b.stmts.len() + 1).sum()
            })
            .collect()
    };
    let own = "{\n  toString(): string {\n    return \"o\";\n  }\n}";
    for (hook, (few, many)) in HOOKS
        .iter()
        .zip(size(10, own).into_iter().zip(size(60, own)))
    {
        assert!(
            many - few <= 50 * 12,
            "`{hook}`: {few} statements with 10 classes, {many} with 60"
        );
    }
    let sub = "extends Root {\n  n = 1;\n}";
    assert_eq!(
        size(10, sub),
        size(60, sub),
        "subclasses with the plan of their base"
    );
}
