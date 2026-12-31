//! In `velt dev` each function of the files that are edited counts as one that throws in a program with
//! views (lower/can_throw/array_views.rs `is_edited`), so that an edit of one leaves the code of who calls
//! it as it was.

use super::*;

/// `pair` with the body `BODY`: a pair cast from an `any` is a view, or none is (`CAST`).
const SRC: &str = "type Box = { at: [number, string[]] };
const held: any = { at: [1, [\"a\"]], z: 1 };
CAST
function pair(n: number): [number, string[]] { BODY }
function plain(n: number): number { return n + 1; }
try { console.log(pair(1)[0], plain(2)); } catch { console.log(\"caught\"); }
";

const VIEW: &str = "const box = held as Box; console.log(box.at[0]);";

/// What `pair` and `plain` return, in a program that is edited or not.
fn returns(cast: &str, body: &str, edited: bool) -> [vir::Ty; 2] {
    let src = SRC.replace("CAST", cast).replace("BODY", body);
    let (p, sm) = std_src::check_src_map(&src, None);
    let std = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let all = |_: &std::path::Path| true;
    let opts = crate::LowerOptions {
        source_map: Some(&sm),
        std_root: Some(&std),
        edited_files: match edited {
            true => Some(&all),
            false => None,
        },
        ..Default::default()
    };
    let v = crate::lower_with(&p, &opts);
    ["pair", "plain"].map(|f| user_fn(&v, f).ret.clone())
}

#[test]
fn an_edited_function_throws_whatever_it_does() {
    let literal = "return [n, [\"b\"]];";
    let pushes = "const made: [number, string[]] = [n, [\"b\"]]; made[1].push(\"c\"); return made;";
    // What a view refuses goes by the body, where nothing is edited.
    let [pair, plain] = returns(VIEW, literal, false);
    let [other, same] = returns(VIEW, pushes, false);
    assert_ne!(pair, other);
    assert_eq!([&plain, &same], [&vir::Ty::F64; 2]);
    // A function that is edited returns as one that throws, with the one body and the other.
    let [now, also] = returns(VIEW, literal, true);
    assert_ne!(now, pair);
    assert_ne!(also, plain);
    assert_eq!(returns(VIEW, pushes, true), [now, also]);
    // Without a view it is what it does that counts.
    assert_eq!(returns("", literal, true), returns("", literal, false));
}
