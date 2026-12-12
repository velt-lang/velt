//! JavaScript's `ToString` and `ToPrimitive` of a value held as `any` (std/lang/hooks/any_text.velt,
//! any_ops.velt, `string.concat`, a proxy's in std/lang/proxy/traps.velt): a symbol, or an
//! object whose `toString` / `valueOf` return objects, throws Node's `TypeError` (#4376). Like a
//! write to a frozen value (owner decision q105), that error is a runtime fault outside the typed throw sets: these functions throw it
//! to one another as typed errors, but a call of one from any other function (a program's code,
//! the rest of std) adds nothing to what the caller throws (velt_sema `call_throws`), and
//! lowering throws the `TypeError` to the innermost `catch` of the calling function that takes
//! one, or ends the process with Node's `Uncaught TypeError: …` report (velt_vir `frozen_fault`).

/// The functions that throw the error to one another (each calls another or throws it), by full
/// name.
pub const TEXT_FAULTS: [&str; 25] = [
    "std/lang/hooks/any_text::anyString",
    "std/lang/hooks/any_text::anyConcatText",
    "std/lang/hooks/any_text::anyConcatPlain",
    "std/lang/hooks/any_text::anyPrimText",
    "std/lang/hooks/any_text::anyPrimTry",
    "std/lang/hooks/any_text::anyText",
    "std/lang/hooks/any_text::anyRecordText",
    "std/lang/hooks/any_text::anyRecordConcat",
    "std/lang/hooks/any_text::anyJoin",
    "std/lang/hooks/any_text::anyJoinMethod",
    "std/lang/hooks/any_text::anyJoinNone",
    "std/lang/hooks/any_text::anyJoinSeen",
    "std/lang/hooks/any_ops::anyPrimitive",
    "std/lang/hooks/any_ops::anyPrimitivePlain",
    "std/lang/hooks/any_ops::anyPrimKeep",
    "std/lang/hooks/any_ops::anyObjectNumber",
    "std/lang/hooks/any_ops::anyOperandNumber",
    "std/lang/hooks/any_ops::anyNumberOf",
    "std/lang/hooks/any_ops::anyNumberOfBig",
    "std/lang/hooks/any_ops::anyAdd",
    "std/lang/hooks/any_ops::anyRelational",
    "std/lang/hooks/any_ops::anyLooseEq",
    "std/lang/proxy/traps::proxyText",
    "std/lang/proxy/traps::proxyPrimitive",
    "std/prelude/string::string.concat",
];

/// Is the function named `name` (its full name) one of [`TEXT_FAULTS`]?
pub fn is_text_fault(name: &str) -> bool {
    // Every name is in one of four modules: most calls are of none of them.
    (name.starts_with("std/lang/hooks/any_")
        || name.starts_with("std/lang/proxy/traps::proxy")
        || name.starts_with("std/prelude/string::"))
        && TEXT_FAULTS.contains(&name)
}
