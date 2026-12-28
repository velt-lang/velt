//! A body that asked something of the whole program before the answer was known is checked again in
//! the same round (velt_sema `asked_facts`), where the whole program was checked once more: one
//! round fewer, and the same program. Whole and by std's unit.

mod no_window;

use std::path::Path;

/// Goldens whose only reason for another round is a body that asked too early.
const ONE_ROUND: &[&str] = &[
    // Whether the program makes a view of a union (`union_views`).
    "lang/union_view_class.velt",
    "lang/union_view_forms.velt",
    "lang/union_view_generic.velt",
    "lang/union_view_literal_stale_panics.velt",
    "lang/union_view_same_object.velt",
    "lang/union_view_stale_panics.velt",
    "lang/union_view_whole.velt",
    // Which types' objects may be frozen when they are written (`freezable`): plain and through `any`,
    // a record and an interface, in a loop and a `catch`, arrays, and next to a script's own
    // functions, whose notes stay.
    "lang/any_delete_frozen.velt",
    "lang/array_freeze_mark.velt",
    "lang/catch_later_return.velt",
    "lang/frozen_expected_written_generic.velt",
    "lang/frozen_iface_write_elsewhere.velt",
    "lang/frozen_record_view_written.velt",
    "lang/frozen_reuse_loop_closure.velt",
    "lang/frozen_target_set_trap.velt",
    "lang/object_freeze_mark_forms.velt",
    "lang/object_is_frozen_iface_value.velt",
    // Whether a write to a record counts what the object it is a view of refuses (`throws::record_views`).
    "lang/any_enum_proxy.velt",
    "lang/record_json_index_order.velt",
    "lang/symbol_keys_asserted.velt",
    "lang/tuple_view_elements.velt",
    "std/json_function_members.velt",
];

/// Those where that takes another round after all: a body checked again throws something else and
/// another one had read its errors, or the question comes from outside the bodies.
const FALLS_BACK: &[&str] = &[
    "lang/proxy_record_throws_whole.velt",
    "lang/record_wide_view_calls.velt",
    "lang/union_view_literal.velt",
    "lang/union_view_literal_annotated.velt",
];

/// The VIR of golden `name`, and how many rounds its check took: `round` as before, by
/// `VELT_ASKED_ROUND=1`; `units`: `VELT_UNITS`.
fn built(name: &str, round: bool, units: &str) -> (String, usize) {
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--emit=vir", name])
        .current_dir(goldens)
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS", units)
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_ASKED_ROUND");
    if round {
        cmd.env("VELT_ASKED_ROUND", "1");
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{name}: {said}");
    let starts = |l: &&str| l.starts_with("velt-sema: round ") && l.contains(" starts: ");
    let rounds = said.lines().filter(starts).count();
    (String::from_utf8_lossy(&out.stdout).into_owned(), rounds)
}

/// [`ONE_ROUND`], each way of `units`.
fn one_round_and_the_same_program(units: &str) {
    for name in ONE_ROUND {
        let (now, rounds) = built(name, false, units);
        let (before, more) = built(name, true, units);
        assert_eq!((rounds, more), (1, 2), "{name}, VELT_UNITS={units}");
        assert!(now == before, "{name}, VELT_UNITS={units}: other VIR");
    }
}

#[test]
fn what_cannot_be_checked_again_alone_takes_a_round() {
    for name in FALLS_BACK {
        let (now, rounds) = built(name, false, "off");
        let (before, _) = built(name, true, "off");
        assert!(rounds > 1, "{name}: {rounds} rounds");
        assert!(now == before, "{name}: other VIR");
    }
}

#[test]
fn whole() {
    one_round_and_the_same_program("off");
}

#[test]
fn by_the_unit() {
    one_round_and_the_same_program("always");
}
