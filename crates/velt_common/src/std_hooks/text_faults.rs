//! JavaScript's `ToString` and `ToPrimitive` of a value held as `any` (std/lang/hooks/any_text.velt,
//! any_ops.velt, `string.concat`, a proxy's in std/lang/proxy/traps.velt): a symbol, or an
//! object whose `toString` / `valueOf` return objects, throws Node's `TypeError` (#4376). Like a
//! write to a frozen value (owner decision q105), that error is a runtime fault outside the typed throw sets: these functions throw it
//! to one another as typed errors, but a call of one from any other function (a program's code,
//! the rest of std) adds nothing to what the caller throws (velt_sema `call_throws`), and
//! lowering throws the `TypeError` to the innermost `catch` of the calling function that takes
//! one, or ends the process with Node's `Uncaught TypeError: …` report (velt_vir `frozen_fault`).
//!
//! `JSON.stringify`'s errors (#4372) are such faults too: Node's own (a circular structure, a
//! bigint), and what a `toJSON`, a getter or a proxy's trap of the program throws while a value is
//! written (std/lang/hooks/json_fault.velt).

/// The functions that throw the error to one another (each calls another or throws it), by full
/// name.
pub const TEXT_FAULTS: &[&str] = &[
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
    // The text of a thrown value, which catches the error: a value without one is thrown too.
    "std/lang/hooks/thrown::thrownText",
    "std/lang/hooks/any_ops::anyPrimitive",
    "std/lang/hooks/any_ops::anyPrimitivePlain",
    "std/lang/hooks/any_ops::anyPropertyKey",
    "std/lang/hooks/any_ops::anyPrimKeep",
    "std/lang/hooks/any_ops::anyObjectNumber",
    "std/lang/hooks/any_ops::anyOperandNumber",
    "std/lang/hooks/any_ops::anyBigOperand",
    "std/lang/hooks/any_ops::anyNumberOf",
    "std/lang/hooks/any_ops::anyNumberOfBig",
    "std/lang/hooks/any_ops::anyAdd",
    "std/lang/hooks/any_ops::anyRelational",
    "std/lang/hooks/any_ops::anyLooseEq",
    "std/lang/proxy/traps::proxyText",
    "std/lang/proxy/traps::proxyPrimitive",
    "std/prelude/string::string.concat",
    // `JSON.stringify`'s (#4372): what the value's writers kept (std/lang/hooks/json_fault.velt).
    "std/lang/hooks/json_fault::jsonChecked",
    "std/lang/hooks/json_fault::jsonThrow",
    "std/encoding/json/generated::jsonThrowKept",
    "std/prelude/json/json::JSON.stringify",
    "std/prelude/json/layout::jsonListedText",
    "std/prelude/json/layout::jsonStringifyListed",
    "std/prelude/json/layout::jsonStringifySpaced",
    "std/encoding/json/write_json::writeJson",
    // `%j` in a `console.log` format string (#5249): `JSON.stringify` of the argument, typed or as
    // an `any`, and the writer of a line formatted as the program runs, which calls the second.
    "std/prelude/json/json::jsonText",
    "std/prelude/json/json_any::jsonAny",
    "std/lang/hooks/console_format_value::consoleFormatLine",
    // A refused `delete` through `any` (strict code) outside a program that defines properties
    // (velt_sema `proxy.rs` `dynamic_delete`, std/lang/hooks/proxy.velt `anyDeleteProxy`).
    "std/lang/hooks/any_object::anyDeleteFault",
    // Its symbol-key form (std/lang/hooks/any_sym.velt), calling it for a value that is no record.
    "std/lang/hooks/any_sym::anyDeleteSymFault",
    // A refused write of a symbol key through `any` (velt_sema `dynamic_write.rs`).
    "std/lang/hooks/any_sym::anySetSymFault",
];

/// Is the function named `name`, one of [`TEXT_FAULTS`], one of `JSON.stringify`'s, whose error may
/// be whatever the program's own code throws? The writer of a line formatted as the program runs
/// is one: its `%j` is `JSON.stringify` (#5249).
pub fn is_json_fault(name: &str) -> bool {
    name.contains("/json") || name == "std/lang/hooks/console_format_value::consoleFormatLine"
}

/// Is the function named `name` (its full name) one of [`TEXT_FAULTS`]?
pub fn is_text_fault(name: &str) -> bool {
    // Every name is in one of a few modules: most calls are of none of them.
    (name.starts_with("std/lang/hooks/any_")
        || name.starts_with("std/lang/hooks/thrown::")
        || name.starts_with("std/lang/proxy/traps::proxy")
        || name.starts_with("std/prelude/string::")
        || name.starts_with("std/prelude/json/")
        || name.starts_with("std/lang/hooks/json_fault::")
        || name.starts_with("std/encoding/json/write_json::")
        || name.starts_with("std/encoding/json/generated::")
        || name.starts_with("std/lang/hooks/console_format_value::"))
        && TEXT_FAULTS.contains(&name)
}
