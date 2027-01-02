//! WebAssembly's object of std's text. Natively each module of it has an object of its own; each holds
//! the string code it reaches, which a linker takes once per object: a module for a browser that reads
//! JSON had some of it four times, 9 KB of 68 (gzip). In one object it is there once.

/// The object's name, its first module's.
pub const TEXT: &str = "lang_hooks_str_core";

/// What it serves: strings, numbers, and the layout of what is printed.
pub(super) const TEXT_MODULES: &[&str] = &[
    TEXT,
    "lang_hooks_str_order",
    "lang_hooks_number_digits",
    "lang_hooks_number_parse",
    "lang_hooks_number_shortest",
    "lang_hooks_inspect_quote",
    "lang_hooks_inspect_layout_text",
    "lang_string_trim",
    "lang_string_fill",
    "lang_string_replace",
    "lang_string_case",
    "lang_string_join",
    "lang_string_positions",
];
