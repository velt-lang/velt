//! A generic function over a `T[]` throws what a proxy's trap does only for the arrays that may be
//! views of a proxy (lower/can_throw/ `Source::Viewed`): one of `bool[]` returns its result plainly
//! in a program whose `f64[]`s may be.

use super::*;

/// A program with a view of a proxy that is a `number[]`, made at `VIEW`, whose trap throws.
const SRC: &str = "let boom = false;
const raw = (): any => new Proxy([1.5], { get(o: any, k: any): any { if (boom) { throw new RangeError(\"trap\"); } return o[k]; } });
function first<T>(xs: T[]): T { return xs[0]; }
function through<T>(xs: T[]): T { return first(xs); }
VIEW
try { console.log(through([true]), through(held())); } catch { console.log(\"caught\"); }
";

/// Does the instance of `through` or `first` whose symbol ends with `of` return its result as one
/// that may throw does?
fn throws(v: &vir::Program, name: &str, of: &str, plain: &vir::Ty) -> bool {
    let symbol = format!("_V{}{name}_T{}{of}", name.len(), of.len());
    let f = v.funcs.iter().find(|f| f.symbol == symbol);
    f.unwrap_or_else(|| panic!("no `{symbol}`:\n{v}")).ret != *plain
}

#[test]
fn a_generic_function_throws_for_the_arrays_that_may_be_views() {
    for view in [
        // In a body, a module's constant, a field's first value and a union.
        "function held(): number[] { return raw() as number[]; }",
        "const xs = raw() as number[]; function held(): number[] { return xs; }",
        "class A { xs = raw() as number[]; } function held(): number[] { return new A().xs; }",
        "function held(): number[] { const u = raw() as string | number[]; return typeof u === \"string\" ? [] : u; }",
    ] {
        let v = lower_src(&SRC.replace("VIEW", view));
        for name in ["first", "through"] {
            assert!(throws(&v, name, "f64", &vir::Ty::F64), "{name}, {view}");
            assert!(!throws(&v, name, "bool", &vir::Ty::Bool), "{name}, {view}");
        }
    }
}
