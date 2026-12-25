//! The rows of the hook table for the prelude's internal functions sema calls by role (#2197):
//! `console.log`'s format specifiers of an `any` (std/prelude/console_format.velt, `%j` through
//! std/prelude/json), `JSON.stringify` with a replacer, a replacer array or `space`, and a
//! replacer that returns `any` (std/prelude/json/this_walk.velt, layout.velt), `BigInt(x)` and a
//! comparison of a `BigInt` with a number (std/prelude/bigint/convert.velt), `Math.min` and
//! `Math.max` of plain arguments (std/prelude/math.velt; of `f32`s, and `Math.sign` of one,
//! std/lang/hooks/math_f32.velt),
//! and a generator widened to a wider error type (std/prelude/iter.velt, async_generator.velt). They are prelude functions no program
//! can name, not exported; sema finds each by its row (`Ctx::hook_fn`), so renaming or changing
//! one in std fails `velt_sema`'s test of the table.
//! Not rows, on purpose: the prelude's exported functions sema also calls (`promiseResolve`,
//! `typeIs`, …), API a program names itself; the backends' intrinsics std declares
//! (`velt_math_to_int32`, `velt_math_clz32`), which are no definitions; and the hooks sema
//! asks for only where the program has their module (`typedApplyList`, `tupleElements`, the
//! frozen-write errors), whose absence means the program needs none. Kept apart from the rest of
//! the table ([`super`]), which [`with_prelude_hooks`] gives on, with these rows after it, to
//! `with_drop_hooks!`. With them, the rows of a format string known only as the program runs
//! (#4542), in the on-demand modules std/lang/hooks/console_format_plan.velt,
//! console_format_value.velt, console_format_scalars.velt and console_format_typed.velt.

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
            /// Does a format string known only as the program runs format its line (#4542)?
            console_formats => lang_hooks_console_format_plan, "consoleFormats", sig((&string) -> bool);
            /// The line of such a format string and its arguments as `any`; what `%j`'s
            /// `JSON.stringify` throws is thrown (a fault, `text_faults.rs`), as for the two below.
            console_format_line => lang_hooks_console_format_value, "consoleFormatLine", sig((&string, &[any]) -> string throws any);
            /// The line when the arguments are all numbers, strings, booleans, `null`, `undefined`.
            console_format_scalars => lang_hooks_console_format_scalars, "consoleFormatScalars", sig((&string, &[any]) -> string);
            /// The line when the arguments are all of type `number`, an integer, `boolean`, `string`.
            console_format_typed => lang_hooks_console_format_typed, "consoleFormatTyped", sig((&string, &[u8], &[f64], &[string]) -> string);
            /// `consoleFormatTyped` when no argument is a `string`: without a string's conversions.
            console_format_numeric => lang_hooks_console_format_typed, "consoleFormatNumeric", sig((&string, &[u8], &[f64], &[string]) -> string);
            /// `consoleFormats` of a first argument that may hold a string (`any`, `string | null`),
            /// and the string it holds when it does.
            console_formats_any => lang_hooks_console_format_plan, "consoleFormatsAny", sig((&any) -> bool);
            console_format_string => lang_hooks_console_format_plan, "consoleFormatString", sig((&any) -> string);
            /// `%j` of a typed value: its `JSON.stringify`.
            json_text => prelude_json, "jsonText", sig(<A>(&A) -> string throws any);
            /// `%j` of an `any`: `undefined` where `JSON.stringify` gives it.
            json_any => prelude_json_any, "jsonAny", sig((&any) -> string throws any);
            /// `JSON.stringify(value, null, space)`: the value's text laid out with `space` (its
            /// gap and whether it has one), the arguments evaluated before the value is written.
            json_stringify_spaced => prelude_json_layout, "jsonStringifySpaced", sig(<A>(&A, &tuple(string, bool)) -> string throws any);
            /// `JSON.stringify(value, keys, space)` with a replacer array (its JSON text): the
            /// value written while the list applies (#3767), laid out with it and `space`.
            json_stringify_listed => prelude_json_layout, "jsonStringifyListed", sig(<A>(&A, move string, &tuple(string, bool)) -> string throws any);
            /// `JSON.stringify(value, f, space)` with a replacer function: its walk
            /// (`jsonStringifyReplaced`, #3774), laid out with `space`.
            json_stringify_replaced_spaced => prelude_json_layout, "jsonStringifyReplacedSpaced", sig(<A>(&A, &Fn((string, JsonValue) -> or_undefined(JsonValue)), &tuple(string, bool)) -> string throws union(RangeError, TypeError));
            /// `JSON.stringify(value, f, space)` with a replacer returning `any` (#3871): Node's
            /// walk over the value as an `any`, `f` given each value itself when the walk reaches
            /// it (#4655), lent to it, not kept (#3943).
            json_stringify_replaced_any_spaced => prelude_json_this_walk, "jsonStringifyReplacedAnySpaced", sig(<A>(&A, &Fn((string, any) -> any), &tuple(string, bool)) -> string throws union(RangeError, TypeError));
            /// `JSON.stringify(value, f, space)` with a replacer `f` of type `Function`, called
            /// with the object holding the member as `this` (#3943), laid out with `space`.
            json_stringify_this_spaced => prelude_json_this_walk, "jsonStringifyThisSpaced", sig((move any, &Function, &tuple(string, bool)) -> string throws union(RangeError, TypeError));
            /// `b < x` and the other comparisons of a `BigInt` with a number.
            big_int_compare_number => prelude_bigint_convert, "bigIntCompareNumber", sig((&BigInt, f64) -> f64);
            /// `BigInt(s)` of a string.
            big_int_of_string => prelude_bigint_convert, "bigIntOfString", sig((&string) -> BigInt throws SyntaxError);
            /// `BigInt(b)` of a boolean.
            big_int_of_boolean => prelude_bigint_convert, "bigIntOfBoolean", sig((bool) -> BigInt);
            /// `BigInt(x)` of a number.
            big_int_of_number => prelude_bigint_convert, "bigIntOfNumber", sig((f64) -> BigInt throws RangeError);
            /// The keys of a replacer array of strings, as their JSON text.
            json_keys => prelude_json_layout, "jsonKeys", sig((&[string]) -> string);
            /// The keys of a replacer array of numbers, as their JSON text.
            json_number_keys => prelude_json_layout, "jsonNumberKeys", sig((&[f64]) -> string);
            /// The keys of a replacer held as an `any` (or of mixed types), read as Node reads them.
            json_any_keys => prelude_json_layout, "jsonAnyKeys", sig((&any) -> string throws TypeError);
            /// A string `space`: its gap and whether lines break.
            json_space_of_string => prelude_json_layout, "jsonSpaceOfString", sig((&string) -> tuple(string, bool));
            /// A number `space`: its gap and whether lines break.
            json_space_of_number => prelude_json_layout, "jsonSpaceOfNumber", sig((f64) -> tuple(string, bool));
            /// `Math.min(a, b, …)` of two or more numbers: a balanced tree of these.
            math_min2 => prelude_math, "min2", sig((f64, f64) -> f64);
            /// `Math.max(a, b, …)` of two or more numbers.
            math_max2 => prelude_math, "max2", sig((f64, f64) -> f64);
            /// `Math.min(a, b, …)` whose result is an `f32` (body/expr/math_f32.rs): as `math_min2`.
            math_min_f32 => lang_hooks_math_f32, "minF32", sig((f32, f32) -> f32);
            /// `Math.max(a, b, …)` whose result is an `f32`.
            math_max_f32 => lang_hooks_math_f32, "maxF32", sig((f32, f32) -> f32);
            /// `Math.sign(x)` of an `f32`.
            math_sign_f32 => lang_hooks_math_f32, "signF32", sig((f32) -> f32);
            /// `Math.exp(x)` of an `f32`, and its other functions with an algorithm for `f32`s: the bits
            /// of the number's result rounded (std/lang/hooks/math_f32_exp.velt).
            math_exp_f32 => lang_hooks_math_f32_exp, "expF32", sig((f32) -> f32);
            math_expm1_f32 => lang_hooks_math_f32_exp, "expm1F32", sig((f32) -> f32);
            math_sinh_f32 => lang_hooks_math_f32_exp, "sinhF32", sig((f32) -> f32);
            math_cosh_f32 => lang_hooks_math_f32_exp, "coshF32", sig((f32) -> f32);
            math_tanh_f32 => lang_hooks_math_f32_exp, "tanhF32", sig((f32) -> f32);
            math_log_f32 => lang_hooks_math_f32_log, "logF32", sig((f32) -> f32);
            math_log2_f32 => lang_hooks_math_f32_log, "log2F32", sig((f32) -> f32);
            math_log10_f32 => lang_hooks_math_f32_log, "log10F32", sig((f32) -> f32);
            math_sin_f32 => lang_hooks_math_f32_trig, "sinF32", sig((f32) -> f32);
            math_cos_f32 => lang_hooks_math_f32_trig, "cosF32", sig((f32) -> f32);
            math_tan_f32 => lang_hooks_math_f32_trig, "tanF32", sig((f32) -> f32);
            /// A `Generator<T, E>` where a `Generator<T, F>` is expected: what it throws widened.
            generator_widen => prelude_iter, "generatorWiden", sig(<A, B, C>(move Generator(A, B, never)) -> Generator(A, C, never) throws C);
            /// An `AsyncGenerator<T, E>` where an `AsyncGenerator<T, F>` is expected.
            async_generator_widen => prelude_async_generator, "asyncGeneratorWiden", sig(async <A, B, C>(move AsyncGenerator(A, B)) -> AsyncGenerator(A, C) throws C);
            /// A `Generator<T, any>` of a program whose calls through `any` throw where an `Iterable<T>` is expected.
            generator_ending => prelude_iter, "generatorEnding", sig(<A, B>(move Generator(A, B, never)) -> EndingGenerator(A, B));
            /// An `AsyncGenerator<T, any>` where an `AsyncIterable<T>` is expected, as `generator_ending`.
            async_generator_ending => prelude_async_generator, "asyncGeneratorEnding", sig(<A, B>(move AsyncGenerator(A, B)) -> EndingAsyncGenerator(A, B));
            /// An `Iterable<T, E>` where an `Iterable<T, F>` is expected: what it throws widened.
            iterable_widen => prelude_iter, "iterableWiden", sig(<A, B, C>(move Iterable(A, B)) -> WidenedIterable(A, B, C));
            /// An `Iterator<T, E>` where an iterator that throws `F` is expected.
            iterator_widen => prelude_iter, "iteratorWiden", sig(<A, B, C>(move Iterator(A, B)) -> WidenedIterator(A, B, C));
            /// An `AsyncIterable<T, E>` where an `AsyncIterable<T, F>` is expected.
            async_iterable_widen => prelude_async_generator, "asyncIterableWiden", sig(<A, B, C>(move AsyncIterable(A, B)) -> WidenedAsyncIterable(A, B, C));
            /// An `AsyncIterator<T, E>` where an async iterator that throws `F` is expected.
            async_iterator_widen => prelude_async_generator, "asyncIteratorWiden", sig(<A, B, C>(move AsyncIterator(A, B)) -> WidenedAsyncIterator(A, B, C));
        }
    };
}
