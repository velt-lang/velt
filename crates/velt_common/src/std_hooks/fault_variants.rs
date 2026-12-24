//! The `TypeError`s `Proxy` and `Reflect` raise themselves (#3917): runtime faults outside the
//! typed throw sets, as a write to a frozen value is (owner decision q105, and for #4651's second
//! attempt). Each function below stops the program with its `TypeError`; its variant, a hook
//! with the same parameters and passing modes, throws it instead. A call of one of the functions
//! from a program's code adds nothing to what the caller throws, but its `try` is typed as one
//! around a call through `any` (velt_sema `catch_any.rs`); where the innermost `catch` of the
//! calling function takes everything the variant throws, lowering calls the variant (velt_vir
//! `fault_variants.rs`), so the error reaches that `catch`. In a program whose `set` or
//! `deleteProperty` trap may answer `false`, a refused write or delete is also what the caller
//! throws (velt_sema `proxy_refusals.rs`, #5474), and the variant is called there too.

/// Each function's full name, and its variant's (a hook's).
pub const FAULT_VARIANTS: [(&str, &str); 12] = [
    (
        "std/lang/hooks/proxy_delete::anyDeleteProxy",
        "std/lang/hooks/proxy_delete::anyDeleteProxyOrThrow",
    ),
    (
        "std/lang/hooks/proxy::anyDeleteSym",
        "std/lang/hooks/proxy::anyDeleteSymOrThrow",
    ),
    (
        "std/lang/hooks/proxy::anySetKey",
        "std/lang/hooks/proxy::anySetKeyOrThrow",
    ),
    (
        "std/lang/hooks/proxy::anySetSym",
        "std/lang/hooks/proxy::anySetSymOrThrow",
    ),
    (
        "std/lang/hooks/proxy::proxyNewAny",
        "std/lang/hooks/proxy::proxyNewAnyOrThrow",
    ),
    (
        "std/lang/hooks/proxy_record::recordAssignProxy",
        "std/lang/hooks/proxy_record::recordAssignProxyOrThrow",
    ),
    (
        "std/lang/hooks/proxy_record::recordSetKeyProxy",
        "std/lang/hooks/proxy_record::recordSetKeyProxyOrThrow",
    ),
    (
        "std/lang/hooks/proxy_record::recordDeleteKeyProxy",
        "std/lang/hooks/proxy_record::recordDeleteKeyProxyOrThrow",
    ),
    (
        "std/lang/proxy/reflect::Reflect.ownKeys",
        "std/lang/proxy/reflect::reflectOwnKeysOrThrow",
    ),
    (
        "std/lang/proxy/reflect::Reflect.deleteProperty",
        "std/lang/proxy/reflect::reflectDeletePropertyOrThrow",
    ),
    (
        "std/lang/proxy/reflect::Reflect.getOwnPropertyDescriptor",
        "std/lang/proxy/reflect::reflectGetOwnPropertyDescriptorOrThrow",
    ),
    (
        "std/lang/proxy/reflect::Reflect.defineProperty",
        "std/lang/proxy/reflect::reflectDefinePropertyOrThrow",
    ),
];

/// The variant of the function named `name` (its full name), when it has one.
pub fn fault_variant(name: &str) -> Option<&'static str> {
    // Every name is in one of four modules: most calls are of none of them.
    if !name.starts_with("std/lang/hooks/proxy::")
        && !name.starts_with("std/lang/hooks/proxy_delete::")
        && !name.starts_with("std/lang/hooks/proxy_record::")
        && !name.starts_with("std/lang/proxy/reflect::")
    {
        return None;
    }
    FAULT_VARIANTS
        .iter()
        .find(|(f, _)| *f == name)
        .map(|(_, v)| *v)
}

/// The trap whose answer `false` the function named `name`, one of [`FAULT_VARIANTS`], stops the
/// program for: a write or a `delete` a proxy refuses, which counts as an error its caller throws in
/// a program with such a trap (module docs).
pub fn refused_trap(name: &str) -> Option<&'static str> {
    let (module, f) = name.rsplit_once("::")?;
    if !module.starts_with("std/lang/hooks/proxy") {
        return None;
    }
    match f {
        "anySetKey" | "anySetSym" | "recordAssignProxy" | "recordSetKeyProxy" => Some("set"),
        "anyDeleteProxy" | "anyDeleteSym" | "recordDeleteKeyProxy" => Some("deleteProperty"),
        _ => None,
    }
}
