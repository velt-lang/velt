//! Frontend: source text → [`ast::Module`].
//! `ast.rs` and the signature of `parse_file` are contracts (maintainer-owned).
//!
//! `lexer` turns bytes into a compact token stream; `parser` is a recursive-descent parser with
//! precedence climbing for operators, speculative parsing for arrows / generic calls, and
//! statement/item-level error recovery.

mod array_prototype;
pub mod ast;
mod ast_names;
pub mod bodies;
pub use array_prototype::{array_prototype_reads, ArrayPrototypeReads};
pub use ast_names::{
    call_hold, held_ptr_param, CallHold, CALL_HOLDS, HELD_PTR_CLASS, HELD_PTR_MODULE,
};
mod codec;
mod js_number;
mod lexer;
#[cfg(test)]
mod linear_tests;
pub mod operators;
mod parser;
pub mod scope;
pub mod unsafe_sites;
mod value_catches;
pub mod visit;
mod work;

use rustc_hash::FxHashMap;

/// The well-known symbols a computed key `[Symbol.<name>]` may name: JavaScript's and Velt's
/// operator symbols.
pub use ast_names::{is_well_known_symbol, JS_WELL_KNOWN_SYMBOLS, OPERATOR_SYMBOLS};
pub use ast_names::{
    COMPLETION_PROMISE, NATIVE_COMPLETE_FN, NATIVE_COMPLETE_MODULE, NATIVE_THREADS_FN,
};
/// A parsed module in a compact binary form, for caches of parsed modules (`codec`).
pub use codec::{
    alike, decode_fragment, decode_module, encode_fragment, encode_module, Alike, Fragment, Value,
    FORMAT as AST_FORMAT,
};
pub use js_number::js_number;
pub use parser::default_types::{destructured_default_type, typed_by_defaults};
pub use parser::optional_types::or_undefined;
/// The names code reads without declaring them, scope-aware (sema checks the root file's early
/// uses with these).
pub use parser::script_names::{
    expr_free_uses, free_names as item_free_names, stmt_free_uses, FreeUse,
};
pub use parser::static_blocks::own_returns;

/// The name of the identifier a hole of an array literal parses as (`[a, , b]`): empty, so it
/// prints as nothing and no source can name it. Only a destructuring assignment target takes
/// one (`[a, , b] = xs`).
pub const ARRAY_HOLE: &str = "";

/// The name of the hidden loop variable of `for (target of xs)` (a target declared elsewhere),
/// assigned to the target first thing in the body; no source can name it.
pub const FOR_TARGET: &str = "#of";

pub use parser::script::awaits_itself;

/// The name of the function the parser makes of a root file's top-level statements when the file
/// declares a `main` of its own (`function main() { … }` then `main();`, as TypeScript programs
/// end; #1567): the statements are the entry point, as in Node, and `main` is an ordinary
/// function. Otherwise that function is named `main`; either way its name has an empty span
/// ([`is_script_main`]).
pub const SCRIPT_MAIN: &str = "#main";

/// Is `name` the name of the function the parser made of a file's top-level statements (a
/// generated `main`, or [`SCRIPT_MAIN`])?
pub fn is_script_main(name: &ast::Ident) -> bool {
    (name.name == "main" || name.name == SCRIPT_MAIN) && name.span.lo == name.span.hi
}

/// Is `callee` the `Object.keys` the parser writes for `for (const k in o)` (a loop over
/// `Object.keys(o)`, its callee with empty spans)? It is the built-in whatever `Object` names
/// where the loop stands, so it reads no variable of the program.
pub fn is_for_in_keys(callee: &ast::Expr) -> bool {
    callee.span.lo == callee.span.hi
        && matches!(&callee.kind, ast::ExprKind::Member { object, prop, .. }
            if prop.name == "keys"
                && matches!(&object.kind, ast::ExprKind::Ident(o) if o.name == "Object"))
}

/// The key name of an object-pattern property whose computed key the parser reported (a key
/// other than a name or a literal, `{ [f()]: v }`): its binding is checked as an error.
pub const REPORTED_KEY: &str = "#reported-key";

/// The variable a computed key `[NAME]` of an object pattern or literal names (the parser's
/// `[NAME]` key, whose span is `NAME` alone), or `None` for any other key (a quoted `"[NAME]"`
/// spans its quotes too; `[Symbol.iterator]` names a well-known symbol).
pub fn computed_key_name(key: &ast::Ident) -> Option<&str> {
    let inner = key.name.strip_prefix('[')?.strip_suffix(']')?;
    let len = key.span.hi.checked_sub(key.span.lo)? as usize;
    (!key.name.starts_with("[Symbol.") && len == inner.len()).then_some(inner)
}

use velt_common::{Diagnostics, FileId};

/// Is `import` one the parser adds, not one written in the source? For `import.meta` (its class,
/// [`ast::IMPORT_META_CLASS`]) its specifier's span is empty, which a written string literal's
/// never is: the same import written by hand is the user's, and the loader checks it as such.
/// So for `SuppressedError` in a module with a `using` declaration
/// ([`is_suppressed_error_import`]).
/// For an `import("m")` type it binds a name no written import can.
/// Tools that list or place imports skip it.
pub fn is_synthesized_import(import: &ast::Import) -> bool {
    let meta = hidden_import(import, ast::IMPORT_META_MODULE, ast::IMPORT_META_CLASS);
    meta || is_suppressed_error_import(import)
        || hidden_import(import, ast::NATIVE_CALL_MODULE, ast::NATIVE_CALL_FN)
        || hidden_import(import, ast::NATIVE_CALL_MODULE, NATIVE_THREADS_FN)
        || hidden_import(import, NATIVE_COMPLETE_MODULE, NATIVE_COMPLETE_FN)
        || hidden_import(import, NATIVE_COMPLETE_MODULE, COMPLETION_PROMISE)
        || (CALL_HOLDS.iter()).any(|h| hidden_import(import, h.module, h.local))
        || hidden_import(import, HELD_PTR_MODULE, HELD_PTR_CLASS)
        || (import.namespace.as_ref()).is_some_and(|n| n.name.starts_with("import("))
}

/// Is `import` the one of [`ast::SUPPRESSED_ERROR_CLASS`] the parser adds to a module with a
/// `using` or `await using` declaration (which the loader leaves out of std's modules)?
pub fn is_suppressed_error_import(import: &ast::Import) -> bool {
    hidden_import(
        import,
        ast::SUPPRESSED_ERROR_MODULE,
        ast::SUPPRESSED_ERROR_CLASS,
    )
}

/// Is `import` the parser's of `alias` from `from`: an empty specifier span, one name, that alias?
fn hidden_import(import: &ast::Import, from: &str, alias: &str) -> bool {
    import.from_span.lo == import.from_span.hi
        && import.from == from
        && matches!(import.names.as_slice(), [n]
            if n.alias.as_ref().is_some_and(|a| a.name == alias))
}

/// Whether export list `import` stands for an `export default` the source has (#1916): a
/// declaration's (`export default function f`, then `export { f as default }` spanning the
/// `default` keyword) or an identifier's (`export default x;`). The parser gives the alias the
/// `default` keyword's span, before the name; a written `export { x as default }` has it after.
pub fn written_default(import: &ast::Import) -> bool {
    import.from.is_empty()
        && matches!(import.names.as_slice(), [n]
            if n.alias.as_ref().is_some_and(|a| a.name == "default" && a.span.lo < n.name.span.lo))
}

/// Whether entry `n` of export list `import` is the list of `export default interface I` next to
/// a value default (#1916): it gives `default` its type meaning, and the value default the rest.
pub fn is_type_default(import: &ast::Import, n: &ast::ImportName) -> bool {
    n.type_only && written_default(import)
}

/// Stack for the parser thread. The recursive-descent parser needs a few KB per nesting level
/// (bounded by its depth limit); a dedicated thread keeps deeply nested input from overflowing the
/// caller's stack (1 MB main thread on Windows). The memory is reserved, not committed, until used.
pub const PARSER_STACK_BYTES: usize = 64 << 20;

/// CONTRACT: parse one source file. Always returns a (possibly partial) module; parse errors go
/// into the diagnostics. The parser must recover and keep going where reasonable.
pub fn parse_file(file: FileId, src: &str) -> (ast::Module, Diagnostics) {
    let (module, diags, _) = on_parser_thread(|| parse_with_comments(file, src));
    (module, diags)
}

/// [`parse_file`] with every array literal as an [`ast::ExprKind::Array`] of its elements, none
/// packed into an [`ast::ExprKind::NumArray`]: for tools that print each element (`velt fmt`).
pub fn parse_file_unpacked(file: FileId, src: &str) -> (ast::Module, Diagnostics) {
    let (module, diags) = on_parser_thread(|| {
        parse_global_this(|keys| {
            let mut parser = parser::Parser::new(file, src);
            parser.pack_numbers = false;
            parser.global_this_keys = keys;
            let module = parser.parse_module();
            let again = parser.global_this_declared(&module);
            let (mut diags, _) = parser.finish();
            diags.sort_by_key(|d| d.labels.first().map_or(0, |l| l.span.lo));
            ((module, diags), again)
        })
    });
    (module, diags)
}

/// Runs `parse` with `[globalThis.Symbol.<name>]` read as the well-known symbol's key, and again
/// with it read as the expression when the first parse read one so in a module that declares
/// `globalThis` (`parse`'s second value; `Parser::global_this_declared`). Only such modules,
/// which are rare, are parsed twice (#4384).
fn parse_global_this<R>(parse: impl Fn(bool) -> (R, bool)) -> R {
    match parse(true) {
        (_, true) => parse(false).0,
        (r, false) => r,
    }
}

/// [`parse_file`] for a plain TypeScript file (`.ts`): there `<T>x` is TypeScript's type
/// assertion, which is reported as unsupported (with a fix) instead of being parsed as JSX.
pub fn parse_ts_file(file: FileId, src: &str) -> (ast::Module, Diagnostics) {
    let (module, diags, _) = on_parser_thread(|| parse_source(file, src, true));
    (module, diags)
}

/// What [`parse_with`] reads besides the source.
#[derive(Clone, Copy, Debug, Default)]
pub struct ParseOptions<'a> {
    /// A plain `.ts` file (as [`parse_ts_file`]).
    pub plain_ts: bool,
    /// A `.tsx` file: TypeScript's syntax rules, but not `<T>x` as a type assertion.
    pub tsx: bool,
    /// Build-time constants (`define` in package.velt, as Vite's `define`): each identifier
    /// expression of one of these names that nothing in its scope declares parses as the
    /// literal ([`scope::free_values`]).
    pub defines: Option<&'a std::collections::HashMap<String, ast::Lit>>,
    /// The module is only written as JavaScript (`velt_js`), never compiled: what JavaScript has
    /// and Velt hasn't is read too. `import(x)` is a call of the name `import`, `10n` a number with
    /// the suffix `n`, a class expression an arrow without parameters whose block, with the
    /// expression's own span, holds the class; `new (x).y(v)`
    /// a call of `(x).y`; `typeof import("m")` is an empty query, and a first
    /// line `#!…` a comment.
    pub for_js: bool,
}

/// An ambient variable declaration: `declare const NAME: T;`, or `var NAME: T;` in
/// `declare global { … }`.
#[derive(Clone, Debug)]
pub struct Ambient {
    pub name: ast::Ident,
    /// The declared type (`None`: none written).
    pub ty: Option<ast::TypeExpr>,
    pub span: velt_common::Span,
    /// Declared in `declare global { … }`.
    pub global: bool,
    /// Declared with `var` (not `let` or `const`): in `declare global`, a property of
    /// `globalThis`, as in TypeScript.
    pub is_var: bool,
}

/// [`parse_with`]'s result.
pub struct Parsed {
    pub module: ast::Module,
    pub diags: Diagnostics,
    /// The ambient variable declarations, in source order; they are not items of `module`.
    pub ambient: Vec<Ambient>,
    /// The source has `import` or `export` at its top level: it is a module, whose ambient
    /// declarations outside `declare global` are its own, not global (as in TypeScript).
    pub is_module: bool,
}

/// Parse a module as the compiler loads it: with `opts`, and with ambient declarations
/// (`declare const`, `declare global`) returned in [`Parsed::ambient`] instead of being
/// errors.
pub fn parse_with(file: FileId, src: &str, opts: &ParseOptions) -> Parsed {
    let parse = |define_at: &FxHashMap<u32, ast::Lit>| {
        on_parser_thread(|| {
            parse_global_this(|keys| {
                let mut parser = parser::Parser::new(file, src);
                parser.plain_ts = opts.plain_ts;
                parser.typescript = opts.plain_ts || opts.tsx;
                if opts.for_js {
                    parser.read_for_js();
                }
                parser.define_at = Some(define_at);
                parser.ambient = Some(vec![]);
                parser.global_this_keys = keys;
                let module = parser.parse_module();
                let again = parser.global_this_declared(&module);
                let ambient = parser.ambient.take().unwrap_or_default();
                let is_module = parser.saw_module_syntax;
                let (mut diags, _) = parser.finish();
                diags.sort_by_key(|d| d.labels.first().map_or(0, |l| l.span.lo));
                let parsed = Parsed {
                    module,
                    diags,
                    ambient,
                    is_module,
                };
                (parsed, again)
            })
        })
    };
    let none = FxHashMap::default();
    let parsed = parse(&none);
    let Some(defines) = opts.defines.filter(|d| !d.is_empty()) else {
        return parsed;
    };
    // The references to replace are known once the module's scopes are: parse again,
    // replacing them (rare: only modules that name a constant pay for it).
    let define_at: FxHashMap<u32, ast::Lit> =
        scope::free_values(&parsed.module, &|n| defines.contains_key(n))
            .into_iter()
            .map(|id| (id.span.lo, defines[id.name.as_str()].clone()))
            .collect();
    if define_at.is_empty() {
        return parsed;
    }
    parse(&define_at)
}

thread_local! {
    /// Set on a thread [`on_parser_thread`] spawned: parsing there needs no thread of its own.
    static ON_PARSER_STACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` on a thread with the parser's stack, where the parse functions run directly instead
/// of each spawning a thread of its own: for callers that parse many sources in a row (the
/// parser's robustness sweep parses millions). Parses inside `f` get only the stack `f` has left,
/// so `f` must not recurse deeply before parsing. Hidden: only that test uses it.
#[doc(hidden)]
pub fn with_parser_stack<T: Send>(f: impl Fn() -> T + Sync) -> T {
    on_parser_thread(f)
}

/// Runs `f` on this thread, which was spawned with a stack of `stack_bytes`: when that is at
/// least the parser's, the parses in `f` run directly instead of each spawning a thread of its
/// own (the compiler's pipeline thread parses every module of a program). As with
/// [`with_parser_stack`], `f` must not recurse deeply before parsing.
pub fn with_stack_of<T>(stack_bytes: usize, f: impl FnOnce() -> T) -> T {
    if stack_bytes < PARSER_STACK_BYTES || ON_PARSER_STACK.get() {
        return f();
    }
    /// Clears the flag when `f` returns or unwinds.
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ON_PARSER_STACK.set(false);
        }
    }
    ON_PARSER_STACK.set(true);
    let _reset = Reset;
    f()
}

/// Runs `f` on a thread with the parser's stack (on this thread if it is one, or if none can be
/// spawned).
fn on_parser_thread<T: Send>(f: impl Fn() -> T + Sync) -> T {
    if ON_PARSER_STACK.get() {
        return f();
    }
    std::thread::scope(|s| {
        let spawned = std::thread::Builder::new()
            .name("velt-parse".into())
            .stack_size(PARSER_STACK_BYTES)
            .spawn_scoped(s, || {
                ON_PARSER_STACK.set(true);
                f()
            });
        match spawned {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(_) => f(),
        }
    })
}

/// Parses `src`, returning the module, the diagnostics and the comment ranges.
fn parse_with_comments(
    file: FileId,
    src: &str,
) -> (ast::Module, Diagnostics, Vec<std::ops::Range<u32>>) {
    parse_source(file, src, false)
}

/// [`parse_with_comments`], with `<T>x` read as a type assertion when `plain_ts`.
fn parse_source(
    file: FileId,
    src: &str,
    plain_ts: bool,
) -> (ast::Module, Diagnostics, Vec<std::ops::Range<u32>>) {
    parse_global_this(|keys| {
        let mut parser = parser::Parser::new(file, src);
        parser.plain_ts = plain_ts;
        parser.typescript = plain_ts;
        parser.global_this_keys = keys;
        let module = parser.parse_module();
        let again = parser.global_this_declared(&module);
        let (mut diags, comments) = parser.finish();
        // Lexer and parser diagnostics interleave by position (stable sort keeps same-offset
        // order).
        diags.sort_by_key(|d| d.labels.first().map_or(0, |l| l.span.lo));
        ((module, diags, comments), again)
    })
}

/// Byte ranges of the comments in `src`, in source order, exactly as the lexer sees them: `//`
/// and `/*` inside strings, templates, regular expressions and JSX text are not comments. A line
/// comment's range stops before its line break. For tools that keep comments (`velt fmt`).
/// Where JSX starts is decided by the parser, so this parses the file.
pub fn comment_ranges(src: &str) -> Vec<std::ops::Range<u32>> {
    on_parser_thread(|| parse_with_comments(FileId(0), src).2)
}

/// [`parse_file`], with the [`comment_ranges`] of `src`.
pub fn parse_file_and_comments(
    file: FileId,
    src: &str,
) -> (ast::Module, Diagnostics, Vec<std::ops::Range<u32>>) {
    on_parser_thread(|| parse_with_comments(file, src))
}

/// Byte ranges of the tokens of `src`, in source order, lexing it as code throughout: where JSX
/// starts is decided by the parser, so inside JSX they are approximate. For tests that cut a file
/// where a token starts or ends (the parser's robustness sweep).
#[doc(hidden)]
pub fn token_ranges(src: &str) -> Vec<std::ops::Range<u32>> {
    let mut lexer = lexer::Lexer::new(FileId(0), src);
    lexer.fill(usize::MAX);
    lexer.toks.iter().map(|t| t.lo..t.hi).collect()
}

/// Byte ranges of the tokens of `src`, in source order, as [`parse_with`] reads it with `opts`:
/// a text, each part of a template between its values, a regular expression and a run of JSX
/// text are one token each, and what lies between two tokens is white space and comments. For
/// tools that write the source again without those (`velt_js`). This parses the file.
pub fn token_ranges_as(src: &str, opts: &ParseOptions) -> Vec<std::ops::Range<u32>> {
    on_parser_thread(|| {
        let mut parser = parser::Parser::new(FileId(0), src);
        parser.plain_ts = opts.plain_ts;
        parser.typescript = opts.plain_ts || opts.tsx;
        if opts.for_js {
            parser.read_for_js();
        }
        parser.ambient = Some(vec![]);
        let _ = parser.parse_module();
        parser.token_ranges()
    })
}

/// The first `this: T` parameter of `src` (`function f(this: T, x: A)`, `(this: void) => R`),
/// if any. The AST does not keep them, so tools that print the AST back (`velt fmt`) must not
/// rewrite such a file.
pub fn first_this_param(src: &str) -> Option<std::ops::Range<u32>> {
    on_parser_thread(|| {
        let mut parser = parser::Parser::new(FileId(0), src);
        let _ = parser.parse_module();
        parser.first_this_param.clone()
    })
}

/// Debug dump of a module for snapshot tests.
pub fn dump(module: &ast::Module) -> String {
    format!("{:#?}", module)
}
