//! What a call through `any` throws is an `Error`, as everything thrown is, so no type of the program's
//! has to be told apart from it: a check that finds while bodies are checked that such calls throw
//! ends in the round it began. With an error type for each function these programs took 4 to 6: the
//! check started over without what those calls throw, and looked for them again. The process-wide
//! round counter (`velt_sema::check_rounds`) counts the rounds of one program: this file has one test.

mod common;

use common::programs::ok_src;

/// `again`'s clause names what its `catch` throws on. `toString` may not throw, but the closure in it
/// reads a field a proxy may stand behind.
const CLAUSE: &str = r#"function again(n: number): string throws Error {
  try { return o(n) as string; } catch (e) { throw e; }
}
"#;

const PROGRAM: &str = r#"
const thrower = (n: number): string => { if (n > 1) throw new RangeError("big"); return "t"; };
const o: any = thrower;
function again(n: number): string throws Error {
  try { return o(n) as string; } catch (e) { throw e; }
}
class Tag {
  constructor(readonly name: string, readonly tags: string[]) {}
  toString(): string { return this.tags.map((t) => t + this.name).join(); }
}
type Props = { who: Tag };
function live(props: any): Props {
  return new Proxy(props, {
    get(t: any, k: string | symbol): any { if (k === "gone") throw new RangeError("gone"); return t[k]; },
  }) as Props;
}
console.log(`${live({ who: new Tag("ann", ["x"]) }).who}`, again(1));
try { again(2); } catch (e) { console.log(String(e)); }
"#;

/// The same without a clause.
const NO_CLAUSE: &str = r#"function again(n: number): string {
  try { return o(n) as string; } catch (e) { return "c" + (e instanceof RangeError ? e.message : "?"); }
}
"#;

/// And one with a comparator that calls through the `any`.
const SORTED: &str = r#"function again(n: number): string {
  const xs = [n, 1].sort((a, b) => { o(a); return a - b; });
  return xs.join();
}
"#;

#[test]
fn calls_through_any_that_throw_take_no_round_of_their_own() {
    let rounds = |again: &str| {
        let before = velt_sema::check_rounds();
        ok_src(&PROGRAM.replace(CLAUSE, again));
        velt_sema::check_rounds() - before
    };
    assert_eq!([CLAUSE, NO_CLAUSE, SORTED].map(rounds), [1; 3]);
}
