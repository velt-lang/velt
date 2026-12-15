//! Whether what a `declare c` parameter or result passes matches the C type the header gives it
//! (docs/internals/design/c-ffi.md "Checking declarations against C headers").

use super::ctype::{CType, Headers};

/// A number as it crosses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scalar {
    Int {
        bits: u32,
        signed: bool,
        /// `isize` / `usize`: only C's pointer-sized typedefs match.
        pointer_sized: bool,
    },
    F32,
    F64,
    Bool,
}

/// What a `Ptr<T>` points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pointee {
    Scalar(Scalar),
    Void,
    /// A `declare c type`, by name.
    CType(String),
    Ptr(Box<Pointee>),
    /// A C function (`CFunction<F>`, #2187 step 5): what `F` takes and returns.
    Fn(Vec<Shape>, Box<Shape>),
}

/// What a parameter or result of a `declare c` function passes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Scalar(Scalar),
    Ptr(Pointee),
    /// The type `null`: any pointer.
    Null,
    /// `StrBytes` or `CString`: a `const char *`.
    Text,
    /// velt/ffi's `CStr`, or `CStr | null` (`nullable`): a `const char *` C passes to a callback
    /// (a parameter of a `CFunction`'s `F`).
    CStr {
        nullable: bool,
    },
    /// An array of numbers: a pointer to them; `readonly` when C only reads it.
    Buf {
        elem: Scalar,
        readonly: bool,
    },
    /// `Out<T>` of a number or `bool`: a `T *` C writes.
    Out(Scalar),
    /// `Out<Ptr<T> | null>`: a `T **` C writes.
    OutPtr(Pointee),
    /// `Out<S>` of a C struct, by name: an `S *` C writes (#2187).
    OutStruct(String),
    /// `Ref<S>` of a C struct, by name: a `const S *` C reads (#2187); `Ref<S> | null` if
    /// `nullable`.
    RefStruct {
        name: String,
        nullable: bool,
    },
    /// An array of C structs, by name: a pointer to its first element (#2187); `readonly` when C
    /// only reads it. `const_only`: the struct has a field C writing could make no Velt value (a
    /// `bool`, a non-null pointer), so C must take a `const S *` (or `const void *`), as `Ref<S>`.
    StructBuf {
        name: String,
        readonly: bool,
        const_only: bool,
    },
    /// velt/ffi's `Lease<T>` (a `T *` C may write) or `ReadonlyLease<T>` (`readonly`: a
    /// `const T *`, or a `T *` without `const`): a `PinnedBuffer<T>`'s elements (#2187 step 6).
    Lease {
        pointee: Pointee,
        readonly: bool,
    },
    /// A C struct by value, by name: a field of another C struct.
    Struct(String),
    Void,
}

/// The Velt type of `shape`, for messages.
pub fn describe(shape: &Shape) -> String {
    describe_as(shape, false)
}

/// [`describe`], with a callback's `CStr` written as a `StrBytes` / `CString` was before it had a
/// shape of its own (`recorded`): the text `c-headers.json`'s declaration digests were made of.
pub fn describe_recorded(shape: &Shape) -> String {
    describe_as(shape, true)
}

fn describe_as(shape: &Shape, recorded: bool) -> String {
    fn scalar(s: &Scalar) -> String {
        match s {
            Scalar::Int {
                signed,
                pointer_sized: true,
                ..
            } => if *signed { "isize" } else { "usize" }.into(),
            Scalar::Int { bits, signed, .. } => {
                format!("{}{bits}", if *signed { "i" } else { "u" })
            }
            Scalar::F32 => "f32".into(),
            Scalar::F64 => "f64".into(),
            Scalar::Bool => "bool".into(),
        }
    }
    fn pointee_as(p: &Pointee, recorded: bool) -> String {
        match p {
            Pointee::Scalar(s) => scalar(s),
            Pointee::Void => "void".into(),
            Pointee::CType(n) => n.clone(),
            Pointee::Ptr(inner) => format!("Ptr<{}>", pointee_as(inner, recorded)),
            Pointee::Fn(params, ret) => {
                let ps: Vec<String> = params.iter().map(|s| describe_as(s, recorded)).collect();
                format!("({}) => {}", ps.join(", "), describe_as(ret, recorded))
            }
        }
    }
    let pointee = |p: &Pointee| pointee_as(p, recorded);
    match shape {
        Shape::Scalar(s) => scalar(s),
        Shape::Ptr(p @ Pointee::Fn(..)) => format!("CFunction<{}>", pointee(p)),
        Shape::Ptr(p) => format!("Ptr<{}>", pointee(p)),
        Shape::Null => "null".into(),
        Shape::Text => "StrBytes` or `CString".into(),
        Shape::CStr { .. } if recorded => "StrBytes` or `CString".into(),
        Shape::CStr { nullable: false } => "CStr".into(),
        Shape::CStr { nullable: true } => "CStr | null".into(),
        Shape::Buf { elem, readonly } => {
            format!(
                "{}{}[]",
                if *readonly { "readonly " } else { "" },
                scalar(elem)
            )
        }
        Shape::Out(s) => format!("Out<{}>", scalar(s)),
        Shape::OutPtr(p @ Pointee::Fn(..)) => format!("Out<CFunction<{}> | null>", pointee(p)),
        Shape::OutPtr(p) => format!("Out<Ptr<{}> | null>", pointee(p)),
        Shape::OutStruct(name) => format!("Out<{name}>"),
        Shape::Lease {
            pointee: p,
            readonly,
        } => {
            format!(
                "{}Lease<{}>",
                if *readonly { "Readonly" } else { "" },
                pointee(p)
            )
        }
        Shape::RefStruct {
            name,
            nullable: false,
        } => format!("Ref<{name}>"),
        Shape::RefStruct {
            name,
            nullable: true,
        } => format!("Ref<{name}> | null"),
        Shape::StructBuf { name, readonly, .. } => {
            format!("{}{name}[]", if *readonly { "readonly " } else { "" })
        }
        Shape::Struct(name) => name.clone(),
        Shape::Void => "void".into(),
    }
}

/// C's typedefs of pointer-sized integers, which `isize` and `usize` require: the C library's,
/// and the Windows SDK's (`SIZE_T`, `ULONG_PTR`, `UINT_PTR` under `SOCKET`, …).
fn is_pointer_sized(names: &[String]) -> bool {
    names.iter().any(|n| {
        matches!(
            n.trim_start_matches('_'),
            "size_t"
                | "ssize_t"
                | "ptrdiff_t"
                | "intptr_t"
                | "uintptr_t"
                | "SIZE_TYPE__"
                | "SIZE_T"
                | "SSIZE_T"
                | "ULONG_PTR"
                | "LONG_PTR"
                | "UINT_PTR"
                | "INT_PTR"
                | "DWORD_PTR"
        )
    })
}

/// `Err(note)` when `shape` doesn't match `c`; the note says what to declare. Structs are
/// compared by name alone: [`compare_in`] knows the headers' typedefs of them.
pub fn compare(shape: &Shape, c: &CType) -> Result<(), String> {
    compare_in(shape, c, &Headers::default())
}

/// [`compare`] in the headers `h`: a struct a declaration names (`point`) matches the C type
/// when both name the same definition, under its tag or a typedef (`struct point`, `point_t`).
pub fn compare_in(shape: &Shape, c: &CType, h: &Headers) -> Result<(), String> {
    match shape {
        Shape::Void => match c {
            CType::Void => Ok(()),
            _ => Err(format!("declare the result as {}", velt_for(c))),
        },
        Shape::Scalar(s) => scalar(s, c),
        Shape::Struct(name) => match c {
            CType::Named(n) if n == name || h.same_record(name, n) => Ok(()),
            CType::Named(n) => Err(format!("declare C struct `{n}`")),
            _ => Err(format!("declare {}", velt_for(c))),
        },
        Shape::Null => match c {
            CType::Pointer { .. } | CType::FunctionPointer(_) => Ok(()),
            _ => Err(format!(
                "`null` passes a NULL pointer; declare {}",
                velt_for(c)
            )),
        },
        // A function pointer may cross as `void *` (what `(sqlite3_destructor_type)-1` is), which
        // can't be called.
        Shape::Ptr(Pointee::Void) if matches!(c, CType::FunctionPointer(_)) => Ok(()),
        // `CFunction<F>` (#2187 step 5): a function pointer whose signature is `F`'s, compared
        // part by part.
        Shape::Ptr(Pointee::Fn(params, ret)) => function(params, ret, c, h),
        Shape::Ptr(p) => match c {
            CType::Pointer {
                pointee,
                pointee_names,
                ..
            } => self::pointee(p, pointee, pointee_names, h),
            _ => Err(format!("declare {}", velt_for(c))),
        },
        Shape::Lease { pointee: p, readonly } => match c {
            CType::Pointer {
                pointee,
                pointee_names,
                is_const,
                ..
            } => {
                if !*readonly && *is_const {
                    return Err("C only reads the elements: declare it `ReadonlyLease<T>`".into());
                }
                self::pointee(p, pointee, pointee_names, h)
            }
            _ => Err(format!("declare {}", velt_for(c))),
        },
        Shape::Text => match c {
            CType::Pointer { pointee, .. } if text_bytes(pointee) => Ok(()),
            _ => Err(format!(
                "`StrBytes` and `CString` pass a `const char *`; declare {}",
                velt_for(c)
            )),
        },
        Shape::CStr { .. } => match c {
            CType::Pointer { pointee, .. } if text_bytes(pointee) => Ok(()),
            _ => Err(format!(
                "a `CStr` is a `const char *`; declare {}",
                velt_for(c)
            )),
        },
        Shape::Buf { elem, readonly } => match c {
            CType::Pointer {
                pointee, is_const, ..
            } => {
                if !*readonly && *is_const {
                    return Err("C only reads the array: declare it `readonly`".into());
                }
                if matches!(**pointee, CType::Void) || scalar(elem, pointee).is_ok() {
                    Ok(())
                } else {
                    Err(format!("the array's elements are {}", velt_for(pointee)))
                }
            }
            _ => Err(format!("declare {}", velt_for(c))),
        },
        Shape::Out(s) => match c {
            CType::Pointer {
                pointee, is_const, ..
            } if !*is_const => scalar(s, pointee).map_err(|e| format!("its `Out<T>`: {e}")),
            CType::Pointer { .. } => Err("C only reads it: it is no out-parameter".into()),
            _ => Err(format!("declare {}", velt_for(c))),
        },
        Shape::OutStruct(name) => match c {
            CType::Pointer {
                pointee, is_const, ..
            } if !*is_const => match &**pointee {
                CType::Named(n) if n == name || h.same_record(name, n) => Ok(()),
                other => Err(format!("its `Out<T>`: declare {}", velt_for(other))),
            },
            CType::Pointer { .. } => Err("C only reads it: it is no out-parameter".into()),
            _ => Err(format!("declare {}", velt_for(c))),
        },
        Shape::RefStruct { name, .. } => match c {
            CType::Pointer {
                pointee, is_const, ..
            } if *is_const => match &**pointee {
                CType::Named(n) if n == name || h.same_record(name, n) => Ok(()),
                other => Err(format!("its `Ref<S>`: declare {}", velt_for(other))),
            },
            CType::Pointer { .. } => Err(
                "C may write through it: declare it `Out<S>` or `Ptr<S>`; a `Ref<S>` is a `const S *`"
                    .into(),
            ),
            _ => Err(format!("declare {}", velt_for(c))),
        },
        // As an array of numbers: an array C writes may not be a `const S *`, and `void *`
        // matches. A `readonly` one may be a pointer without `const`, unless C writing an
        // element could make no Velt value (`const_only`): then it is `const S *` only, as
        // `Ref<S>`.
        Shape::StructBuf {
            name,
            readonly,
            const_only,
        } => match c {
            CType::Pointer {
                pointee, is_const, ..
            } => {
                if !*readonly && *is_const {
                    return Err("C only reads the array: declare it `readonly`".into());
                }
                if *const_only && !*is_const {
                    return Err(format!(
                        "C may write through it, and `{name}` has a `bool` or a non-null pointer field C writing could make no Velt value: an array C only reads is a `const {name} *`"
                    ));
                }
                match &**pointee {
                    CType::Void => Ok(()),
                    CType::Named(n) if n == name || h.same_record(name, n) => Ok(()),
                    other => Err(format!("the array's elements are {}", velt_for(other))),
                }
            }
            _ => Err(format!("declare {}", velt_for(c))),
        },
        Shape::OutPtr(p) => match c {
            CType::Pointer {
                pointee, is_const, ..
            } if !*is_const => match &**pointee {
                CType::Pointer {
                    pointee,
                    pointee_names,
                    ..
                } => self::pointee(p, pointee, pointee_names, h),
                // `Out<CFunction<F> | null>`: C writes a function pointer (`void (**)(int)`).
                f @ CType::FunctionPointer(_) => match p {
                    Pointee::Fn(params, ret) => function(params, ret, f, h),
                    _ => Err(format!("C writes {} there", velt_for(f))),
                },
                other => Err(format!("C writes {} there, not a pointer", velt_for(other))),
            },
            _ => Err(format!("declare {}", velt_for(c))),
        },
    }
}

/// `CFunction<F>`, `F` taking `params` and returning `ret`, against the C type `c`: a function
/// pointer of the same arity, not variadic, whose parameters and result match `F`'s as a
/// `declare c` function's do. One whose signature the check can't read passes.
fn function(params: &[Shape], ret: &Shape, c: &CType, h: &Headers) -> Result<(), String> {
    let sig = match c {
        CType::FunctionPointer(Some(sig)) => sig,
        CType::FunctionPointer(None) => return Ok(()),
        _ => return Err(format!("declare {}", velt_for(c))),
    };
    if sig.variadic {
        return Err("C calls it as a variadic function, which a Velt function can't be".into());
    }
    if sig.params.len() != params.len() {
        return Err(format!(
            "C passes it {} argument(s): declare a `CFunction<F>` of as many parameters",
            sig.params.len()
        ));
    }
    for (k, (p, cp)) in params.iter().zip(&sig.params).enumerate() {
        compare_in(p, cp, h).map_err(|e| format!("its parameter {}: {e}", k + 1))?;
    }
    compare_in(ret, &sig.ret, h).map_err(|e| format!("its result: {e}"))
}

fn scalar(s: &Scalar, c: &CType) -> Result<(), String> {
    let ok = match (s, c) {
        (Scalar::F32, CType::Float)
        | (Scalar::F64, CType::Double)
        | (Scalar::Bool, CType::Bool) => true,
        (
            Scalar::Int {
                bits,
                signed,
                pointer_sized: false,
            },
            CType::Enum {
                bits: cbits,
                signed: csigned,
            },
        ) => bits == cbits && csigned.is_none_or(|c| c == *signed),
        (
            Scalar::Int {
                bits,
                signed,
                pointer_sized,
            },
            CType::Int {
                bits: cbits,
                signed: csigned,
                names,
                plain_char,
            },
        ) => {
            bits == cbits
                && (signed == csigned || *plain_char)
                && *pointer_sized == is_pointer_sized(names)
        }
        _ => false,
    };
    match ok {
        true => Ok(()),
        false => Err(format!("declare {}", velt_for(c))),
    }
}

fn pointee(p: &Pointee, c: &CType, names: &[String], h: &Headers) -> Result<(), String> {
    // `void *` takes and gives any pointer, as in C.
    if matches!(p, Pointee::Void) || matches!(c, CType::Void) {
        return Ok(());
    }
    let ok = match (p, c) {
        (Pointee::Scalar(s), _) => scalar(s, c).is_ok(),
        (Pointee::CType(name), CType::Named(tag)) => {
            name == tag || names.iter().any(|n| n == name) || h.same_record(name, tag)
        }
        (Pointee::CType(name), _) => names.iter().any(|n| n == name),
        (
            Pointee::Ptr(inner),
            CType::Pointer {
                pointee,
                pointee_names,
                ..
            },
        ) => self::pointee(inner, pointee, pointee_names, h).is_ok(),
        (Pointee::Fn(params, ret), _) => function(params, ret, c, h).is_ok(),
        _ => false,
    };
    match (ok, c) {
        (true, _) => Ok(()),
        (false, CType::Named(n)) => Err(named_pointee_note(n, h)),
        (false, _) => Err(format!("it points at {}", velt_for(c))),
    }
}

/// What to declare for a pointer to the C struct or union `n` (a name the header writes): a
/// defined struct is a `declare c struct`, the one already declared for its definition if there
/// is one; anything else (a struct only declared, a union) is a `declare c type`.
fn named_pointee_note(n: &str, h: &Headers) -> String {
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
fn text_bytes(c: &CType) -> bool {
    matches!(c, CType::Int { bits: 8, .. } | CType::Void)
}

/// What to declare for C type `c`, for messages.
pub(super) fn velt_for(c: &CType) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn int(bits: u32, signed: bool) -> CType {
        CType::Int {
            bits,
            signed,
            names: vec![],
            plain_char: false,
        }
    }

    fn velt_int(bits: u32, signed: bool) -> Shape {
        Shape::Scalar(Scalar::Int {
            bits,
            signed,
            pointer_sized: false,
        })
    }

    fn ptr(pointee: CType, is_const: bool, names: &[&str]) -> CType {
        CType::Pointer {
            pointee: Box::new(pointee),
            is_const,
            pointee_names: names.iter().map(|n| n.to_string()).collect(),
        }
    }

    #[test]
    fn numbers_match_by_width_and_sign() {
        assert!(compare(&velt_int(32, true), &int(32, true)).is_ok());
        assert_eq!(
            compare(&velt_int(64, true), &int(32, true)).unwrap_err(),
            "declare `i32`"
        );
        assert!(compare(&velt_int(32, false), &int(32, true)).is_err());
        assert!(compare(&Shape::Scalar(Scalar::F64), &CType::Double).is_ok());
        assert!(compare(&Shape::Scalar(Scalar::Bool), &int(32, true)).is_err());
        let int_enum = CType::Enum {
            bits: 32,
            signed: None,
        };
        assert!(compare(&velt_int(32, true), &int_enum).is_ok());
        assert!(compare(&velt_int(32, false), &int_enum).is_ok());
        assert_eq!(
            compare(&velt_int(64, true), &int_enum).unwrap_err(),
            "declare `i32` (a C enum)"
        );
        let wide = CType::Enum {
            bits: 64,
            signed: Some(false),
        };
        assert!(compare(&velt_int(64, false), &wide).is_ok());
        assert!(compare(&velt_int(64, true), &wide).is_err());
        assert_eq!(
            compare(&velt_int(32, true), &wide).unwrap_err(),
            "declare `u64` (a C enum)"
        );
        // `char`'s sign is the target's: both match.
        let plain = CType::Int {
            bits: 8,
            signed: true,
            names: vec![],
            plain_char: true,
        };
        assert!(compare(&velt_int(8, false), &plain).is_ok());
    }

    #[test]
    fn size_t_needs_usize_and_usize_needs_size_t() {
        let size_t = CType::Int {
            bits: 64,
            signed: false,
            names: vec!["size_t".into(), "__size_t".into()],
            plain_char: false,
        };
        let usize = Shape::Scalar(Scalar::Int {
            bits: 64,
            signed: false,
            pointer_sized: true,
        });
        assert!(compare(&usize, &size_t).is_ok());
        assert_eq!(
            compare(&velt_int(64, false), &size_t).unwrap_err(),
            "declare `usize`"
        );
        assert!(compare(&usize, &int(64, false)).is_err());
    }

    /// The Windows SDK's pointer-sized typedefs: a `SOCKET` is a `UINT_PTR`, a `SIZE_T` a
    /// `ULONG_PTR`, both `usize`; `DWORD`, 32 bits, is not.
    #[test]
    fn windows_pointer_sized_typedefs_need_usize() {
        let usize = Shape::Scalar(Scalar::Int {
            bits: 64,
            signed: false,
            pointer_sized: true,
        });
        for names in [
            &["SOCKET", "UINT_PTR"][..],
            &["SIZE_T", "ULONG_PTR"],
            &["DWORD_PTR"],
        ] {
            let c = CType::Int {
                bits: 64,
                signed: false,
                names: names.iter().map(|n| n.to_string()).collect(),
                plain_char: false,
            };
            assert!(compare(&usize, &c).is_ok(), "{names:?}");
            assert_eq!(
                compare(&velt_int(64, false), &c).unwrap_err(),
                "declare `usize`"
            );
        }
        let dword = CType::Int {
            bits: 32,
            signed: false,
            names: vec!["DWORD".into()],
            plain_char: false,
        };
        assert!(compare(&usize, &dword).is_err());
    }

    #[test]
    fn pointers_match_their_pointee() {
        let sqlite = ptr(CType::Named("sqlite3".into()), false, &["sqlite3"]);
        let decl = Shape::Ptr(Pointee::CType("sqlite3".into()));
        assert!(compare(&decl, &sqlite).is_ok());
        let other = Shape::Ptr(Pointee::CType("sqlite3_stmt".into()));
        assert!(compare(&other, &sqlite).is_err());
        // `void *` either way.
        assert!(compare(&decl, &ptr(CType::Void, false, &[])).is_ok());
        assert!(compare(&Shape::Ptr(Pointee::Void), &sqlite).is_ok());
        assert!(compare(&decl, &int(64, false)).is_err());
        assert!(compare(&Shape::Null, &sqlite).is_ok());
        let char_ptr = ptr(int(8, true), true, &["char"]);
        assert!(compare(&Shape::Text, &char_ptr).is_ok());
        assert!(compare(&Shape::Text, &sqlite).is_err());
    }

    /// A function pointer crosses as `Ptr<void>` (never called) or as a `CFunction<F>` of its
    /// signature, compared part by part (#2187 step 5).
    #[test]
    fn a_function_pointer_is_a_c_function_of_its_signature_or_a_void_pointer() {
        let void_ptr = ptr(CType::Void, true, &[]);
        let cmp = CType::FunctionPointer(Some(Box::new(super::super::ctype::CFnSig {
            ret: int(32, true),
            params: vec![void_ptr.clone(), void_ptr.clone()],
            variadic: false,
        })));
        assert!(compare(&Shape::Ptr(Pointee::Void), &cmp).is_ok());
        assert!(compare(&Shape::Null, &cmp).is_ok());
        let e = compare(&Shape::Ptr(Pointee::CType("thing".into())), &cmp).unwrap_err();
        assert!(e.contains("`CFunction<F>`"), "{e}");
        assert!(compare(&velt_int(64, false), &cmp).is_err());
        let void = || Shape::Ptr(Pointee::Void);
        let f = |params: Vec<Shape>, ret: Shape| Shape::Ptr(Pointee::Fn(params, Box::new(ret)));
        assert!(compare(&f(vec![void(), void()], velt_int(32, true)), &cmp).is_ok());
        let e = compare(&f(vec![void(), void()], velt_int(64, true)), &cmp).unwrap_err();
        assert!(e.starts_with("its result: "), "{e}");
        let e = compare(
            &f(vec![void(), velt_int(32, true)], velt_int(32, true)),
            &cmp,
        )
        .unwrap_err();
        assert!(e.starts_with("its parameter 2: "), "{e}");
        let e = compare(&f(vec![void()], velt_int(32, true)), &cmp).unwrap_err();
        assert!(e.contains("2 argument(s)"), "{e}");
        // A `void *` is no function pointer, and an unread signature takes any.
        assert!(compare(&f(vec![], Shape::Void), &void_ptr).is_err());
        assert!(compare(&f(vec![], Shape::Void), &CType::FunctionPointer(None)).is_ok());
        let variadic = CType::FunctionPointer(Some(Box::new(super::super::ctype::CFnSig {
            ret: CType::Void,
            params: vec![],
            variadic: true,
        })));
        assert!(compare(&f(vec![], Shape::Void), &variadic).is_err());
    }

    #[test]
    fn leases_follow_const() {
        let elem = Scalar::F32;
        let floats = |is_const| ptr(CType::Float, is_const, &[]);
        let lease = |readonly| Shape::Lease {
            pointee: Pointee::Scalar(elem.clone()),
            readonly,
        };
        // `Lease<f32>` is a `float *` C may write; `ReadonlyLease<f32>` a `const float *`, or a
        // `float *` an API declared without `const`.
        assert!(compare(&lease(false), &floats(false)).is_ok());
        assert_eq!(
            compare(&lease(false), &floats(true)).unwrap_err(),
            "C only reads the elements: declare it `ReadonlyLease<T>`"
        );
        assert!(compare(&lease(true), &floats(true)).is_ok());
        assert!(compare(&lease(true), &floats(false)).is_ok());
        assert!(compare(&lease(false), &ptr(CType::Double, false, &[])).is_err());
        assert!(compare(&lease(true), &CType::Float).is_err());
    }

    #[test]
    fn arrays_and_out_parameters_follow_const() {
        let elem = Scalar::Int {
            bits: 8,
            signed: false,
            pointer_sized: false,
        };
        let const_bytes = ptr(int(8, false), true, &[]);
        let bytes = ptr(int(8, false), false, &[]);
        let read = Shape::Buf {
            elem: elem.clone(),
            readonly: true,
        };
        let written = Shape::Buf {
            elem: elem.clone(),
            readonly: false,
        };
        assert!(compare(&read, &const_bytes).is_ok());
        // Many APIs leave `const` out: a read-only array still matches.
        assert!(compare(&read, &bytes).is_ok());
        assert_eq!(
            compare(&written, &const_bytes).unwrap_err(),
            "C only reads the array: declare it `readonly`"
        );
        assert!(compare(&written, &ptr(CType::Void, false, &[])).is_ok());
        assert!(compare(&written, &ptr(CType::Double, false, &[])).is_err());
        assert!(compare(&Shape::Out(elem.clone()), &bytes).is_ok());
        assert!(compare(&Shape::Out(elem), &const_bytes).is_err());
        let end = ptr(ptr(int(8, true), false, &["char"]), false, &[]);
        let out_ptr = Shape::OutPtr(Pointee::Scalar(Scalar::Int {
            bits: 8,
            signed: false,
            pointer_sized: false,
        }));
        // `char **`: `char`'s sign is unknown here, as `plain_char` is false: a mismatch.
        assert!(compare(&out_ptr, &end).is_err());
        let end = ptr(
            ptr(
                CType::Int {
                    bits: 8,
                    signed: true,
                    names: vec![],
                    plain_char: true,
                },
                false,
                &["char"],
            ),
            false,
            &[],
        );
        assert!(compare(&out_ptr, &end).is_ok());
        // `const char **`: C writes the pointer, whose bytes are const. `char *const *`: C can't.
        let tail = ptr(ptr(int(8, true), true, &["char"]), false, &[]);
        let fixed = ptr(ptr(int(8, true), false, &["char"]), true, &[]);
        let signed_out = Shape::OutPtr(Pointee::Scalar(Scalar::Int {
            bits: 8,
            signed: true,
            pointer_sized: false,
        }));
        assert!(compare(&signed_out, &tail).is_ok());
        assert!(compare(&signed_out, &fixed).is_err());
        assert!(compare(&Shape::Void, &CType::Void).is_ok());
        assert!(compare(&Shape::Void, &int(32, true)).is_err());
    }

    #[test]
    fn a_calling_convention_other_than_the_target_s_is_refused() {
        let refused = |a: &str, windows| {
            foreign_convention(&["cdecl".to_string(), a.to_string()], windows).map(str::to_string)
        };
        for windows in [false, true] {
            for noise in ["cdecl", "stdcall", "fastcall", "thiscall", "noreturn"] {
                assert_eq!(refused(noise, windows), None, "{noise}");
            }
            for other in [
                "vectorcall",
                "regcall",
                "pcs(\"aapcs\")",
                "preserve_most",
                "preserve_all",
                "preserve_none",
                "swiftcall",
            ] {
                assert_eq!(refused(other, windows).as_deref(), Some(other), "{other}");
            }
        }
        assert_eq!(refused("ms_abi", true), None);
        assert_eq!(refused("ms_abi", false).as_deref(), Some("ms_abi"));
        assert_eq!(refused("sysv_abi", false), None);
        assert_eq!(refused("sysv_abi", true).as_deref(), Some("sysv_abi"));
    }

    /// A callback's `CStr` reads as itself in messages (#4757); the text declaration digests
    /// hash keeps what it was, so a package's `c-headers.json` still matches.
    #[test]
    fn a_callback_s_c_str_is_described_as_itself() {
        let cb = |nullable| {
            Shape::Ptr(Pointee::Fn(
                vec![Shape::CStr { nullable }],
                Box::new(velt_int(32, true)),
            ))
        };
        assert_eq!(describe(&cb(false)), "CFunction<(CStr) => i32>");
        assert_eq!(describe(&cb(true)), "CFunction<(CStr | null) => i32>");
        assert_eq!(describe(&Shape::Text), "StrBytes` or `CString");
        let recorded = "CFunction<(StrBytes` or `CString) => i32>";
        assert_eq!(describe_recorded(&cb(false)), recorded);
        assert_eq!(describe_recorded(&cb(true)), recorded);
        let out = Shape::OutPtr(Pointee::Fn(
            vec![Shape::CStr { nullable: false }],
            Box::new(Shape::Void),
        ));
        assert_eq!(describe(&out), "Out<CFunction<(CStr) => void> | null>");
        let char_ptr = ptr(int(8, true), true, &["char"]);
        assert!(compare(&Shape::CStr { nullable: true }, &char_ptr).is_ok());
        let note = compare(&Shape::CStr { nullable: false }, &int(32, true)).unwrap_err();
        assert!(note.starts_with("a `CStr` is a `const char *`"), "{note}");
    }
}
