//! C function pointer types in clang's dump (`int (*)(const void *, const void *)`): their
//! signature, for `CFunction<F>` (#2187 step 5, docs/internals/design/c-ffi.md "Function
//! pointers").

use super::ctype::CType;

/// The signature of a C function pointer type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CFnSig {
    pub ret: CType,
    pub params: Vec<CType>,
    pub variadic: bool,
}

/// The result, parameters (as written) and variadic flag of the function pointer type `written`
/// (`int (*)(const void *, const void *)`, `void (*const)(void)`), or `None` when it is shaped
/// otherwise (a function returning a function pointer).
pub(super) fn split_fn_pointer(written: &str) -> Option<(String, Vec<String>, bool)> {
    let star = written.find("(*")?;
    let ret = written[..star].trim().to_string();
    // The declarator's closing parenthesis, then the parameter list to the end.
    let close = star + written[star..].find(')')?;
    // `(*)` or `(*const)`; a nested declarator (`(*(*)(int))`) is a function returning one.
    if written[star + 2..close].contains('(') {
        return None;
    }
    let rest = written[close + 1..].trim();
    let list = rest.strip_prefix('(')?.strip_suffix(')')?;
    if list.contains("(*") || ret.contains('(') {
        return None;
    }
    let mut params = vec![];
    let (mut depth, mut start) = (0u32, 0usize);
    for (i, ch) in list.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                params.push(list[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    let last = list[start..].trim();
    if !last.is_empty() {
        params.push(last.to_string());
    }
    if params.len() == 1 && params[0] == "void" {
        params.clear();
    }
    let variadic = params.last().is_some_and(|p| p == "...");
    if variadic {
        params.pop();
    }
    Some((ret, params, variadic))
}
