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
