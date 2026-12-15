//! Texts of the header check (compare.rs): what to declare for a C type, and which C
//! function attributes change how it is called.

use super::super::ctype::{CType, Headers};
use super::is_pointer_sized;

/// What to declare for a pointer to the C struct or union `n` (a name the header writes): a
/// defined struct is a `declare c struct`, the one already declared for its definition if there
/// is one; anything else (a struct only declared, a union) is a `declare c type`.
pub(super) fn named_pointee_note(n: &str, h: &Headers) -> String {
    match h.record(n) {
        Some((r, _)) if r.defined && !r.union => {
            match h.declared.iter().find(|d| h.same_record(d, n)) {
                Some(d) if d == n => format!("it points at C struct `{n}`: declare `Ptr<{n}>`"),
                Some(d) => format!("it points at C struct `{n}`, declared as `{d}`: declare `Ptr<{d}>`"),
                None => format!(
                    "it points at C struct `{n}`: declare `Ptr<{n}>`, with `declare c struct {n} {{ … }}`"
                ),
            }
        }
        _ => format!("it points at C type `{n}`: declare `Ptr<{n}>`, with `declare c type {n};`"),
    }
}

/// Bytes a `const char *` can be: `char`, `signed char`, `unsigned char` or `void`.
pub(super) fn text_bytes(c: &CType) -> bool {
    matches!(c, CType::Int { bits: 8, .. } | CType::Void)
}

/// What to declare for C type `c`, for messages.
pub(crate) fn velt_for(c: &CType) -> String {
    match c {
        CType::Void => "`void`".into(),
        CType::Bool => "`bool`".into(),
        CType::Float => "`f32`".into(),
        CType::Double => "`f64`".into(),
        CType::Enum { bits, signed } => {
            let sign = if *signed == Some(false) { "u" } else { "i" };
            format!("`{sign}{bits}` (a C enum)")
        }
        CType::Int {
            bits,
            signed,
            names,
            ..
        } => {
            if is_pointer_sized(names) {
                format!("`{}`", if *signed { "isize" } else { "usize" })
            } else {
                format!("`{}{bits}`", if *signed { "i" } else { "u" })
            }
        }
        CType::Pointer { pointee, .. } => match &**pointee {
            CType::Named(n) => format!("a `Ptr<{n}>` (with `declare c type {n}`)"),
            CType::Void => "a `Ptr<void>`".into(),
            _ => "a pointer (`Ptr<T>`, an array, `Out<T>`)".into(),
        },
        CType::Named(n) => format!("C struct `{n}` by value (`declare c struct {n} {{ … }}`)"),
        CType::FunctionPointer(_) => "a `CFunction<F>` of its signature".into(),
        CType::Unknown(n) => format!("`{n}`, which can't cross"),
    }
}

/// The first of a C function's type attributes (`ctype::CFunction::attributes`) that makes it
/// called other than the target's C calling convention, which is how `declare c` calls:
/// `ms_abi` is Windows' own, `sysv_abi` every other target's. `cdecl` is the C convention, and
/// `stdcall`, `fastcall` and `thiscall` are 32-bit x86's, which 64-bit targets ignore;
/// `noreturn` changes no call. Any other attribute is taken as a convention (`vectorcall`,
/// `pcs("aapcs")`, `preserve_most`, `swiftcall`): what isn't known is refused.
pub fn foreign_convention(attributes: &[String], windows: bool) -> Option<&str> {
    attributes
        .iter()
        .find(|a| match a.as_str() {
            "cdecl" | "stdcall" | "fastcall" | "thiscall" | "noreturn" => false,
            "ms_abi" => !windows,
            "sysv_abi" => windows,
            _ => true,
        })
        .map(String::as_str)
}
