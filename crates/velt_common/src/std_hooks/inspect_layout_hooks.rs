//! `console.log`'s line breaking's rows of the hook table (std/lang/hooks/inspect_layout.velt and
//! inspect_layout_text.velt, #3508; docs/internals/design/inspect-shapes.md "Line breaking"). Kept
//! apart from the rest of the table ([`super`]), which [`with_inspect_layout_hooks`] gives to
//! `with_weak_hooks!` with these rows after it.

/// `with_weak_hooks!` over the rows given, then the line breaking's.
macro_rules! with_inspect_layout_hooks {
    ($($rows:tt)*) => {
        with_weak_hooks! {
            $($rows)*
            // Checked where live code prints a value that isn't scalar at the top level (velt_sema
            // `live_constructs.rs`); lowering leaves a value on one line where they are unchecked
            // (only in programs without std).
            /// After a top-level value written on one line from byte `start`: broken across lines as
            /// Node's `util.inspect` breaks it.
            inspect_layout => lang_hooks_inspect_layout, "inspectLayout", sig((&mut string, u64) -> void),
                lowered, fallback, constructs(Format, Dynamic);
            /// The value at bytes `start..` of the builder laid out, "" when it stays as it is (called by
            /// role from `inspectLayout`).
            inspect_layout_text => lang_hooks_inspect_layout_text, "inspectLayoutText",
                sig((&string, u64) -> string), prebuilt;
            /// `inspect_layout` for a value at `%o`'s depth (a `%o` argument): Node's `compact`
            /// rule, which only such a value reaches, is checked too.
            inspect_layout_hidden => lang_hooks_inspect_layout, "inspectLayoutHidden",
                sig((&mut string, u64) -> void), lowered, constructs(FormatHidden);
            /// `inspect_layout_text` for a value at `%o`'s depth (called by role from
            /// `inspectLayoutHidden`).
            inspect_layout_text_hidden => lang_hooks_inspect_layout_text,
                "inspectLayoutTextHidden", sig((&string, u64) -> string), prebuilt;
            /// The text from byte `start` to the end of the builder is what a custom inspect returned:
            /// the layout keeps it as one piece.
            inspect_atom => lang_hooks_inspect_layout_text, "inspectAtom", sig((&string, u64) -> void),
                lowered, fallback, constructs(Format, Dynamic), prebuilt;
            /// The text from byte `start` to the end of the builder is an error's first line: one
            /// piece, measured with the brackets Node has around it.
            inspect_error_atom => lang_hooks_inspect_layout_text, "inspectErrorAtom", sig((&string, u64) -> void),
                lowered, fallback, constructs(Format, Dynamic), prebuilt;
            /// Before a user's custom inspect: the pieces so far, saved for `inspect_atoms_restore`.
            inspect_atoms_save => lang_hooks_inspect_layout_text, "inspectAtomsSave", sig(() -> u64),
                lowered, fallback, constructs(Format, Dynamic), prebuilt;
            /// After a user's custom inspect: the pieces `inspect_atoms_save` saved, back.
            inspect_atoms_restore => lang_hooks_inspect_layout_text, "inspectAtomsRestore",
                sig((u64) -> void), lowered, fallback, constructs(Format, Dynamic), prebuilt;
            /// `by` bytes were inserted at byte `at` of the builder (a `<ref *N> ` prefix): the
            /// pieces from there on move with their text (called by role from `inspectLeave`).
            inspect_atoms_shift => lang_hooks_inspect_layout_text, "inspectAtomsShift",
                sig((u64, u64) -> void), prebuilt;
        }
    };
}
