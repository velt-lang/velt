//! A call that says which member of a union it passes calls a copy of the function without the type
//! assertions that hold (velt_sema `call_copies.rs`), where one that fails is an error to catch.

use super::*;

/// Classes and a function `place` that tells the members of a union apart with assertions; `SIGS` its
/// overload signatures. A getter that throws, read through `any`, makes errors to catch.
const PLACE: &str = "let turns = 1;
class Odd { get value(): number { if (turns > 2) { throw new Error(\"no\"); } return 1; } }
function read(x: any): number { return x.value; }
class At { x: number; y: number; constructor(x: number, y: number) { this.x = x; this.y = y; } }
class Far { z: number; constructor(z: number) { this.z = z; } }
SIGS
function place(x: number | At | Far, y?: number): At {
  if (typeof x === \"number\") { return new At(x, y as number); }
  if (y !== undefined) { const at = x as At; return new At(at.x + 1, y); }
  const far = x as Far;
  return new At(far.z, far.z);
}
function sum(n: number): number {
  return place(place(place(n, 2), n), 3).x + place(new Far(n)).y;
}
try { console.log(read(new Odd()), sum(1)); } catch (e) { console.log(\"caught\"); }
";

const SIGS: &str = "function place(x: number, y: number): At;
function place(at: At, y: number): At;
function place(far: Far): At;";

/// How many copies of `name` there are.
fn copies(v: &vir::Program, name: &str) -> usize {
    let start = format!("{name}_23");
    let of = |f: &&vir::Function| f.symbol.contains(&start) && f.symbol.contains("_23_21");
    v.funcs.iter().filter(of).count()
}

#[test]
fn a_call_that_says_the_member_calls_what_throws_nothing() {
    for sigs in ["", SIGS] {
        let src = PLACE.replace("SIGS", sigs);
        let v = lower_src(&src);
        assert_eq!(copies(&v, "place"), 3, "{sigs}\n{v}");
        assert_eq!(user_fn(&v, "sum").ret, vir::Ty::F64, "{sigs}");
        assert_eq!(run_src(&src).stdout, "1 4\n", "{sigs}");
    }
}

/// An assertion that may fail stays an error, and its function as it is; so does one whose parameter
/// the body assigns, a generic one and one with a closure.
#[test]
fn a_function_whose_assertions_may_fail_is_not_copied() {
    let v = "let turns = 1;
const held: (() => number)[] = [];
class Odd { get value(): number { if (turns > 2) { throw new Error(\"no\"); } return 1; } }
function read(x: any): number { return x.value; }
class At { x: number; constructor(x: number) { this.x = x; } }
function wrong(x: number | string | At): number { return (x as number) + 1; }
function turned(x: number | string | At): number { x = x === 1 ? \"a\" : 2; return (x as number) + 1; }
function given<T>(x: number | string | At, t: T): number { return (x as At).x; }
function kept(x: number | string | At): number { held.push(() => 1); return (x as At).x; }
function tried(f: () => number): string { try { return `${f()}`; } catch (e) { return (e as Error).name; } }
console.log(read(new Odd()), tried(() => wrong(\"a\")), tried(() => wrong(1)), tried(() => turned(1)), tried(() => turned(5)));
console.log(tried(() => given(new At(3), 1)), tried(() => kept(new At(4))));
";
    let out = lower_src(v);
    for name in ["turned", "given", "kept"] {
        assert_eq!(copies(&out, name), 0, "{name}");
    }
    assert_eq!(copies(&out, "wrong"), 1, "the call with a number");
    let shown = "1 TypeError 2 TypeError 3\n3 4\n";
    assert_eq!(run_src(v).stdout, shown);
}

/// A cast that is read at once gives what the value has of that name, as in JavaScript, and a member
/// without it an `undefined` that isn't a number: an error to catch too.
#[test]
fn a_member_read_of_an_assertion_is_known_as_well() {
    let v = "let turns = 1;
class Odd { get value(): number { if (turns > 2) { throw new Error(\"no\"); } return 1; } }
function read(x: any): number { return x.value; }
class At { x: number; constructor(x: number) { this.x = x; } }
function many(x: number | string | At): number { return (x as At).x; }
function given(n: number): number { return many(new At(n)) + many(new At(n + 1)); }
function tried(f: () => number): string { try { return `${f()}`; } catch (e) { return (e as Error).name; } }
console.log(read(new Odd()), given(1), tried(() => many(3)));
";
    let out = lower_src(v);
    assert_eq!(copies(&out, "many"), 1, "{out}");
    assert_eq!(user_fn(&out, "given").ret, vir::Ty::F64);
    assert_eq!(run_src(v).stdout, "1 3 TypeError\n");
}

/// The calls that say the same of what the body asks share a copy, and there are eight at most: the
/// others call the function itself.
#[test]
fn a_function_has_few_copies() {
    let mut calls = String::new();
    for i in 0..12 {
        let args: Vec<String> = (0..4)
            .map(|k| {
                if i >> k & 1 == 1 {
                    "null".into()
                } else {
                    format!("{}", i + k)
                }
            })
            .collect();
        calls += &format!("  n += many({}, new At({i}));\n", args.join(", "));
    }
    let src = format!(
        "let turns = 1;
class Odd {{ get value(): number {{ if (turns > 2) {{ throw new Error(\"no\"); }} return 1; }} }}
function read(x: any): number {{ return x.value; }}
class At {{ x: number; constructor(x: number) {{ this.x = x; }} }}
function many(a: number | null, b: number | null, c: number | null, d: number | null, x: number | string | At): number {{
  let n = 0;
  if (a !== null) n += 1; if (b !== null) n += 10; if (c !== null) n += 100; if (d !== null) n += 1000;
  return n + (x as At).x;
}}
function all(): number {{
  let n = 0;
{calls}  return n;
}}
console.log(read(new Odd()), all());
"
    );
    let v = lower_src(&src);
    assert_eq!(copies(&v, "many"), 8, "{v}");
    let mut want = 0;
    for i in 0..12 {
        want += i
            + (0..4)
                .filter(|k| i >> k & 1 == 0)
                .map(|k| 10i32.pow(k))
                .sum::<i32>();
    }
    assert_eq!(run_src(&src).stdout, format!("1 {want}\n"));
}
