//! A value taken as a type of which nothing is known (`x as K`) may be an object with functions in
//! its fields: every closure the program keeps in a field may then be one that goes to another task
//! (`ownership/local_async/graph/fn_fields.rs`). A text or a number is none.

mod common;

use common::programs::{err_src, ok_src};

const PROGRAM: &str = r#"
import { channel } from "velt/sync";
type Options = { shown?: () => void };
type Sent = { done: () => void };
class Marks<K> {
  list: K[] = [];
  mark<T>(x: any, t: T, f: () => void): void { this.list.push(SOURCE as K); }
}
class Keys<T> {
  marks: Marks<T> = new Marks<T>();
  drop(): void { this.marks.mark("x", "x", () => {}); }
}
async function main(): Promise<void> {
  let n = 0;
  const kept: Options = { shown: () => { n += 1; } };
  const ch = channel<Sent>(1);
  await ch.send({ done: () => {} });
  (await ch.receive())?.done();
  kept.shown?.();
  new Keys<string>().drop();
  console.log(n);
}
await main();
"#;

#[test]
fn only_what_may_hold_a_function_opens_the_fields() {
    let program = |source: &str| PROGRAM.replace("SOURCE", source);
    for source in [r#""gone""#, "`${1}`", "1", r#"("gone" as any)"#] {
        ok_src(&program(source));
    }
    for source in [
        "x",
        "(t as any)",
        "(f as any)",
        "({ shown: f } as any)",
        "([f] as any)",
    ] {
        let errors = err_src(&program(source));
        let refused = errors.contains("can be called on another thread");
        assert!(refused, "{source}: {errors}");
    }
}
