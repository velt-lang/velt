//! ES2025's iterator helpers on a `Map`'s or a `Set`'s iterator (`body/iter_helpers.rs`) in a
//! check that cannot load their module (this loader has no load callback, as the check of
//! `velt check --perf` has none): the callbacks are checked with the parameters the helper gives
//! them, so an arrow needs no annotations and an error in its body is reported.

mod common;

use common::programs::{err_src, ok_src};

#[test]
fn a_helper_callback_is_checked_without_the_helpers_module() {
    ok_src(
        "function main() {
           const m = new Map<string, number>([[\"a\", 1], [\"b\", 2]]);
           const h = m.values().map((x, i) => x * 2 + i / 2);
           const k = m.keys().filter((k) => k.length > 0);
           const n = m.values().reduce((acc, x, i) => acc + x * i, 0);
           const t = m.keys().take(1);
           console.log(h, k, n, t);
         }",
    );
}

#[test]
fn an_error_in_a_helper_callback_is_reported_without_the_helpers_module() {
    let r = err_src(
        "function main() {
           const m = new Map<string, number>([[\"a\", 1]]);
           console.log(m.values().map((x) => x.nope));
         }",
    );
    assert!(r.contains("nope"), "{r}");
}

/// std's iterator helper modules checked with every std body (`velt check --std`), in a program
/// whose own code makes `fn_value` (no function used as a value, or one): the exclusive check of
/// std's bodies is the same either way (#4399).
fn check_helpers_eagerly(fn_value: &str) -> String {
    let l = common::programs::load_src(&format!(
        "import \"velt/lang/map/iterator_helpers\";\n\
         import \"velt/lang/map/iterator_helpers_throwing\";\n\
         import \"velt/lang/map/iterator_slices\";\n\
         function main() {{\n  {fn_value}\n}}\n"
    ));
    let opts = velt_sema::CheckOptions {
        eager_std: true,
        ..Default::default()
    };
    let (_, d) = velt_sema::check_with(&l.modules, l.root, opts);
    let errors: Vec<_> = d.iter().filter(|d| d.is_error()).cloned().collect();
    errors.iter().map(|d| d.render(&l.sm) + "\n").collect()
}

#[test]
fn std_helpers_pass_the_exclusive_check_whatever_the_program_holds() {
    assert_eq!(check_helpers_eagerly("console.log(1);"), "");
    assert_eq!(check_helpers_eagerly("const f = (x: number) => x;"), "");
}
