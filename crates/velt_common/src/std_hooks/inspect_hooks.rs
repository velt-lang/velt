//! `console.log`'s rows of the hook table that every type shares: the cycle marks of
//! std/lang/hooks/inspect_cycles.velt (`<ref *1>`, `[Circular *1]`) and what inspect.velt writes
//! alike for every value (quoted strings, keys, arrays, the depth limit). Kept apart from the rest
//! of the table ([`super`]), which [`with_inspect_hooks`] gives on, with these rows after it, to
//! `with_stdout_hooks!`.

/// `with_stdout_hooks!` over the rows given, then these.
macro_rules! with_inspect_hooks {
    ($($rows:tt)*) => {
        with_stdout_hooks! {
            $($rows)*
            // inspect_cycles.velt: `<ref *1>` and `[Circular *1]`, checked only where a live type can hold
            // itself (velt_sema `live_constructs.rs`); lowering tracks no cycle where they are unchecked.
            /// The start of a top-level value: the numbering starts over.
            inspect_begin => lang_hooks_inspect_cycles, "inspectBegin", sig(() -> void), lowered, fallback,
                constructs(Format, Dynamic);
            /// The end of a top-level value: the numbering's block is given back.
            inspect_end => lang_hooks_inspect_cycles, "inspectEnd", sig(() -> void), lowered, fallback,
                constructs(Format, Dynamic);
            /// Before a user's custom inspect: the state, saved for `inspect_restore` and left empty.
            inspect_save => lang_hooks_inspect_cycles, "inspectSave", sig(() -> u64), lowered, fallback,
                constructs(Format, Dynamic);
            /// After a user's custom inspect: the state `inspect_save` saved, back.
            inspect_restore => lang_hooks_inspect_cycles, "inspectRestore", sig((u64) -> void), lowered,
                fallback, constructs(Format, Dynamic);
            /// The start of an object that may hold itself: false after `[Circular *N]` when it is open.
            inspect_enter => lang_hooks_inspect_cycles, "inspectEnter", sig((&mut string, u64) -> bool),
                lowered, fallback, constructs(Format, Dynamic);
            /// The end of the innermost object `inspect_enter` started: its `<ref *N> ` prefix.
            inspect_leave => lang_hooks_inspect_cycles, "inspectLeave", sig((&mut string) -> void),
                lowered, fallback, constructs(Format, Dynamic);
            /// Past the depth limit: `[Circular *N]` (true) when the object is being printed.
            inspect_circular => lang_hooks_inspect_cycles, "inspectCircular", sig((&mut string, u64) -> bool),
                lowered, fallback, constructs(Format, Dynamic);
            /// An object that may hold itself: the depth limit and the cycle check, before its fields.
            open_object => lang_hooks_inspect_cycles, "openObject", sig((&mut string, &string, u64, u32) -> bool),
                lowered, fallback, constructs(Format, Dynamic);

            // inspect_error.velt: an error as Node prints it, checked only where live code prints a
            // value that may hold one (velt_sema `live_errors.rs`); lowering writes one as any other
            // object where they are unchecked.
            /// `(e, cls)`: the first line of the stack of the error `e` of class `cls`, as Node's
            /// `util.inspect` improves it (`Coded [Error]: boom`).
            inspect_error_head => lang_hooks_inspect_error, "inspectErrorHead", sig((&Error, &string) -> string),
                lowered, fallback, constructs(Format, Dynamic);
            /// Has the error a `cause` to show? (In a program that names one.)
            inspect_error_has_cause => lang_hooks_inspect_error, "inspectErrorHasCause", sig((&Error) -> bool),
                lowered, fallback, constructs(Format, Dynamic);
            /// `(buf, e, depth)`: the error's `[cause]: ...`, its value at depth `depth`.
            inspect_error_cause => lang_hooks_inspect_error, "inspectErrorCause",
                sig((&mut string, &Error, u32) -> void), lowered, fallback, constructs(Format, Dynamic);
            /// `(buf, e)`: the hidden `[stack]` and `[message]` of an error at `%o`'s depth.
            inspect_error_hidden => lang_hooks_inspect_error, "inspectErrorHidden",
                sig((&mut string, &Error) -> void), lowered, fallback, constructs(FormatHidden);
            /// `(buf, x, depth, written)`: the keys of the error `x` that keeps keys its class
            /// lacks, after what `written` says was; whether any was.
            inspect_error_extras => lang_hooks_inspect_error, "inspectErrorExtras",
                sig((&mut string, &any, u32, bool) -> bool), lowered, fallback, constructs(ExtraKeys);

            // inspect.velt: what `console.log` writes alike for every type (lowering's glue where unchecked).
            /// An object that cannot hold itself: the depth limit, before lowering writes its fields.
            open_plain => lang_hooks_inspect, "openPlain", sig((&mut string, &string, u32) -> bool),
                lowered, fallback, constructs(Format, Dynamic);
            /// `, ... n more items` after the first 100 entries of an array, `Map` or `Set`.
            inspect_more => lang_hooks_inspect, "inspectMore", sig((&mut string, u64) -> void),
                lowered, constructs(Format, Dynamic);
            /// An array's hidden `[length]: n` at `%o`'s depth (Node's `showHidden`), after its elements.
            inspect_length => lang_hooks_inspect, "inspectLength", sig((&mut string, u64) -> void),
                lowered, constructs(FormatHidden);
            /// A string inside a container: quoted and escaped as Node's `util.inspect` writes it.
            inspect_str => lang_hooks_inspect, "inspectStr", sig((&mut string, &string) -> void),
                lowered, constructs(Format, Dynamic);
            /// An object key: bare when it is an identifier, else quoted as `inspect_str` quotes it.
            inspect_key => lang_hooks_inspect, "inspectKey", sig((&mut string, &string) -> void),
                lowered, constructs(Format, Dynamic);
            /// The text of a string quoted and escaped as Node's `util.inspect` writes it in a container
            /// (called by role from `inspectStr`; inspect_quote.velt).
            inspect_quote => lang_hooks_inspect_quote, "quotedText", sig((&string) -> string), prebuilt;
            /// A symbol key whose description is the string: `Symbol(d)`, escaped as Node writes it.
            inspect_symbol_key => lang_hooks_inspect, "inspectSymbolKey",
                sig((&mut string, &string) -> void), lowered, constructs(Format, Dynamic);
            /// A symbol key's description escaped as `inspect_quote` escapes a string in single
            /// quotes, unquoted (called by role from `inspectSymbolKey`; inspect_quote.velt).
            inspect_symbol_key_text => lang_hooks_inspect_quote, "symbolKeyText",
                sig((&string) -> string), prebuilt;
            /// An array: `[ 1, 2 ]`, its first 100 elements, `[Array]` past the depth limit.
            inspect_array => lang_hooks_inspect, "inspectArray", sig(<A>(&mut string, &[A], u32) -> void),
                lowered, fallback, constructs(Format, Dynamic);
        }
    };
}
