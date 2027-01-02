//! The `RangeError`s of std's methods for an argument out of range (`s.repeat(-1)`,
//! `x.toFixed(101)`, `new Date(NaN).toISOString()`, #4186): runtime faults, as the `TypeError`s of
//! `fault_variants.rs` are, and through the same means. Each function below stops the program with
//! its `RangeError`; its variant, a hook with the same parameters and passing modes, throws it.
//! The type of the function says nothing of the error, so a callback or a task may call it. A call
//! in a `try` with a `catch` of the same function types that `catch` as one that takes a
//! `RangeError` (velt_sema `range_faults.rs`), and lowering calls the variant where the `catch`
//! does, or where the function may throw: its caller's `catch` takes the error then (velt_vir
//! `fault_variants.rs`). A call whose checked argument is a literal in range raises
//! nothing and changes nothing.

use crate::pure_std::ArgRange;

/// A std function that stops with a `RangeError`, by its full name, and its variant.
#[derive(Clone, Copy, Debug)]
pub struct RangeFault {
    pub function: &'static str,
    /// The variant's entry in the hook table, by its full name.
    pub variant: &'static str,
    /// What passes as a literal argument, where one argument decides (the receiver is argument
    /// 0; an argument left out passes).
    pub passes: Option<ArgRange>,
}

const fn fault(
    function: &'static str,
    variant: &'static str,
    passes: Option<ArgRange>,
) -> RangeFault {
    RangeFault {
        function,
        variant,
        passes,
    }
}

/// Argument 1 from `min` to `max`.
const fn first(min: u128, max: u128) -> Option<ArgRange> {
    Some(ArgRange { index: 1, min, max })
}

/// The functions, with their variants.
pub const RANGE_FAULTS: [RangeFault; 22] = [
    fault(
        "std/prelude/string::string.repeat",
        "std/lang/hooks/range_text::repeatOrThrow",
        // A short text this many times is no string too long.
        first(0, 1000),
    ),
    fault(
        "std/prelude/string::string.padStart",
        "std/lang/hooks/range_text::padStartOrThrow",
        first(0, 1_000_000),
    ),
    fault(
        "std/prelude/string::string.padEnd",
        "std/lang/hooks/range_text::padEndOrThrow",
        first(0, 1_000_000),
    ),
    fault(
        "std/prelude/string::String.fromCodePoint",
        "std/lang/hooks/range_text::fromCodePointOrThrow",
        None,
    ),
    fault(
        "std/prelude/number::f64.toExponential",
        "std/lang/hooks/range_number::toExponentialOrThrow",
        first(0, 100),
    ),
    fault(
        "std/prelude/number::f64.toPrecision",
        "std/lang/hooks/range_number::toPrecisionOrThrow",
        first(1, 100),
    ),
    fault(
        "std/lang/hooks/number::f64ToString",
        "std/lang/hooks/range_number::f64ToStringOrThrow",
        first(2, 36),
    ),
    fault(
        "std/lang/hooks/number::i64ToString",
        "std/lang/hooks/range_number::i64ToStringOrThrow",
        first(2, 36),
    ),
    fault(
        "std/lang/hooks/number::u64ToString",
        "std/lang/hooks/range_number::u64ToStringOrThrow",
        first(2, 36),
    ),
    fault(
        "std/lang/number/to_fixed::f64.toFixed",
        "std/lang/hooks/range_fixed::toFixedOrThrow",
        first(0, 100),
    ),
    fault(
        "std/prelude/date::Date.toISOString",
        "std/lang/hooks/range_date::toIsoStringOrThrow",
        // Of a date made of a literal right there (velt_sema `range_literals.rs`).
        Some(ArgRange {
            index: 0,
            min: 0,
            max: 8_640_000_000_000_000,
        }),
    ),
    fault(
        "std/prelude/array_edit::T[].with",
        "std/lang/hooks/range_array::arrayWithOrThrow",
        None,
    ),
    // `xs.length = n`.
    fault(
        "std/prelude/array_edit::T[].set length",
        "std/lang/hooks/range_array::arrayLengthOrThrow",
        first(0, u32::MAX as u128),
    ),
    // `new Array(n).fill(v)`.
    fault(
        "std/lang/hooks/array::arrayFilled",
        "std/lang/hooks/range_array::arrayFilledOrThrow",
        Some(ArgRange {
            index: 0,
            min: 0,
            max: u32::MAX as u128,
        }),
    ),
    fault(
        "std/lang/map/iterator_slices::iterTake",
        "std/lang/hooks/range_iter::iterTakeOrThrow",
        first(0, u32::MAX as u128),
    ),
    fault(
        "std/lang/map/iterator_slices::iterDrop",
        "std/lang/hooks/range_iter::iterDropOrThrow",
        first(0, u32::MAX as u128),
    ),
    // The checks before a call through `any` (velt_sema `any_range.rs`).
    fault(
        "std/lang/hooks/any_range::anyRangePass",
        "std/lang/hooks/any_range::anyRangeOrThrow",
        None,
    ),
    fault(
        "std/lang/hooks/any_range::anyLengthPass",
        "std/lang/hooks/any_range::anyLengthOrThrow",
        None,
    ),
    fault(
        "std/lang/hooks/any_range::anyTimePass",
        "std/lang/hooks/any_range::anyTimeOrThrow",
        None,
    ),
    // Those of a `TypeError`, by the same means.
    fault(
        "std/lang/hooks/any_range::anyEmptyPass",
        "std/lang/hooks/any_range::anyEmptyOrThrow",
        None,
    ),
    fault(
        "std/lang/hooks/any_args::anyArgPass",
        "std/lang/hooks/any_args::anyArgOrThrow",
        None,
    ),
    fault(
        "std/lang/hooks/any_range::anyMemberPass",
        "std/lang/hooks/any_range::anyMemberOrThrow",
        None,
    ),
];

/// The entry of the function named `name` (its full name), when it has one.
pub fn range_fault(name: &str) -> Option<&'static RangeFault> {
    if !name.starts_with("std/") {
        return None;
    }
    RANGE_FAULTS.iter().find(|f| f.function == name)
}

/// The variant of the function of `f` for a call whose error no `catch` of the same function takes: that
/// of a `catch`, or one that refuses less, where Node refuses what a program of Velt's may ask for.
pub fn leaving_variant(f: &RangeFault) -> &'static str {
    match f.variant {
        "std/lang/hooks/range_array::arrayFilledOrThrow" => {
            "std/lang/hooks/range_array::arrayFilledLeaving"
        }
        v => v,
    }
}

/// Does a call of `f` with arguments `literals` (each an integer literal's value, `None` for any
/// other expression) raise nothing?
pub fn literal_passes(f: &RangeFault, literals: &[Option<u128>]) -> bool {
    let Some(r) = f.passes else {
        return false;
    };
    match literals.get(r.index) {
        None => true,
        Some(v) => v.is_some_and(|v| (r.min..=r.max).contains(&v)),
    }
}
