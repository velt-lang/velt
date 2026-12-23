//! `t.next = t = new N()` keeps the old owner for the store and gives it back: no object of the
//! goldens `assign_owner_first` and `assign_owner_closure` is left. (Stored into the new object, its own field would keep it
//! alive for good.)

use std::path::Path;

mod no_window;

fn assert_all_freed(golden: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", golden])
        .current_dir(&root)
        .env("VELT_RC_STATS", "1")
        .output()
        .expect("run velt");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let blocks = (err.split_whitespace())
        .find_map(|w| w.strip_prefix("blocks="))
        .expect("the block counts");
    let (made, freed) = blocks.split_once('/').expect("made/freed");
    assert!(made.parse::<u64>().is_ok_and(|n| n > 0), "{blocks}");
    assert_eq!(made, freed);
}

#[test]
fn no_object_of_a_chained_assignment_is_left() {
    assert_all_freed("tests/golden/lang/assign_owner_first.velt");
}

#[test]
fn no_object_of_an_owner_a_function_assigns_is_left() {
    assert_all_freed("tests/golden/lang/assign_owner_closure.velt");
}
