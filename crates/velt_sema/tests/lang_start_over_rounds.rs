//! A program that compiles only with the errors of calls through `any` off everywhere: the check
//! with them off is made from nothing, and every check after it (with some of them on, then off
//! again) starts from the error sets it found (#5221, `rounds::give_up`).
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use common::programs::ok_src;

/// `make`'s error comes from a constructor, which no step that turns the errors off in some
/// functions finds; the closures give the error sets a few rounds to grow.
const PROGRAM: &str = r#"
function thrower(s: string): string {
  if (s.length > 3) throw new Error("no");
  return s;
}
const h: any = thrower;
class Shown {
  t: string;
  constructor(s: string) { this.t = h(s) as string; }
}
function make(): string { return new Shown("a").t; }
type Strict = () => string throws RangeError;
const table: Strict[] = [make];
type Step = (n: number) => Promise<number>;
class Chain {
  steps: Step[] = [];
  last: Promise<number> | null = null;
  add(s: Step): void { this.steps.push(s); }
  async run(n: number): Promise<number> {
    let v = n;
    for (const s of this.steps) { const p: Promise<number> = s(v); this.last = p; v = await p; }
    return v;
  }
}
const c = new Chain();
c.add(async (n) => { if (n > 5) throw new RangeError("far"); return n + 1; });
console.log(table[0](), await c.run(1));
try { h("long one"); } catch (e) { console.log("caught", (e as Error).message); }
"#;

#[test]
fn checks_after_the_settled_one_start_from_its_sets() {
    let before = velt_sema::check_rounds();
    ok_src(PROGRAM);
    // No type says what is thrown, so nothing found in a check changes the next one.
    assert_eq!(velt_sema::check_rounds() - before, 1);
}
