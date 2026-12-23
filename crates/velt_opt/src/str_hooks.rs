//! std's copy and drop of a string (std/lang/hooks/str_core.velt, #2196 track K S4), which
//! lowering calls for every copy and drop of a heap string (velt_vir `lower/strings.rs`). A build
//! calls each either as the extern of its prebuilt object (`velt_hook_str_clone`, the
//! `str_clone` hook's entry) or as a function of the program compiled in (std's mangled name, or
//! an instance of it): velt_opt knows both by symbol.
//!
//! - `strClone(src, out)`: a new reference to the string at `src` in `*out`. It reads `*src`
//!   and writes only `*out`.
//! - `strDrop(s)`: gives up the reference the string at `s` holds, freeing its buffer with the
//!   last one; lowering zeroes `*s` right after (the string's three words), so the slot then reads
//!   as the empty string.

use std::sync::LazyLock;

use rustc_hash::FxHashSet;
use velt_common::std_hooks::prebuilt;
use velt_vir::vir::{Callee, ExternId, FuncId, Program};

/// std's `strClone`, by qualified name.
const STR_CLONE: &str = "std/lang/hooks/str_core::strClone";
/// std's `strDrop`, by qualified name.
const STR_DROP: &str = "std/lang/hooks/str_core::strDrop";

/// One of the two hooks in one program: its extern (prebuilt) and its functions (compiled in).
#[derive(Clone, Debug, Default)]
pub(crate) struct StrHook {
    ext: Option<ExternId>,
    fns: FxHashSet<FuncId>,
}

impl StrHook {
    /// std's `strClone` in `program`.
    pub(crate) fn clone_of(program: &Program) -> Self {
        Self::of(program, &CLONE_SYMBOLS)
    }

    /// std's `strDrop` in `program`.
    pub(crate) fn drop_of(program: &Program) -> Self {
        Self::of(program, &DROP_SYMBOLS)
    }

    fn of(program: &Program, symbols: &(String, String)) -> Self {
        let (entry, mangled) = symbols;
        let ext = (program.externs.iter())
            .position(|e| &e.symbol == entry)
            .map(|i| ExternId(i as u32));
        let fns = (program.funcs.iter().enumerate())
            .filter(|(_, f)| instance_of(&f.symbol, mangled))
            .map(|(i, _)| FuncId(i as u32))
            .collect();
        StrHook { ext, fns }
    }

    /// Is `callee` this hook?
    #[inline]
    pub(crate) fn matches(&self, callee: &Callee) -> bool {
        match callee {
            Callee::Extern(e) => self.ext == Some(*e),
            Callee::Func(f) => self.fns.contains(f),
            Callee::Ptr { .. } => false,
        }
    }

    /// Is the extern `e` this hook's prebuilt entry?
    #[inline]
    pub(crate) fn is_extern(&self, e: ExternId) -> bool {
        self.ext == Some(e)
    }
}

/// Is `symbol` the function `mangled` or an instance of it (`_L…`)?
fn instance_of(symbol: &str, mangled: &str) -> bool {
    (symbol.strip_prefix(mangled)).is_some_and(|tail| tail.is_empty() || tail.starts_with("_L"))
}

/// The symbols each hook is called by: its prebuilt entry and its mangled name.
static CLONE_SYMBOLS: LazyLock<(String, String)> = LazyLock::new(|| {
    let entry = format!("{}str_clone", prebuilt::PREFIX);
    (entry, velt_vir::mangle::mangle(STR_CLONE))
});
static DROP_SYMBOLS: LazyLock<(String, String)> = LazyLock::new(|| {
    let entry = format!("{}str_drop", prebuilt::PREFIX);
    (entry, velt_vir::mangle::mangle(STR_DROP))
});

/// Is `symbol` (an extern's or a function's) std's `strClone` or `strDrop`? For tables keyed by
/// symbol (`counted`'s functions that free nothing but strings, `char_cursor`'s readers).
pub(crate) fn is_clone_symbol(symbol: &str) -> bool {
    let (entry, mangled) = &*CLONE_SYMBOLS;
    symbol == entry || instance_of(symbol, mangled)
}

/// As [`is_clone_symbol`], for `strDrop`.
pub(crate) fn is_drop_symbol(symbol: &str) -> bool {
    let (entry, mangled) = &*DROP_SYMBOLS;
    symbol == entry || instance_of(symbol, mangled)
}

/// std's `strAppend` and `strConcat` (std/lang/string/append.velt, S4 step 2) and the builder's
/// hooks (std/lang/string/builder.velt, step 3), by the same two symbols each: they allocate,
/// grow and free string buffers only, never a counted object, and run no code of the program.
static APPEND_SYMBOLS: LazyLock<[(String, String); 8]> = LazyLock::new(|| {
    [
        "str_append",
        "str_concat",
        "strbuf_new",
        "strbuf_adopt",
        "strbuf_finish",
        "str_push_text",
        "str_push_words",
        "str_push_byte",
    ]
    .map(|name| {
        let hook = (velt_common::std_hooks::HOOKS.iter()).find(|h| h.name == name);
        let hook = hook.expect("ICE: a string core hook missing from the table");
        let entry = format!("{}{name}", prebuilt::PREFIX);
        (entry, velt_vir::mangle::mangle(&hook.qualified()))
    })
});

/// What one of std's string building hooks writes ([`builds`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Builds {
    /// `strAppend(s, t)`: the string `s` points to; it reads `t`.
    Append,
    /// `strConcat(a, b, out)`: the string at `out`; it reads `a` and `b`.
    Concat,
    /// A builder's hook: the builders and strings its pointers point to.
    Builder,
}

/// Which of std's string building hooks `symbol` is (`strAppend`, `strConcat` or a builder's
/// hook), prebuilt or compiled in; `None` for any other symbol. They run no code of the program
/// and write nothing but what [`Builds`] says and buffers of their own.
pub(crate) fn builds(symbol: &str) -> Option<Builds> {
    let is = |(entry, mangled): &(String, String)| symbol == entry || instance_of(symbol, mangled);
    let at = APPEND_SYMBOLS.iter().position(is)?;
    Some(match at {
        0 => Builds::Append,
        1 => Builds::Concat,
        _ => Builds::Builder,
    })
}

/// Is `symbol` std's `strAppend`, `strConcat` or a builder hook, prebuilt or compiled in?
pub(crate) fn is_append_symbol(symbol: &str) -> bool {
    (APPEND_SYMBOLS.iter()).any(|(entry, mangled)| symbol == entry || instance_of(symbol, mangled))
}
