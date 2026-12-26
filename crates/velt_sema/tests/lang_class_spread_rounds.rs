//! A copy of a class instance whose type hides some of its keys (`{ ...p }`, #6860): the keys are
//! found without another round, whether the program shows such a copy or not. The process-wide round
//! counter (`velt_sema::check_rounds`) counts the rounds of one program: this file has one test.

mod common;

use common::programs::ok_src;

const SRC: &str = r#"
class Base {
  y = 2;
  private s = 1;
}
class More extends Base {
  last = true;
}
const p: Base = new More();
const c = { ...p, k: 1 };
"#;

#[test]
fn a_shown_copy_of_a_class_instance_takes_no_other_round() {
    let shows = |look: &str| {
        let before = velt_sema::check_rounds();
        let program = ok_src(&format!("{SRC}{look}"));
        assert_eq!(velt_sema::check_rounds() - before, 1, "{look}");
        !program.whole_copies.is_empty()
    };
    assert!(!shows("console.log(c.y);"));
    assert!(shows("console.log(c);"));
    assert!(shows("console.log(JSON.stringify(c));"));
    assert!(shows("console.log(Object.keys({ ...c }).length);"));
    assert!(shows("const a: any = c;\nconsole.log(a.s);"));
    assert!(shows(
        "function show<T>(x: T) { console.log(x); }\nshow([c]);"
    ));
}
