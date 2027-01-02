//! Symbol mangling for user functions.
//!
//! Scheme (`_V` prefix, injective, linker-safe `[A-Za-z0-9_]` only):
//! - The fully qualified HIR name is split into segments at `::` (encoded `N`), `.` (encoded `M`)
//!   and `/` (encoded `P`).
//! - Every segment is escaped: ASCII alphanumerics stay as-is, `_` becomes `__`, any other byte
//!   (and a leading digit) becomes `_` + two lowercase hex digits.
//! - Each escaped segment is emitted as `<decimal length><escaped text>`; separators sit between.
//!
//! Examples: `main` → `_V4main`, `User.greet` → `_V4UserM5greet`, `std/fs::readFile` →
//! `_V3stdP2fsN8readFile`, `main::{closure#0}` → `_V4mainN17_7bclosure_230_7d`.
//! Because escaped text never starts with a digit, decoding is unambiguous, so distinct names always
//! produce distinct symbols. C functions' and std's hook externs' symbols never start with `_V`,
//! so they can never collide.
//!
//! Generic instances append `_T` and one more segment holding their type arguments as written
//! (`sum<i64>` → `_V3sum_T3i64`); glue names its type the same way (`_Gdrop_5Point`). Symbols
//! never contain `TyId`s, so they stay the same across unrelated edits (`velt dev` hot swap
//! matches functions across versions by symbol). A long spelling is written as its start, `~`
//! and a hash of the whole ([`type_segment`]).

use std::fmt::Write as _;

/// The symbol of a script's own statements where the script declares a `main` itself.
pub fn script_main() -> String {
    mangle(velt_syntax::SCRIPT_MAIN)
}

/// Mangle a fully qualified HIR function name (`FnDef::name`) into a linker symbol.
pub fn mangle(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = String::with_capacity(name.len() + 16);
    out.push_str("_V");
    let (mut start, mut at) = (0, 0);
    while let Some(&b) = bytes.get(at) {
        let (c, len) = match b {
            b':' if bytes.get(at + 1) == Some(&b':') => ('N', 2),
            b'.' => ('M', 1),
            b'/' => ('P', 1),
            _ => {
                at += 1;
                continue;
            }
        };
        push_segment(&mut out, &bytes[start..at]);
        out.push(c);
        at += len;
        start = at;
    }
    push_segment(&mut out, &bytes[start..]);
    out
}

/// The longest escaped spelling of types a symbol holds in full.
const LONG_TYPES: usize = 200;

/// How much of a longer one it starts with.
const TYPES_START: usize = 120;

/// The segment of a symbol spelling the types `spelling` ([`segment`]). An object type is its
/// members, so one with a hundred of them is thousands of characters, in the name of every
/// function made for it and every string that names those functions: most of a debug build, and
/// macOS' linker takes no name of a million characters (#5969). A long one is its start and a
/// 128-bit hash of the whole (`{ color?: string; hover?: ~5f0c…`), which is the same in every
/// build on every machine and differs where the spellings do.
pub fn type_segment(spelling: &str) -> String {
    // An escaped text is as long as the text or longer: a long one isn't escaped to be measured.
    if spelling.len() <= LONG_TYPES {
        let full = segment(spelling);
        if full.len() <= LONG_TYPES {
            return full;
        }
    }
    let mut len = 0;
    let start = spelling
        .char_indices()
        .find(|(_, c)| {
            len += match c {
                'A'..='Z' | 'a'..='z' | '0'..='9' => 1,
                '_' => 2,
                c => 3 * c.len_utf8(),
            };
            len > TYPES_START
        })
        .map_or(spelling, |(i, _)| &spelling[..i]);
    segment(&format!("{start}~{:032x}", hash128(spelling)))
}

/// `spelling` in a name that is no symbol: whole, or for a long one its start and the hash, as
/// [`type_segment`] has it.
pub(crate) fn short_spelling(spelling: String) -> String {
    if spelling.len() <= LONG_TYPES {
        return spelling;
    }
    let start = (spelling
        .char_indices()
        .take_while(|(i, _)| *i < TYPES_START)
        .last())
    .map_or(0, |(i, _)| i);
    format!("{}~{:032x}", &spelling[..start], hash128(&spelling))
}

/// The 128-bit FNV-1a hash of `text`.
fn hash128(text: &str) -> u128 {
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    (text.bytes()).fold(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d, |h, b| {
        (h ^ u128::from(b)).wrapping_mul(PRIME)
    })
}

/// One length-prefixed, escaped segment (`Point` → `5Point`, `i64, string` → `15i64_2c_20string`).
pub fn segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len() + 16);
    push_segment(&mut out, seg.as_bytes());
    out
}

/// Adds [`segment`] of the text `seg` to `out`.
fn push_segment(out: &mut String, seg: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    // A segment starts with its length, so its first byte is no digit.
    let hex_first = seg.first().is_some_and(u8::is_ascii_digit);
    let len = |&b: &u8| match b {
        b'_' => 2,
        b if b.is_ascii_alphanumeric() => 1,
        _ => 3,
    };
    let len: usize = seg.iter().map(len).sum::<usize>() + 2 * usize::from(hex_first);
    let _ = write!(out, "{len}");
    out.reserve(len);
    for (i, &b) in seg.iter().enumerate() {
        match b {
            b'_' => out.push_str("__"),
            b if b.is_ascii_alphanumeric() && !(i == 0 && hex_first) => out.push(b as char),
            b => {
                let digit = |n: u8| HEX[usize::from(n)] as char;
                out.extend(['_', digit(b >> 4), digit(b & 15)]);
            }
        }
    }
}

/// Whether `symbol` has the place of a call in its name (`_L<file>_<line>_<column>`: an instance
/// of a function that reports its caller's place, one per call; lower/abi.rs).
pub fn names_a_place(symbol: &str) -> bool {
    symbol.match_indices("_L").any(|(at, _)| {
        let mut parts = symbol[at + 2..].splitn(3, '_');
        let number = |part: Option<&str>, hex: bool| {
            let digits = part.unwrap_or("");
            let end = digits.find(|c: char| !c.is_digit(if hex { 16 } else { 10 }));
            end.unwrap_or(digits.len())
        };
        let (file, line) = (parts.next(), parts.next());
        let whole = |part: Option<&str>, n: usize| n > 0 && part.is_some_and(|p| p.len() == n);
        whole(file, number(file, true))
            && whole(line, number(line, false))
            && number(parts.next(), false) > 0
    })
}

/// Is `symbol` a function of the root module (the program's entry file), not std's, a package's
/// or another module's? The root module's items are named without a module (`main` → `_V4main`,
/// `helper` → `_V6helper`, `P.get` → `_V1PM3get`), while every other module's are
/// `<module>::<name>` (`_V4utilN3foo`, `_V3stdP2fsN8readFile`). So a symbol whose first segment
/// is followed by its end, a member (`M`), type arguments (`_T`), a suffix (`$poll`) or a closure
/// (`N` and an escaped `{`) is the root module's. Glue (`_G…`) and `velt_main` are not. An edit of
/// the entry file changes the root module's functions; codegen units and the inliner keep
/// everything else apart from them, so the rest compiles the same (velt_codegen_llvm `units`,
/// velt_opt `inline`).
pub fn is_root_module(symbol: &str) -> bool {
    let Some(rest) = symbol.strip_prefix("_V") else {
        return false;
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let Ok(len) = rest[..digits].parse::<usize>() else {
        return false;
    };
    let Some(after) = rest.get(digits + len..) else {
        return false;
    };
    after.is_empty()
        || after.starts_with(['M', '$'])
        || after.starts_with("_T")
        || (after.strip_prefix('N')).is_some_and(|n| {
            n.trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with("_7b")
        })
}

/// The HIR name of the function holding the top-level statements of a file that declares its own
/// `main` (`velt_syntax::SCRIPT_MAIN`, #1567).
const SCRIPT_MAIN: &str = "#main";

/// What [`demangle`] calls [`SCRIPT_MAIN`].
const TOP_LEVEL: &str = "<top level>";

/// The readable name of a symbol for debuggers: a mangled `_V` prefix decoded back to the HIR
/// name, type arguments in `<…>`, then any other suffix verbatim (`User.greet`, `id<i64>`,
/// `main$poll`). The function holding the top-level statements of a file that declares its own
/// `main` ([`SCRIPT_MAIN`]) reads as [`TOP_LEVEL`] (`<top level>::{closure#0}`). Other symbols
/// (glue, runtime, `velt_main`) and undecodable ones are returned unchanged.
pub fn demangle(symbol: &str) -> String {
    let Some(mut rest) = symbol.strip_prefix("_V") else {
        return symbol.to_string();
    };
    let mut name = Vec::new();
    loop {
        let Some((seg, after)) = read_segment(rest) else {
            return symbol.to_string();
        };
        if seg == SCRIPT_MAIN.as_bytes() {
            name.extend(TOP_LEVEL.bytes());
        } else {
            name.extend(seg);
        }
        rest = after;
        let sep = match rest.as_bytes().first() {
            Some(b'N') => "::",
            Some(b'M') => ".",
            Some(b'P') => "/",
            _ => break,
        };
        name.extend(sep.bytes());
        rest = &rest[1..];
    }
    if let Some((args, after)) = rest.strip_prefix("_T").and_then(read_segment) {
        name.push(b'<');
        name.extend(args);
        name.push(b'>');
        rest = after;
    }
    String::from_utf8_lossy(&name).into_owned() + rest
}

/// What a note for a report calls the function of `symbol`: [`demangle`]d (the note leaves out type
/// arguments, `velt_common::ice`), or for glue what it does and to which declared type, without the
/// spelling of any other type, which holds the string literals of the program's types.
pub fn reported(symbol: &str) -> String {
    let Some(glue) = symbol.strip_prefix("_G") else {
        return demangle(symbol);
    };
    let bytes = glue.as_bytes();
    let of = (1..bytes.len())
        .filter(|&i| bytes[i - 1] == b'_' && bytes[i].is_ascii_digit())
        .filter_map(|i| Some((&glue[..i - 1], read_segment(&glue[i..])?.0)))
        .find(|(_, ty)| !ty.is_empty());
    match of {
        Some((what, ty)) => match String::from_utf8(ty) {
            Ok(ty) if is_declared_name(&ty) => format!("{what} of {ty}"),
            _ => format!("{what} of a type"),
        },
        None => glue.to_string(),
    }
}

/// Is `name` a declared type's or function's (`Point`, `lib/shapes::Point`), not the spelling of a
/// type without one (`{ kind: "a" }`, `"a" | "b"`, `Point[]`)?
pub fn is_declared_name(name: &str) -> bool {
    let of_name = |c: char| c.is_alphanumeric() || "_$:/.#-@".contains(c);
    !name.is_empty() && name.chars().all(of_name)
}

/// A length-prefixed escaped segment at the start of `text`: its bytes and the rest.
fn read_segment(text: &str) -> Option<(Vec<u8>, &str)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let len: usize = text[..digits].parse().ok()?;
    let seg = unescape(text.get(digits..digits + len)?)?;
    Some((seg, &text[digits + len..]))
}

/// Inverse of the segment escaping in `flush`.
fn unescape(esc: &str) -> Option<Vec<u8>> {
    let b = esc.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'_' {
            out.push(b[i]);
            i += 1;
        } else if b.get(i + 1) == Some(&b'_') {
            out.push(b'_');
            i += 2;
        } else {
            let hex = esc.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{demangle, hash128, mangle, reported, segment, type_segment};

    #[test]
    fn a_name_with_the_place_of_a_call_is_told() {
        let f = mangle("std/prelude::unwrap_L1");
        for with in ["_L2f_13_4", "_L0_1_1_Z1", "_T3i64_Lab_7_12_P"] {
            assert!(super::names_a_place(&format!("{f}{with}")), "{with}");
        }
        for without in [
            "", "_LA", "_L2f", "_L2f_13", "_L2f_13_", "_L_1_2", "_Lx_1_2",
        ] {
            assert!(!super::names_a_place(&format!("{f}{without}")), "{without}");
        }
        assert!(!super::names_a_place(&mangle("f_L2f_13_4")));
    }

    /// The names as they were written before they were written byte by byte: a cached object of
    /// another build is found by its symbols.
    #[test]
    fn names_and_types_are_escaped_byte_by_byte() {
        let escaped = |seg: &str| {
            let esc: String = (seg.bytes().enumerate())
                .map(|(i, b)| match b {
                    b'0'..=b'9' if i == 0 => format!("_{b:02x}"),
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => (b as char).to_string(),
                    b'_' => "__".into(),
                    _ => format!("_{b:02x}"),
                })
                .collect();
            format!("{}{esc}", esc.len())
        };
        let parts = [
            "",
            "a",
            "7",
            "_",
            "9_x",
            "é",
            "a:b",
            ":",
            "{closure#0}",
            "\n",
            "Zz09",
        ];
        for a in parts {
            assert_eq!(segment(a), escaped(a), "{a:?}");
            for b in parts {
                let [x, y] = [a, b].map(escaped);
                for (sep, c) in [("::", 'N'), (".", 'M'), ("/", 'P')] {
                    // `a::` + `:` reads as `a`, then `:`; `:` + `::` as an empty name before it.
                    if (a.ends_with(':') || b.starts_with(':')) && sep == "::" {
                        continue;
                    }
                    assert_eq!(mangle(&format!("{a}{sep}{b}")), format!("_V{x}{c}{y}"));
                }
            }
        }
        assert_eq!(mangle("a:::b"), "_V1aN4_3ab");
        assert_eq!(mangle(":::"), "_V0N3_3a");
    }

    /// A type is written in full up to 200 characters, its length in front among them, however many
    /// of these its escapes take.
    #[test]
    fn a_long_type_is_told_by_its_escaped_length() {
        for (c, full) in [("a", 197), ("_", 98), (",", 65), ("é", 32)] {
            for n in full - 2..full + 3 {
                let text = c.repeat(n);
                let whole = segment(&text);
                assert_eq!(whole.len() <= 200, n <= full, "{c} {n}");
                assert_eq!(type_segment(&text) == whole, n <= full, "{c} {n}");
            }
        }
    }

    #[test]
    fn demangle_round_trips() {
        for name in [
            "main",
            "User.greet",
            "std/fs::readFile",
            "main::{closure#0}",
            "is_even",
            "3a",
            "acme/3d/64bit::Mesh.sides",
            "\u{e9}t\u{e9}",
        ] {
            assert_eq!(demangle(&mangle(name)), name);
        }
        // A digit in front is escaped: `23d` would be read as a length of 23.
        assert_eq!(mangle("x/3d::f"), "_V1xP4_33dN1f");
        assert_eq!(demangle("_V2idM3get_T3i64"), "id.get<i64>");
        assert_eq!(
            demangle("_V3sum_T15i64_2c_20string$poll"),
            "sum<i64, string>$poll"
        );
        assert_eq!(demangle("_V2id_T9broken"), "id_T9broken");
        assert_eq!(demangle("_V4main$poll"), "main$poll");
        assert_eq!(demangle("velt_main"), "velt_main");
        assert_eq!(demangle(&mangle("#main")), "<top level>");
        assert_eq!(
            demangle(&mangle("#main::{closure#0}")),
            "<top level>::{closure#0}"
        );
        assert_eq!(demangle(&mangle("lib/m::#main")), "lib/m::<top level>");
        assert_eq!(demangle("_V9broken"), "_V9broken");
    }

    /// The text of the program's types is in no note.
    #[test]
    fn a_report_names_declared_types_only() {
        assert_eq!(reported("_V4load$poll"), "load$poll");
        let glue = |ty: &str| reported(&format!("_Gobj_drop_{}", segment(ty)));
        assert_eq!(glue("lib/shapes::Point"), "obj_drop of lib/shapes::Point");
        for ty in ["{ role: \"s3cret\" }", "\"s3cret\" | \"b\"", "Point[]"] {
            assert_eq!(glue(ty), "obj_drop of a type");
        }
        assert_eq!(reported("_Gmodule_init_0_4"), "module_init_0_4");
        assert_eq!(reported("velt_main"), "velt_main");
    }

    #[test]
    fn examples() {
        assert_eq!(mangle("main"), "_V4main");
        assert_eq!(mangle("User.greet"), "_V4UserM5greet");
        assert_eq!(mangle("std/fs::readFile"), "_V3stdP2fsN8readFile");
        assert_eq!(mangle("main::{closure#0}"), "_V4mainN17_7bclosure_230_7d");
        assert_eq!(mangle("is_even"), "_V8is__even");
        assert_eq!(mangle("3a"), "_V4_33a");
        assert_eq!(segment("i64, string"), "15i64_2c_20string");
        assert_eq!(segment("Point"), "5Point");
    }

    #[test]
    fn symbol_keyed_members_mangle_to_linker_safe_names() {
        // Methods and accessors named by symbols (velt_sema's `property_order::symbol_key_name`,
        // `[Symbol.iterator]`): their names reach symbols only escaped.
        let names = [
            "Box.\u{FFFF}Symbol(k)",
            "Box.\u{FFFF}Symbol(k) #2",
            "Box.set \u{FFFF}Symbol(a.b)",
            "Box.[Symbol.iterator]",
            "Box.\u{FFFF}Symbol()::{closure#0}",
        ];
        let mut syms = vec![];
        for name in names {
            let s = mangle(name);
            assert!(
                s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "{s}"
            );
            assert_eq!(demangle(&s), name);
            syms.push(s);
        }
        syms.sort();
        syms.dedup();
        assert_eq!(syms.len(), names.len());
    }

    /// A long spelling keeps its start and says by its hash which one it is; the hash is the
    /// published FNV-1a one, so it is the same on every machine.
    #[test]
    fn long_types_are_their_start_and_a_hash() {
        assert_eq!(hash128(""), 0x6c62272e07bb014262b821756295c58d);
        assert_eq!(hash128("a"), 0xd228cb696f1a8caf78912b704e4a8964);
        assert_eq!(type_segment("i64, string"), segment("i64, string"));
        let style = |n: usize, last: &str| {
            let fields: Vec<String> = (0..n).map(|i| format!("f\u{e9}ld_{i}?: string")).collect();
            format!("{{ {}; {last} }}", fields.join("; "))
        };
        let (a, b) = (style(100, "a: i64"), style(100, "a: i32"));
        let (x, y) = (type_segment(&a), type_segment(&b));
        assert_eq!(x, type_segment(&a));
        assert_ne!(x, y);
        for s in [&x, &y] {
            assert!(s.len() < 200, "{s}");
            assert!(s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        }
        // What a debugger shows: the start, whole characters only.
        let shown = demangle(&format!("_V3sum_T{x}$poll"));
        assert!(
            shown.starts_with("sum<{ f\u{e9}ld_0?: string; f\u{e9}ld_1?:"),
            "{shown}"
        );
        assert!(shown.ends_with(">$poll"), "{shown}");
        assert_eq!(reported(&format!("_Gdrop_{x}")), "drop of a type");
        // A spelling of just the length is written in full.
        let at = "a".repeat(197);
        assert_eq!(type_segment(&at), segment(&at));
        assert_ne!(type_segment(&"a".repeat(198)), segment(&"a".repeat(198)));
    }

    #[test]
    fn distinct() {
        let names = [
            "a.b", "a::b", "a/b", "a_b", "a__b", "ab", "a_2eb", "a.b.c", "a.bc", "ab.c",
        ];
        let mut syms: Vec<String> = names.iter().map(|n| mangle(n)).collect();
        syms.sort();
        syms.dedup();
        assert_eq!(syms.len(), names.len());
        for s in &syms {
            assert!(
                s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "{s}"
            );
        }
    }
}
