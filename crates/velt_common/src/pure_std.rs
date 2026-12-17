//! Std functions a module constant's initializer may call as pure (#4894), though the check of
//! a constant's initializer (velt_sema `body/pure_init.rs`) can't show it: their bodies loop over
//! digits or tables and read memory, which the check refuses in general. Each computes its result
//! from its arguments alone (no effects, no state, the same result for the same arguments, nothing
//! the run-time locale changes). A call of one is pure where its arguments pass the function's own
//! checks ([`ArgRange`]), so an error the function throws for its arguments (`toFixed`'s
//! `RangeError`) is never moved from the module's start, where Node throws it, to a later use. The
//! prebuilt hooks marked pure are listed apart (`std_hooks::prebuilt` `pure`).

/// A std function marked pure, by its qualified name (`std/lang/number/to_fixed::f64.toFixed`),
/// and what a call's arguments must be for the call to be pure.
#[derive(Clone, Copy, Debug)]
pub struct PureFn {
    pub qualified: &'static str,
    /// The argument the function checks, where it throws for some values; `None`: it throws for
    /// none.
    pub check: Option<ArgRange>,
}

/// A call is pure only where argument `index` (the receiver of a method is argument 0) is an
/// integer literal from `min` to `max`, or is left to its default (which passes).
#[derive(Clone, Copy, Debug)]
pub struct ArgRange {
    pub index: usize,
    pub min: u128,
    pub max: u128,
}

/// `digits` of `toFixed` (std/lang/number/to_fixed.velt): 0 to 100, else a `RangeError`.
const TO_FIXED_DIGITS: Option<ArgRange> = Some(ArgRange {
    index: 1,
    min: 0,
    max: 100,
});

/// The std functions marked pure (velt_sema's test `pure_std.rs` checks that each names a
/// function).
pub const PURE_STD: &[PureFn] = &[
    PureFn {
        qualified: "std/lang/number/to_fixed::f64.toFixed",
        check: TO_FIXED_DIGITS,
    },
    PureFn {
        qualified: "std/lang/number/to_fixed::f32.toFixed",
        check: TO_FIXED_DIGITS,
    },
    // The CLDR root collation, from tables in std: the same order on every machine, where Node's
    // own `localeCompare` follows the host's locale.
    PureFn {
        qualified: "std/lang/string/collate::string.localeCompare",
        check: None,
    },
];

/// Is a call of `f` with arguments `literals` (each an integer literal's value, `None` for any
/// other expression; fewer than the parameters where the rest are left to their defaults) one
/// that `f`'s own checks pass?
pub fn call_passes(f: &PureFn, literals: &[Option<u128>]) -> bool {
    match f.check {
        None => true,
        Some(r) => match literals.get(r.index) {
            None => true,
            Some(Some(v)) => (r.min..=r.max).contains(v),
            Some(None) => false,
        },
    }
}

/// The module of qualified name `qualified` (`std/lang/number/to_fixed`).
pub fn module_of(qualified: &str) -> &str {
    qualified.rsplit_once("::").map_or(qualified, |(m, _)| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checked_argument_passes_only_as_a_literal_in_range() {
        let f = &PURE_STD[0];
        assert!(call_passes(f, &[None, Some(2)]));
        assert!(call_passes(f, &[None, Some(0)]));
        assert!(call_passes(f, &[None, Some(100)]));
        assert!(call_passes(f, &[None]), "left to its default");
        assert!(!call_passes(f, &[None, Some(101)]));
        assert!(!call_passes(f, &[None, None]), "not a literal");
        assert!(call_passes(&PURE_STD[2], &[None, None]));
        assert_eq!(module_of(f.qualified), "std/lang/number/to_fixed");
    }
}
