//! The notes of the refusals of a write to a frozen object (`object_views::check_frozen`,
//! `object_views::check_frozen_dynamic`) name what Velt doesn't test a frozen mark at yet: an
//! object type's objects carry the mark (#2623), so a write `o.f = v` of the type and a write
//! through `any` are tested, and only the other writes are refused.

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
fn a_write_by_generic_code_is_named() {
    let r = err_src(
        "interface Desc { kind: string; anon: boolean; }
const d: Desc = Object.freeze({ kind: \"fn\", anon: true });
function clear<T extends { anon: boolean }>(t: T): void { t.anon = false; }
clear(d);
console.log(d.anon);",
    );
    let want = format!("{TESTED} a write through an interface or a type parameter");
    assert!(r.contains(&want), "{r}");
}

#[test]
fn a_frozen_object_converted_to_any_names_the_write() {
    let r = err_src(
        "interface Named { name: string; }
const frozen = Object.freeze({ name: \"a\", n: 1 });
const held: any = frozen;
function rename(x: Named): void { x.name = \"b\"; }
rename({ name: \"c\" });
console.log(held.n, frozen.name);",
    );
    // An interface of fields only is an object type, which a dynamic value may be viewed as.
    let want =
        format!("{TESTED} a write of a field of `Named`, which a dynamic value may be seen as");
    assert!(r.contains(&want), "{r}");
    assert!(!r.contains("can't tell at run time"), "{r}");
}
