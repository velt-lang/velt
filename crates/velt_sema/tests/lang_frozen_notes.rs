//! The notes of the refusals of a write to a frozen object (`object_views::check_frozen`,
//! `object_views::check_frozen_dynamic`) name what Velt doesn't test a frozen mark at yet: an
//! object type's objects carry the mark (#2623), so a write `o.f = v` of the type and a write
//! through `any` are tested, in generic code too, and only the other writes are refused.

mod common;

use common::programs::err_src;

const TESTED: &str = "Velt tests a frozen mark at a write `o.f = v` of an object type and at a \
                      write through `any`, not yet at";

#[test]
fn a_write_through_an_interface_is_named() {
    let r = err_src(
        "interface Sig { aborted: boolean; check(): string; }
const s: Sig = Object.freeze({ aborted: false, check: () => \"ok\" });
s.aborted = true;
console.log(s.aborted);",
    );
    let want = "Velt tests a frozen mark on an object seen as its object type, not yet on one \
                seen as an interface (`Sig`)";
    assert!(r.contains(want), "{r}");
    assert!(!r.contains("can't tell at run time"), "{r}");
}

#[test]
fn a_write_by_a_key_in_generic_code_is_named() {
    let r = err_src(
        "interface Desc { kind: string; anon: boolean; }
const d: Desc = Object.freeze({ kind: \"fn\", anon: true });
function set<T, K extends keyof T>(t: T, k: K, v: T[K]): void { t[k] = v; }
set(d, \"anon\", false);
console.log(d.anon);",
    );
    let want = format!("{TESTED} a write through an interface or a type parameter");
    assert!(r.contains(&want), "{r}");
}

#[test]
fn a_write_reaching_a_frozen_interface_value_is_named() {
    let r = err_src(
        "interface Counter { n: number; get(): number; }
function counter(n: number): Counter {
  return { n, get(): number { return this.n; } };
}
const a = counter(1);
const frozen = Object.freeze(a);
const b = counter(2);
b.n = 3;
console.log(frozen.get(), b.get());",
    );
    assert!(
        r.contains("Velt keeps no frozen mark on an interface value (`Counter`)"),
        "{r}"
    );
    assert!(!r.contains("without type parameters"), "{r}");
}
