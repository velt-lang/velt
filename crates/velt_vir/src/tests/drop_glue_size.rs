//! The code that drops an object grows with its fields, not with their square: what a panicking
//! drop of a field leaves is dropped by one chain of pads, which each field's drop enters at the
//! field after it (cleanup.rs `object_links`, #7066).

use crate::vir;

/// The statements and calls of the object drop of a class with `n` fields that hold objects of a
/// class with a `[Symbol.dispose]()`, in a program that catches panics.
fn drop_size(n: usize) -> usize {
    // A target whose calls get pads (Itanium unwinding).
    let target = "x86_64-unknown-linux-gnu";
    let fields: String = (0..n)
        .map(|i| format!("  p{i} = new Part({i});\n"))
        .collect();
    let src = format!(
        "import {{ catchPanic }} from \"velt/task\";\n\
         class Part {{\n  constructor(public n: number) {{}}\n  \
         [Symbol.dispose]() {{ if (this.n < 0) {{ panic(\"no\"); }} }}\n}}\n\
         class Whole {{\n{fields}}}\n\
         async function main() {{\n  \
         await catchPanic(async () => {{ const w = new Whole(); return w.p0.n; }});\n}}\n"
    );
    let p = super::std_src::check_src_for(&src, Some(target));
    let opts = crate::LowerOptions {
        target: Some(target),
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    let pads = |f: &vir::Function| {
        let edge = |b: &vir::BasicBlock| matches!(&b.term, vir::Terminator::Call { unwind, .. } if unwind.is_some());
        f.blocks.iter().filter(|b| edge(b)).count()
    };
    // The one function with a call that has a pad for each field.
    let glue: Vec<&vir::Function> = (v.funcs.iter())
        .filter(|f| f.symbol.starts_with("_G") && pads(f) >= n - 1)
        .collect();
    let [f] = glue[..] else {
        let names: Vec<&str> = glue.iter().map(|f| f.symbol.as_str()).collect();
        panic!("not one object drop of {n} fields: {names:?}");
    };
    f.blocks.iter().map(|b| b.stmts.len() + 1).sum()
}

#[test]
fn an_object_drop_grows_with_its_fields() {
    let (ten, twenty) = (drop_size(10), drop_size(20));
    assert!(
        twenty <= 2 * ten + 10,
        "10 fields: {ten} statements, 20 fields: {twenty}"
    );
}
