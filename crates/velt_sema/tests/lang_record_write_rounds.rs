//! A record written in a program that views no object as a record: the write throws nothing, so a
//! `catch` that reads a field of the program's own error is right in the first round (it took a
//! check with the write's `TypeError` and another without). The process-wide round counter
//! (`velt_sema::check_rounds`) counts the rounds of one program: this file has one test.

mod common;

use common::programs::ok_src;

const SRC: &str = r#"
class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}
class Product {
  attributes: Record<string, string> = {};
}
function set(p: Product, k: string, v: string): void {
  if (k === "") throw new ApiError(400, "empty");
  p.attributes[k] = v;
}
function answer(k: string): number {
  try {
    set(new Product(), k, "v");
    return 200;
  } catch (e) {
    return e instanceof ApiError ? e.status : 0;
  }
}
console.log(answer(""), answer("a"));
"#;

#[test]
fn a_record_write_throws_only_in_a_program_that_may_view_an_object() {
    let rounds = |src: &str| {
        let before = velt_sema::check_rounds();
        ok_src(src);
        velt_sema::check_rounds() - before
    };
    assert_eq!(rounds(SRC), 1);
    // One that may, as it names `any`: the `catch` is read as written, whose field is the one of the
    // program's own error, and takes no second check. One found to make a view only once its
    // bodies are checked takes a round more: with what the write throws.
    let named = r#"
const o: any = { a: "1" };
console.log(o.a);
"#;
    assert_eq!(rounds(&format!("{SRC}{named}")), 1);
    let found = r#"
const o = JSON.parse("{\"a\":\"1\"}");
console.log(Object.keys(o as Record<string, string>).length);
"#;
    assert_eq!(rounds(&format!("{SRC}{found}")), 1);
}
