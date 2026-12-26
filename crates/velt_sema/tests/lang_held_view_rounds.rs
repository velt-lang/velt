//! An object converted to `any` in a generic body, or given by a method called through `any`, is a
//! view of what it is cast to only where the program could tell a copy (`view_refusal/held.rs`,
//! #7576): any other program is checked as often as before. The process-wide round counter counts
//! the rounds of one program at a time: this file has one test.

mod common;

use common::programs::ok_src;

const BOXED: &str = r#"
interface D { id?: number; name?: string }
function box<T>(x: T): any { return x; }
const o = { id: 1, name: "n" };
const d = box(o) as D;
console.log(d.id);
"#;

const GIVEN: &str = r#"
interface R { value?: number; done?: boolean }
const it: any = [1, 2].values();
const r = it.next() as R;
console.log(r.value);
"#;

fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    velt_sema::check_rounds() - before
}

#[test]
fn only_a_program_that_writes_is_checked_for_views() {
    assert_eq!(rounds(BOXED), 1);
    assert_eq!(rounds(&format!("{BOXED}d.id = 2;\nconsole.log(o.id);")), 2);
    assert_eq!(rounds(GIVEN), 1);
    assert_eq!(
        rounds(&format!("{GIVEN}r.value = 2;\nconsole.log(r.value);")),
        2
    );
}
