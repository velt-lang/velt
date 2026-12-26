//! A type-level form sema didn't evaluate for the types it has in the program (#943): an error where
//! the program's code has a value of the type, and nothing where only an object type names it (#7066).

use super::std_src::check_src;

const MESSAGE: &str = "names a type-level form its call's type arguments don't evaluate";

fn messages(p: &velt_sema::hir::Program) -> Vec<String> {
    match crate::lower_checked(p, &crate::LowerOptions::default()) {
        Ok(_) => vec![],
        Err(errors) => errors.into_iter().map(|d| d.message).collect(),
    }
}

#[test]
fn a_value_of_an_unevaluated_type_is_an_error() {
    let mut p = check_src(
        "type Item<T> = T extends (infer U)[] ? U : T;\n\
         function first<T>(x: T): Item<T> { return (x as any)[0]; }\n\
         console.log(first([1]) + 1);\n",
    );
    assert_eq!(messages(&p), Vec::<String>::new());
    assert!(!p.type_ops.is_empty(), "the program has no such type");
    // As sema leaves a type it was never asked for at these arguments.
    p.type_ops.clear();
    let found = messages(&p);
    assert!(found.iter().any(|m| m.contains(MESSAGE)), "{found:?}");
}

#[test]
fn an_object_type_no_value_has_is_none() {
    // Its function is one of std's callbacks but for a parameter, whose third parameter is such a
    // form until a call says what it is.
    let p = check_src(
        "type Unused = { f: (a: number, b: number, c: string) => number };\n\
         console.log(\"x\");\n",
    );
    assert_eq!(messages(&p), Vec::<String>::new());
}
