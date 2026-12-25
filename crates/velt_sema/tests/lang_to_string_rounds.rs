//! A method that may not throw (a class's `toString`, an error's `get message()`) reads its
//! fields without the errors of proxies' traps from the first check on (`FnCx::proxy_fields_off_here`):
//! its class in a program with a typed proxy doesn't make the check start over. The process-wide
//! round counter (`velt_sema::check_rounds`) counts the rounds of one program: this file has one
//! test.

mod common;

use common::programs::ok_src;

const PROGRAM: &str = r#"
class Person {
  constructor(readonly name: string, readonly tags: string[]) {}
  toString(): string { return this.name + this.tags.map((t) => t + this.name).join(); }
}
class Fault extends Error {
  constructor(readonly part: string) { super("fault"); }
  get message(): string { return "fault in " + this.part; }
}
type Props = { who: Person };
function live(props: any): Props {
  return new Proxy(props, {
    get(target: any, key: string | symbol, _receiver: any): any {
      if (key === "gone") throw new RangeError("gone");
      return target[key];
    },
  }) as Props;
}
const p = live({ who: new Person("Ada", ["x"]) });
console.log(`${p.who}`, new Fault("a").message);
"#;

#[test]
fn a_method_that_may_not_throw_starts_no_check_over() {
    let before = velt_sema::check_rounds();
    ok_src(PROGRAM);
    // 2 when the check is started over for what the two methods' reads may throw.
    assert_eq!(velt_sema::check_rounds() - before, 1);
}
