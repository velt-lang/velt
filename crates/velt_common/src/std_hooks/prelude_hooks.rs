//! The rows of the hook table for the prelude's internal functions sema calls by role (#2197):
//! `console.log`'s format specifiers of an `any` (std/prelude/console_format.velt, `%j` through
//! std/prelude/json), `JSON.stringify` with a replacer that is a `Function` or returns `any`
//! (std/prelude/json/this_walk.velt, layout.velt) and a comparison of a `BigInt` with a number
//! (std/prelude/bigint/convert.velt). They are prelude functions no program can name, not
//! exported; sema finds each by its row (`velt_sema` `console_format.rs`, `json_layout.rs`,
//! `bigint_call.rs`), so renaming or changing one in std fails `velt_sema`'s test of the table.
//! The prelude's exported functions sema also calls (`promiseResolve`, `typeIs`, …) are API a
//! program names itself, not rows. Kept apart from the rest of the table ([`super`]), which
//! [`with_prelude_hooks`] gives on, with these rows after it, to `with_drop_hooks!`.

/// `with_drop_hooks!` over the rows given, then these.
macro_rules! with_prelude_hooks {
    ($($rows:tt)*) => {
        with_drop_hooks! {
            $($rows)*
            /// `%s` of an `any` in `console.log`'s format.
            console_string => prelude_console_format, "consoleString", sig((&any) -> string);
            /// `%d` of an `any`: `Number(x)`, `NaN` for a symbol.
            console_number => prelude_console_format, "consoleNumber", sig((&any) -> f64);
            /// `%i` of a number: `parseInt(String(n))`.
            console_integer => prelude_console_format, "consoleInteger", sig((f64) -> f64);
            /// `%f` of a number: `parseFloat(String(n))`.
            console_float => prelude_console_format, "consoleFloat", sig((f64) -> f64);
            /// `%j` of a typed value: its `JSON.stringify`.
            json_text => prelude_json, "jsonText", sig(<A>(&A) -> string);
            /// `%j` of an `any`: `undefined` where `JSON.stringify` gives it.
            json_any => prelude_json_any, "jsonAny", sig((&any) -> string);
            /// `JSON.stringify(value, f)` with a replacer `f` of type `Function`, called with the
            /// object holding the member as `this` (#3943).
            json_stringify_this => prelude_json_this_walk, "jsonStringifyThis", sig((move any, &Function) -> string throws union(RangeError, TypeError));
            /// A replacer returning `any` as a `JsonReplacer` (#3871).
            json_replacer_of_any => prelude_json_layout, "jsonReplacerOfAny", sig((move Fn((string, any) -> any)) -> Fn((string, JsonValue) -> or_undefined(JsonValue)));
            /// `b < x` and the other comparisons of a `BigInt` with a number.
            big_int_compare_number => prelude_bigint_convert, "bigIntCompareNumber", sig((&BigInt, f64) -> f64);
        }
    };
}
