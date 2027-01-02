//! What a function key (its symbol) says about how `velt dev` may swap the function.
//!
//! - **Pinned** functions run state machines whose layout belongs to one version: async
//!   `$poll`/`$drop` (and the value wrappers' `$value_poll`/`$value_drop`), what else a generator's
//!   table names (`$close`, `$return`, …) and the `Promise.all`/`allSettled` wrappers (`_Gall_…`). They never go through
//!   trampolines: a future keeps the `poll`/`drop` of the version that created it (its `VeltFut`
//!   header), and code embedding a child's state calls the child's code of its own version.
//! - Everything else is an **entry point**: every call and address goes through its trampoline,
//!   so new calls reach the newest code.
//! - Repeated symbols get a `$dup<n>` suffix in lowering; such keys are **ambiguous**.

use rustc_hash::FxHashSet;
use velt_vir::vir;

/// Suffixes of pinned state-machine functions.
const PINNED_SUFFIXES: [&str; 10] = [
    "$poll",
    "$drop",
    "$value_poll",
    "$value_drop",
    "$close",
    "$return",
    "$throw",
    "$error",
    "$free",
    "$trace",
];
/// Prefixes of pinned glue.
const PINNED_PREFIXES: [&str; 4] = [
    "_Gall_poll_",
    "_Gall_drop_",
    "_Gall_settle_poll_",
    "_Gall_settle_drop_",
];
/// Lowering's suffix for repeated symbols.
const DUPLICATE: &str = "$dup";

/// Is the function with this symbol pinned to its version (see the module docs)?
pub(crate) fn is_pinned(symbol: &str) -> bool {
    let base = symbol.split(DUPLICATE).next().unwrap_or(symbol);
    PINNED_SUFFIXES.iter().any(|s| base.ends_with(s))
        || PINNED_PREFIXES.iter().any(|p| base.starts_with(p))
}

/// The step of the async function with this symbol, if it is one.
pub(super) fn step_of(symbol: &str) -> String {
    format!("{symbol}$poll")
}

/// Is `symbol` that of the step of the function `of`?
pub(super) fn is_step_of(symbol: &str, of: &str) -> bool {
    symbol.strip_prefix(of) == Some("$poll")
}

/// Is the key ambiguous (a repeated symbol renamed with `$dup<n>`)?
pub(crate) fn is_ambiguous(symbol: &str) -> bool {
    symbol.contains(DUPLICATE)
}

/// The closure a closure function belongs to: (enclosing function's name, closure number), from
/// the readable name `parent::{closure#N}` (type arguments may follow).
pub(crate) fn closure_slot(symbol: &str) -> Option<(String, u32)> {
    let name = velt_vir::mangle::demangle(symbol);
    let start = name.rfind("::{closure#")?;
    let rest = &name[start + "::{closure#".len()..];
    let (number, after) = rest.split_once('}')?;
    if !(after.is_empty() || after.starts_with('<')) {
        return None;
    }
    Some((name[..start].to_string(), number.parse().ok()?))
}

/// The readable name of the closure `symbol`, without the type arguments of an instance.
pub(crate) fn closure_name(symbol: &str) -> String {
    let mut name = display(symbol);
    if let Some((parent, number)) = closure_slot(symbol) {
        name.truncate(format!("{parent}::{{closure#{number}}}").len());
    }
    name
}

/// The closure whose code the function `symbol` is, as its own symbol: an `async` one's code, and that of
/// one that is a generator, is in the `$poll` of its state machine.
pub(crate) fn closure_code(symbol: &str) -> Option<&str> {
    let own = symbol.strip_suffix("$poll").unwrap_or(symbol);
    closure_slot(own).map(|_| own)
}

/// The type a glue function was made for, as its symbol spells it (`_Gdyndrop_5Point`).
pub(crate) fn glue_type(symbol: &str) -> Option<&str> {
    let (_, ty) = symbol.strip_prefix("_G")?.split_once('_')?;
    ty.split(DUPLICATE).next()
}

/// The function that `symbol`, one made to call it or to copy what it captures, is for
/// (`_Gthunk_env__V4mainN17_7bclosure_230_7d`), or `symbol` itself.
pub(crate) fn within(symbol: &str) -> &str {
    let made = symbol
        .starts_with("_G")
        .then(|| symbol.find("__V"))
        .flatten();
    made.map_or(symbol, |at| &symbol[at + 1..])
}

/// Is `symbol` a function of std's, or one the compiler made for a function or a type of std's or for a built-in
/// type? Not for a type of the program's own, or one that names it: values made before an edit of such a type
/// are of the old one, which the user is to see as a restart.
pub(crate) fn is_of_std(symbol: &str) -> bool {
    let of = within(symbol);
    if of.starts_with("_V3std") {
        return true;
    }
    glue_type(of).is_some_and(|ty| !names_own(&display_type(ty)))
}

/// Does the type `shown` name one of the program's own? An object type spelled out is (std's few are taken for
/// one), and so is a text that was cut.
fn names_own(shown: &str) -> bool {
    let word = |c: char| !(c.is_alphanumeric() || "_/:.$-".contains(c));
    let own = |name: &str| name.contains("::") && !name.starts_with("std/");
    shown.contains(['{', '~']) || shown.split(word).any(own)
}

/// The readable name of a type [`glue_type`] gives.
pub(crate) fn display_type(ty: &str) -> String {
    let symbol = format!("_V{ty}");
    let shown = display(&symbol);
    if shown == symbol {
        return ty.to_string();
    }
    shown
}

/// A readable name for messages.
pub(crate) fn display(symbol: &str) -> String {
    velt_vir::mangle::demangle(symbol)
}

/// Does static `i` of `program` point, itself or through the statics it points at, at a pinned
/// function in `define`? An earlier version's copy points at that one's code.
pub(super) fn reaches_new_pinned(
    program: &vir::Program,
    i: usize,
    define: &FxHashSet<&str>,
) -> bool {
    let mut seen = FxHashSet::default();
    let mut todo = vec![i];
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        for (_, target) in program.statics.get(i).map_or(&[][..], |s| &s.relocs[..]) {
            match target {
                vir::Const::Static(s) => todo.push(s.0 as usize),
                vir::Const::Func(f) => {
                    let symbol = program.funcs.get(f.0 as usize).map(|f| f.symbol.as_str());
                    if symbol.is_some_and(|s| is_pinned(s) && define.contains(s)) {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_made_for_a_type_of_std_s_is_told_from_the_program_s_own() {
        let glue = |ty: &str| {
            let coded: String = (ty.chars())
                .map(|c| match c.is_ascii_alphanumeric() {
                    true => c.to_string(),
                    false => format!("_{:02x}", c as u32),
                })
                .collect();
            format!("_Gobjclone_{}{coded}", coded.len())
        };
        for ty in [
            "std/prelude/errors::Error",
            "std/prelude/map::Map<f64, bool>",
            "fn() => string throws never",
            "(f64 | string)[]",
        ] {
            assert!(is_of_std(&glue(ty)), "{ty}");
        }
        for ty in [
            "main::Point",
            "std/prelude/map::Map<string, state/cart::Item>",
            "{ a: f64; b: string }",
            "Option<shop::Item>[]",
        ] {
            assert!(!is_of_std(&glue(ty)), "{ty}");
        }
        assert!(is_of_std("_V3stdP7preludeN4sort"));
        assert!(!is_of_std("_V4mainN4made"));
        assert!(!is_of_std("_Gthunk_env__V4mainN17_7bclosure_230_7d"));
    }

    #[test]
    fn roles_from_symbols() {
        assert!(is_pinned("_V4main$poll"));
        assert!(is_pinned("_Gall_poll_3i64"));
        assert!(is_pinned("_V1f$drop$dup2"));
        assert!(is_pinned("_V1g$return"));
        assert!(!is_pinned("_V4main"));
        assert!(!is_pinned("_Gdrop_5Point"));
        assert!(is_ambiguous("_V1f$dup2"));
        assert!(!is_ambiguous("_V1f"));
        assert!(!is_ambiguous("_V5x__D2"));
    }

    #[test]
    fn closures_are_numbered_per_parent() {
        let closure = velt_vir::mangle::mangle("main::{closure#1}");
        assert_eq!(closure_slot(&closure), Some(("main".to_string(), 1)));
        assert_eq!(closure_slot(&format!("{closure}$poll")), None);
        assert_eq!(closure_code(&format!("{closure}$poll")), Some(&*closure));
        assert_eq!(closure_code(&closure), Some(&*closure));
        let instance = velt_vir::mangle::mangle("main::{closure#1}<string>");
        assert_eq!(closure_name(&instance), "main::{closure#1}");
        assert_eq!(closure_code(&format!("{closure}$drop")), None);
        assert_eq!(closure_code("_V4main$poll"), None);
        assert_eq!(closure_slot("_V4main"), None);
        assert_eq!(within(&format!("_Gthunk_env_{closure}")), closure);
        assert_eq!(within("_Gdrop_5Point"), "_Gdrop_5Point");
        assert_eq!(within("_V4main"), "_V4main");
    }
}
