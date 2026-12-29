//! Which glue a conversion of an `any` that may be refused is made with, per type.

use super::std_src::check_src;

/// A write keeps the numbers of an object's integer members (`AnyUnboxTryWritten`), a cast doesn't
/// (`AnyUnboxTryLazy`). Of a type without an integer the two would be the same code twice.
#[test]
fn a_type_without_integers_has_one_glue_for_writes_and_casts() {
    let program = crate::lower(&check_src(
        "class Holder {\n  p: { a: string } | undefined = undefined;\n  \
         q: { n: i32 } | undefined = undefined;\n}\n\
         const h = new Holder();\nconst o: any = h;\n\
         const from: any = { p: { a: \"x\" }, q: { n: 2 } };\n\
         function cast(): string {\n  return (from.p as { a: string }).a;\n}\n\
         try {\n  o.p = from.p;\n  o.q = from.q;\n  console.log(cast(), h.p!.a, h.q!.n);\n\
         } catch (e) {\n  console.log(String(e));\n}\n",
    ));
    assert!(crate::verify(&program).is_ok());
    // How many glues of `kind` a type with this in its mangled name has.
    let made = |kind: &str, of: &str| {
        let glue = format!("_Ganyunbox{kind}_");
        (program.funcs.iter())
            .filter(|f| f.symbol.starts_with(&glue) && f.symbol.contains(of))
            .count()
    };
    let (text, integer) = ("a_3a_20string", "n_3a_20i32");
    assert_eq!(made("trywritten", integer), 1, "its number is kept");
    assert_eq!(made("trywritten", text), 0);
    assert!(made("trylazy", text) + made("try", text) > 0);
}
