//! A call of a closure by the name of the constant that holds it throws what that closure does, not
//! what the values of its type may (lower/can_throw/ `Source::Known`).

use super::*;

const SRC: &str = "let kept: ((n: number) => number)[] = [];
const loud = (n: number): number => { if (n > 2) { throw new RangeError(\"loud\"); } return n; };
const quiet = (n: number): number => n * 2;
function byName(n: number): number { return quiet(n); }
function byLoud(n: number): number { return loud(n); }
function local(n: number): number { const add = (m: number): number => m + n; kept.push(add); return add(n) + add(1); }
function captured(n: number): number { const add = (m: number): number => m + n; const both = (m: number): number => add(m) + add(m); return both(n); }
function late(n: number): number { const both = (m: number): number => one(m) + 1; const one = (m: number): number => m + n; return both(n); }
function changed(n: number): number { let f = (m: number): number => m + n; if (n > 1) { f = loud; } return f(n); }
function given(f: (n: number) => number, n: number): number { return f(n); }
kept.push(loud, quiet);
try { for (const f of kept) { console.log(f(1)); }
console.log(byName(1), byLoud(1), local(1), captured(1), late(1), changed(1), given(quiet, 1)); } catch { console.log(\"caught\"); }
";

#[test]
fn a_call_by_name_throws_what_the_closure_does() {
    let v = lower_src(SRC);
    let throws = |name: &str| {
        let symbol = format!("_V{}{name}", name.len());
        let f = v.funcs.iter().find(|f| f.symbol == symbol);
        f.unwrap_or_else(|| panic!("no `{name}`:\n{v}")).ret != vir::Ty::F64
    };
    for name in ["byName", "local", "captured", "late"] {
        assert!(!throws(name), "{name}");
    }
    for name in ["byLoud", "changed", "given"] {
        assert!(throws(name), "{name}");
    }
}

/// A closure that is only ever called, by its constant's name, is no value of its type: one that
/// throws makes no call of another throw, and one that doesn't gives its result as a function does.
#[test]
fn a_closure_only_called_is_no_value_of_its_type() {
    let v = lower_src(
        "function check(n: number): number { const loud = (m: number): number => { if (m > 1) { throw new RangeError(\"loud\"); } return m; }; return loud(n); }
function plain(n: number): number { const add = (m: number): number => m + n; return add(n); }
function again(n: number): number { const down = (m: number): number => m <= 0 ? 0 : down(m - 1) + n; return down(n); }
function given(f: (n: number) => number, n: number): number { return f(n); }
try { console.log(check(1), plain(1), again(2), given((n) => n + 1, 1)); } catch { console.log(\"caught\"); }
",
    );
    let throws = |end: &str| {
        let f = v.funcs.iter().find(|f| f.symbol.ends_with(end));
        f.unwrap_or_else(|| panic!("no `{end}`:\n{v}")).ret != vir::Ty::F64
    };
    assert!(throws("5check"));
    for name in ["5plain", "5again", "5given"] {
        assert!(!throws(name), "{name}:\n{v}");
    }
}

/// An `any` handed on as `unknown` fails nowhere; as `object` it is asked what it is.
#[test]
fn an_any_handed_on_throws_nothing() {
    let v = lower_src(
        "function same(x: unknown): any { return x; }
function kind(x: unknown): number { return same(x) === 1 ? 1 : 2; }
function asked(x: unknown): number { const o = x as object; return o === null ? 1 : 2; }
try { console.log(kind(1), asked({ a: 1 })); } catch { console.log(\"caught\"); }
",
    );
    let throws = |end: &str| {
        let f = v.funcs.iter().find(|f| f.symbol.ends_with(end));
        f.unwrap_or_else(|| panic!("no `{end}`:\n{v}")).ret != vir::Ty::F64
    };
    assert!(!throws("4kind"));
    assert!(throws("5asked"));
}

/// What a closure calls of what its function is given is known for each instance, also through two
/// closures that call each other's names.
#[test]
fn a_known_closure_throws_by_its_functions_types() {
    let v = lower_src(
        "function twice<T>(x: T, f: (x: T) => number): number { const one = (y: T): number => f(y) + 1; const two = (y: T): number => one(y) + 1; return two(x); }
const kept: ((x: boolean) => number)[] = [(x) => { if (x) { throw new RangeError(\"loud\"); } return 1; }];
function hot(n: number): number { return twice(n, (x) => x * 2); }
function each(x: boolean): number { return twice(x, kept[0]); }
try { console.log(hot(1), each(false)); } catch { console.log(\"caught\"); }
",
    );
    let throws = |end: &str| {
        let f = v.funcs.iter().find(|f| f.symbol.ends_with(end));
        f.unwrap_or_else(|| panic!("no `{end}`:\n{v}")).ret != vir::Ty::F64
    };
    assert!(!throws("3hot"), "{v}");
    assert!(throws("4each"));
}

/// A getter or a setter that throws is no value of a function type but where std runs one on another
/// object: callbacks that take its object throw nothing by it.
#[test]
fn an_accessor_that_throws_is_no_callback() {
    let v = lower_src(
        "class Meter {
  n: number = 1;
  get level(): number { if (this.n < 0) { throw new RangeError(\"level\"); } return this.n; }
  set level(v: number) { if (v < 0) { throw new RangeError(\"negative\"); } this.n = v; }
}
function reads(f: (m: Meter) => number, m: Meter): number { return f(m); }
function writes(f: (m: Meter, v: number) => number, m: Meter): number { return f(m, 1); }
const m = new Meter();
const held: any = m;
try { m.level = 2; console.log(reads((x) => x.n * 2, m), writes((x, v) => { x.n = v; return v; }, m), held.level); } catch { console.log(\"caught\"); }
",
    );
    for name in ["_V5reads", "_V6writes"] {
        let f = v.funcs.iter().find(|f| f.symbol.ends_with(name));
        let f = f.unwrap_or_else(|| panic!("no `{name}`:\n{v}"));
        assert_eq!(f.ret, vir::Ty::F64, "{name}");
    }
}
