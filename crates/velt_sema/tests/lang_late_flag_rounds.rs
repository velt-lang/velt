//! A check that found while bodies were checked that calls through `any` throw, and then can't tell
//! an error of the program's own from theirs, is made again from nothing, finding it after
//! inference (`FnTypeSeeds::no_early`). One that starts over for another reason goes on so: it
//! isn't made for nothing once more. The process-wide round counter (`velt_sema::check_rounds`)
//! counts the rounds of one program: this file has one test.

mod common;

use common::programs::ok_src;

/// `again`'s clause leaves out the `any` its `catch` throws on. `toString` may not throw, but the
/// closure in it reads a field a proxy may stand behind: the start-over.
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

/// The same without a clause: only `toString` made the early find useless, which the start-over
/// turns off.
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
fn a_check_that_starts_over_finds_the_flag_where_the_one_before_did() {
    let rounds = |again: &str| {
        let before = velt_sema::check_rounds();
        ok_src(&PROGRAM.replace(CLAUSE, again));
        velt_sema::check_rounds() - before
    };
    // 6 when the check that starts over looks for it early again.
    assert_eq!(rounds(CLAUSE), 5);
    // One more each when it doesn't.
    assert_eq!(rounds(NO_CLAUSE), 4);
    assert_eq!(rounds(SORTED), 6);
}
