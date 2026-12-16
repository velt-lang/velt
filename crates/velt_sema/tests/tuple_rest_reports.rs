//! Tuple types with a spread of a type parameter (`[X, ...A]`, #943, #4885): a call whose
//! array literal has too few elements for the fixed ones reports that once, with no second
//! "cannot infer" for the type parameter the literal would have fixed. (The golden's `.err`
//! shows what is reported, not what isn't.)

mod common;

use common::programs::load_src;

#[test]
fn too_few_elements_is_one_error() {
    let src = r#"
function ends<A extends unknown[]>(t: [string, ...A, boolean]): string {
  return t[0];
}
console.log(ends(["only"]));
"#;
    let l = load_src(src);
    let (_, d) = l.check();
    let shown = l.render(&d);
    let errors: Vec<&str> = shown.lines().filter(|l| l.contains(": error: ")).collect();
    assert_eq!(errors.len(), 1, "{shown}");
    assert!(
        errors[0].contains("expected a tuple of at least 2 elements"),
        "{shown}"
    );
}
