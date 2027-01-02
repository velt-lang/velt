//! Recursive-descent parser over the token stream. This module holds the parser state and the
//! token/diagnostic primitives; grammar lives in the submodules:
//! `items`/`type_decls`/`members` (declarations), `imports` (imports and re-exports), `stmt`,
//! `expr` (operators), `postfix` (calls, members), `primary` (atoms), `jsx`, `arrow`, `for_loop`,
//! `types`, `patterns`, `undefined` (the rejected `undefined`), `type_assertion` (the rejected
//! `<T>x` of `.ts` files), `asi` (the warning for lines that continue a statement under automatic
//! semicolon insertion), and `recovery` (error synchronization).

mod ambient;
mod arrow;
mod asi;
mod augment;
mod c_decls;
mod cast_types;
mod declare_forms;
mod decorators;
mod default_exports;
pub(crate) mod default_types;
mod expr;
mod field_types;
mod fn_exprs;
mod for_js;
mod for_loop;
mod import_meta;
mod import_types;
mod imports;
mod index_signatures;
mod items;
mod jsx;
mod members;
mod namespaces;
mod new_target;
mod num_arrays;
mod object_accessors;
pub(crate) mod optional_types;
mod param_patterns;
mod param_props;
mod param_queries;
mod paren_match;
mod patterns;
mod postfix;
mod primary;
mod recovery;
mod result_types;
pub(crate) mod script;
pub(crate) mod script_names;
mod setter_types;
pub(crate) mod static_blocks;
mod stmt;
mod switch;
mod symbol_keys;
mod tuple_types;
mod type_assertion;
mod type_decls;
mod type_level;
mod type_members;
mod types;
mod undefined;
mod unsafe_code;
mod var_decls;

use rustc_hash::FxHashMap;
use std::collections::BTreeSet;

use crate::ast::*;
use crate::lexer::{Kw, Lexer, Payload, Tok, Token};
use paren_match::ParenMatches;
use velt_common::{Diagnostic, FileId, Span};

/// Marker: an error was already reported to `Parser::diags`.
#[derive(Debug)]
pub(crate) struct Fail;
pub(crate) type PResult<T> = Result<T, Fail>;

/// Maximum syntactic nesting depth (expressions, statements, types, patterns) before we bail out
/// with a diagnostic instead of risking a stack overflow. One level costs roughly 6 KB of stack in
/// debug builds; `parse_file` runs the parser on a thread with a large stack (see `lib.rs`).
const MAX_DEPTH: u32 = 256;

/// Parser state for one file.
pub(crate) struct Parser<'a> {
    src: &'a str,
    file: FileId,
    /// Tokens are lexed on demand, so the parser can have a `<` re-lexed as JSX once it knows
    /// that an expression starts there (`relex_jsx`). Looking ahead (`peek`, `nth`) may lex
    /// further, which is why even the lookahead helpers take `&mut self`.
    lx: Lexer<'a>,
    pos: usize,
    /// End offset of the most recently consumed token.
    prev_hi: u32,
    next_id: u32,
    /// `Module::fn_names`, in the order they were met.
    fn_names: Vec<(Span, String)>,
    /// `Module::value_catches`, in the order they were met.
    value_catches: Vec<(Span, bool)>,
    /// Parser diagnostics produced so far (the lexer's are collected by `finish`).
    pub(crate) diags: Vec<Diagnostic>,
    depth: u32,
    /// Nesting count of speculative parses. While non-zero, diagnostics are suppressed (a failed
    /// attempt would discard them anyway), which keeps backtracking cheap.
    speculating: u32,
    /// Matching parentheses, found on demand (`paren_match`).
    paren_matches: ParenMatches,
    /// A plain `.ts` file: `<T>x` there is TypeScript's type assertion, not JSX
    /// (`type_assertion`).
    pub(crate) plain_ts: bool,
    /// Make a large array literal of numbers one packed node ([`crate::ast::NumArray`]); off
    /// for the formatter, which prints every element as written.
    pub(crate) pack_numbers: bool,
    /// The declarators after the first of `let a = 1, b = 2;` (`parse_var_decl`), for the
    /// statement or item list to add after the first one.
    more_vars: Vec<VarDecl>,
    /// Items an item adds after itself (`export default function f` adds `export { f as
    /// default }`, `default_exports`), for the item list to add after it.
    more_items: Vec<Item>,
    /// The name of the declaration after `export default` when it has none
    /// (`default_exports`).
    anonymous_default: Option<Ident>,
    /// Parsing the declaration after `export default`, whose overload signatures each start with
    /// `export default` (`default_exports`).
    default_overloads: bool,
    /// A `.ts` or `.tsx` file: `export default enum` is refused, as TypeScript refuses it.
    pub(crate) typescript: bool,
    /// The module is only written as JavaScript ([`crate::ParseOptions::for_js`]).
    for_js: bool,
    /// The abstract setter of the abstract property just parsed (`members::abstracts`), for
    /// the class body to add after its getter.
    abstract_setter: Option<Method>,
    /// The name of the field just read that has `override`, for the class to check that it
    /// extends one.
    override_field: Option<Span>,
    /// How many `static { … }` blocks the file has had so far: each is named by its number
    /// (`static_blocks`), which formatting does not change.
    static_blocks: u32,
    /// Where the last object type with an accessor (`{ get v(): T }`) starts
    /// (`type_members::parse_type_alias_item`).
    accessor_type: Option<u32>,
    /// The names computed keys `[NAME]` mention (`parse_symbol_key`): a script keeps a top-level
    /// `const` of such a name at module level, where sema can resolve the key (`kept_vars`).
    computed_keys: BTreeSet<String>,
    /// Is `[globalThis.Symbol.<name>]` the well-known symbol's key (`symbol_keys.rs`)? Off when
    /// the module declares `globalThis` and is parsed again (`crate::parse_global_this`).
    pub(crate) global_this_keys: bool,
    /// Did a key read `globalThis.Symbol.<name>` as the well-known symbol?
    spelled_global_this: bool,
    /// In the head of a `for` loop before its first `;`, outside the places `allow_in` covers:
    /// `in` there is the loop's (`for (k in o)`), not the operator (`"k" in o`), as in
    /// JavaScript's grammar (`[~In]`).
    no_in: bool,
    /// At the end of an arrow function's result type, where the `=>` after a `(…)` may be the
    /// arrow's (`result_types`).
    arrow_result: bool,
    /// How many type queries (`typeof x` in a type) were read (`param_queries`).
    queries: u32,
    /// Ambient declarations read so far, when the caller asked for them (`ambient`).
    pub(crate) ambient: Option<Vec<crate::Ambient>>,
    /// Build-time constants: the identifier expression (or shorthand property) starting at
    /// one of these offsets is the literal (`crate::ParseOptions::defines`).
    pub(crate) define_at: Option<&'a FxHashMap<u32, Lit>>,
    /// An `import` or `export` was seen at the top level (`crate::Parsed::is_module`).
    pub(crate) saw_module_syntax: bool,
    /// The next signature parsed belongs to a declaration, so its parameters may have decorators.
    decorated_params: bool,
    /// The next signature parsed is a setter's, whose parameter may have no type
    /// (`setter_types`).
    setter_param: bool,
    /// The next function body parsed is a class member's, whose `super` is the class's base.
    member_body: bool,
    /// In a function or an object literal's method, which has no such `super` (`new_target`).
    no_super: bool,
    /// Where the item being parsed starts after its decorators: before an `export` it may have.
    after_decorators: u32,
    /// Where the module first mentions `import.meta` (`import_meta`).
    import_meta: Option<Span>,
    /// The module has a `using` or `await using` declaration (`suppressed_error_import`).
    using_decl: bool,
    /// The module declares an async C function (`native_call_imports`).
    c_async: bool,
    /// The module declares an async C function with a `Completion<R>` (`native_complete_imports`).
    c_complete: bool,
    /// The rows of `crate::CALL_HOLDS` their parameters use, a bit each (`call_hold_import`).
    c_async_holds: u32,
    /// The module declares an async C function with a pointer parameter (`held_ptr_import`).
    c_async_ptrs: bool,
    /// The modules named by `import("m")` types: (namespace name, specifier, its span).
    import_types: Vec<(String, String, Span)>,
    /// The `this: T` parameter of the parameter list parsed last (`parse_this_param`): its span
    /// and `T`.
    this_param: Option<(Span, TypeExpr)>,
    /// The class whose members are being parsed, as a type, where `this` is an instance of it.
    class_type: Option<TypeExpr>,
    /// The value of the object-literal property being parsed is a function expression
    /// (`{ get: function () { ... } }`), whose `this` TypeScript types as the literal.
    fn_in_object: bool,
    /// The first `this: T` parameter parsed (`velt fmt` refuses files with them).
    pub(crate) first_this_param: Option<std::ops::Range<u32>>,
    /// The block parsed next is a function body (`parse_fn_body`): a `var` may be declared
    /// directly in it.
    fn_body_next: bool,
    /// In a constructor's body, outside the functions in it (`new_target`).
    in_ctor: bool,
    /// The next type reference is an expression's (`new Map<K, V>()`) or a heritage clause's
    /// (`extends Base<T>`): its type arguments may start on the next line
    /// (`parse_named_type_with`).
    type_args_any_line: bool,
    /// The statement parsed next is directly in a function body or at the top level, where
    /// `var` declares what `let` does (`var_stmt`). Taken by the statement it is set for.
    var_ok: bool,
    /// Token index where the statement (or item, or member) being parsed starts
    /// (`asi::begin_statement`).
    stmt_start: usize,
    /// `asi::bracket_depth_at`'s progress.
    depth_scan: asi::DepthScan,
}

/// Parser position for backtracking (speculative parsing).
#[derive(Clone, Copy)]
struct Snapshot {
    pos: usize,
    prev_hi: u32,
    next_id: u32,
    ndiags: usize,
    depth: u32,
}

impl<'a> Parser<'a> {
    pub(crate) fn new(file: FileId, src: &'a str) -> Self {
        Parser {
            src,
            file,
            lx: Lexer::new(file, src),
            pos: 0,
            prev_hi: 0,
            next_id: 0,
            fn_names: Vec::new(),
            value_catches: Vec::new(),
            diags: Vec::new(),
            depth: 0,
            speculating: 0,
            paren_matches: ParenMatches::default(),
            plain_ts: false,
            pack_numbers: true,
            more_vars: Vec::new(),
            more_items: Vec::new(),
            anonymous_default: None,
            default_overloads: false,
            typescript: false,
            for_js: false,
            abstract_setter: None,
            override_field: None,
            static_blocks: 0,
            accessor_type: None,
            this_param: None,
            class_type: None,
            fn_in_object: false,
            first_this_param: None,
            fn_body_next: false,
            in_ctor: false,
            type_args_any_line: false,
            var_ok: false,
            stmt_start: 0,
            depth_scan: asi::DepthScan::default(),
            computed_keys: BTreeSet::new(),
            global_this_keys: true,
            spelled_global_this: false,
            no_in: false,
            arrow_result: false,
            queries: 0,
            ambient: None,
            define_at: None,
            saw_module_syntax: false,
            decorated_params: false,
            setter_param: false,
            member_body: false,
            no_super: false,
            after_decorators: 0,
            import_meta: None,
            using_decl: false,
            c_async: false,
            c_complete: false,
            c_async_holds: 0,
            c_async_ptrs: false,
            import_types: vec![],
        }
    }

    /// Before the first token is read: also read what only JavaScript has.
    pub(crate) fn read_for_js(&mut self) {
        self.for_js = true;
        self.lx.read_for_js();
    }

    /// Lexer diagnostics followed by parser diagnostics, and the comment ranges.
    pub(crate) fn finish(self) -> (Vec<Diagnostic>, Vec<std::ops::Range<u32>>) {
        let lx = self.lx;
        let mut diags = lx.diags;
        diags.extend(self.diags);
        (diags, lx.comments)
    }

    /// The byte ranges of the tokens as they were read in the end, JSX as JSX.
    pub(crate) fn token_ranges(self) -> Vec<std::ops::Range<u32>> {
        let toks = self.lx.toks.iter().filter(|t| t.lo < t.hi);
        toks.map(|t| t.lo..t.hi).collect()
    }

    /// Token `i` (the `Eof` token past the end), lexing up to it if needed.
    #[inline]
    fn tok(&mut self, i: usize) -> Token {
        // Lookahead is short, so nearly every access hits a token lexed already.
        if let Some(&t) = self.lx.toks.get(i) {
            return t;
        }
        self.lex_up_to(i)
    }

    /// `tok` for a token not lexed yet: once per batch of tokens, so kept out of line.
    #[cold]
    #[inline(never)]
    fn lex_up_to(&mut self, i: usize) -> Token {
        self.lx.fill(i);
        let last = self.lx.toks.len() - 1;
        self.lx.toks[i.min(last)]
    }

    /// Re-lexes the `<` at the cursor as the start of a JSX element: the parser decided an
    /// expression starts here and it is not a generic arrow. Tokens after the cursor change, so
    /// lookahead caches that saw them are dropped; only those, so a file full of elements still
    /// parses in linear time.
    fn relex_jsx(&mut self) {
        let i = self.pos;
        self.lx.relex_jsx(i);
        self.paren_matches.forget_from(i);
    }

    // ───────────────────────────── token access ─────────────────────────────

    #[inline]
    fn peek(&mut self) -> Tok {
        self.tok(self.pos).kind
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Tok {
        self.tok(self.pos + n).kind
    }

    /// Are tokens `pos+n` and `pos+n+1` directly adjacent (no whitespace between)?
    fn adjacent(&mut self, n: usize) -> bool {
        let a = self.tok(self.pos + n);
        a.kind != Tok::Eof && a.hi == self.tok(self.pos + n + 1).lo
    }

    fn cur_lo(&mut self) -> u32 {
        self.tok(self.pos).lo
    }

    fn cur_span(&mut self) -> Span {
        let t = self.tok(self.pos);
        Span::new(self.file, t.lo, t.hi)
    }

    #[inline]
    fn bump(&mut self) {
        crate::work::add(1);
        let t = self.tok(self.pos);
        if t.kind != Tok::Eof {
            self.prev_hi = t.hi;
            self.pos += 1;
        }
    }

    #[inline]
    fn at(&mut self, t: Tok) -> bool {
        self.peek() == t
    }

    fn at_kw(&mut self, k: Kw) -> bool {
        self.peek() == Tok::Kw(k)
    }

    fn cur_kw(&mut self) -> Option<Kw> {
        match self.peek() {
            Tok::Kw(k) => Some(k),
            _ => None,
        }
    }

    #[inline]
    fn eat(&mut self, t: Tok) -> bool {
        let hit = self.at(t);
        if hit {
            self.bump();
        }
        hit
    }

    fn eat_kw(&mut self, k: Kw) -> bool {
        self.eat(Tok::Kw(k))
    }

    fn expect(&mut self, t: Tok) -> PResult<()> {
        if self.eat(t) {
            return Ok(());
        }
        if self.speculating == 0 {
            self.error_expected(&format!("`{}`", t.describe()));
        }
        Err(Fail)
    }

    fn expect_kw(&mut self, k: Kw, spelling: &str) -> PResult<()> {
        if self.eat_kw(k) {
            return Ok(());
        }
        self.error_expected(&format!("`{}`", spelling));
        Err(Fail)
    }

    /// The end of a statement: a `;`, or, by automatic semicolon insertion (ECMAScript's rules,
    /// as TypeScript and Node apply them), a line break before the cursor, a `}` or the end of
    /// the file (`asi`). Consumes the `;` if there is one. A `for (;;)` header takes its `;`s
    /// with `expect(Tok::Semi)` instead: no semicolon is ever inserted there.
    fn expect_semi(&mut self) -> PResult<()> {
        if self.eat(Tok::Semi) || self.at_inserted_semi() {
            return Ok(());
        }
        self.expect(Tok::Semi)
    }

    /// Would automatic semicolon insertion end a statement before the cursor: a line break
    /// before it, a `}` or the end of the file?
    fn at_inserted_semi(&mut self) -> bool {
        matches!(self.peek(), Tok::RBrace | Tok::Eof) || self.line_break_before()
    }

    /// Is there a line break between tokens `pos + n` and `pos + n + 1`?
    fn line_break_after(&mut self, n: usize) -> bool {
        let hi = self.tok(self.pos + n).hi;
        let lo = self.tok(self.pos + n + 1).lo;
        self.text(hi.min(lo), lo)
            .contains(['\n', '\r', '\u{2028}', '\u{2029}'])
    }

    /// At `type`, `interface` or `declare` (also after `export`) followed by a line break: not a
    /// declaration, as in TypeScript (`nextTokenIsIdentifierOnSameLine`), so the word is read as
    /// an expression.
    fn at_decl_word_before_line_break(&mut self) -> bool {
        let k = usize::from(self.at_kw(Kw::Export));
        matches!(self.nth(k), Tok::Kw(Kw::Type | Kw::Interface | Kw::Declare))
            && self.line_break_after(k)
    }

    /// At `async function` with no line break after `async` (a line break there ends a
    /// statement `async`, as in JavaScript).
    fn at_async_function(&mut self) -> bool {
        self.at_kw(Kw::Async) && self.nth(1) == Tok::Kw(Kw::Function) && !self.line_break_after(0)
    }

    /// Is there a line break between the last consumed token and the cursor (in whitespace or
    /// a comment)?
    fn line_break_before(&mut self) -> bool {
        let lo = self.cur_lo();
        let gap = self.text(self.prev_hi.min(lo), lo);
        gap.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
    }

    /// The end of a bodiless signature (an overload or a `declare function`): a `;`, or, by
    /// TypeScript's automatic semicolon insertion, a line break, `}` or the end of the file
    /// before anything but `{`. Consumes the `;` if there is one.
    fn eat_signature_end(&mut self) -> bool {
        if self.eat(Tok::Semi) {
            return true;
        }
        !self.at(Tok::LBrace) && self.at_inserted_semi()
    }

    /// The literal payload of a token.
    fn payload(&self, idx: u32) -> Option<&Payload> {
        self.lx.payloads.get(idx as usize)
    }

    /// Cooked text of a `Str`/`Template` token payload.
    fn payload_text(&self, idx: u32) -> String {
        match self.payload(idx) {
            Some(Payload::Text(s)) => s.clone(),
            _ => String::new(),
        }
    }

    // ───────────────────────────── diagnostics ─────────────────────────────

    /// Description of the current token for "found ..." messages.
    fn found(&mut self) -> String {
        let t = self.tok(self.pos);
        if t.kind == Tok::Eof {
            return "end of file".to_string();
        }
        let text = self.text(t.lo, t.hi);
        let mut shown: String = text.chars().take(24).collect();
        if shown.len() < text.len() {
            shown.push('…');
        }
        format!("`{}`", shown.replace('\n', "\\n"))
    }

    fn error(&mut self, msg: impl Into<String>, span: Span) {
        if self.speculating == 0 {
            self.diags.push(Diagnostic::error(msg, span));
        }
    }

    /// `expected <what>, found <current token>` at the current token.
    fn error_expected(&mut self, what: &str) {
        if self.speculating > 0 {
            return;
        }
        let msg = if self.at_kw(Kw::Yield) && matches!(what, "identifier" | "pattern") {
            "`yield` is a reserved word and cannot be used as a name (as in TypeScript): choose another name".to_string()
        } else {
            format!("expected {}, found {}", what, self.found())
        };
        let span = self.cur_span();
        self.error(msg, span);
    }

    // ───────────────────────────── nodes & spans ─────────────────────────────

    /// Span from `lo` to the end of the last consumed token.
    fn span_from(&self, lo: u32) -> Span {
        Span::new(self.file, lo, self.prev_hi.max(lo))
    }

    fn new_id(&mut self) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id += 1;
        id
    }

    fn mk_expr(&mut self, kind: ExprKind, span: Span) -> Expr {
        Expr {
            id: self.new_id(),
            kind,
            span,
        }
    }

    fn mk_pat(&mut self, kind: PatternKind, span: Span) -> Pattern {
        Pattern {
            id: self.new_id(),
            kind,
            span,
        }
    }

    // ───────────────────────────── speculation & depth ─────────────────────────────

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            pos: self.pos,
            prev_hi: self.prev_hi,
            next_id: self.next_id,
            ndiags: self.diags.len(),
            depth: self.depth,
        }
    }

    /// Rewinds to `s`, discarding diagnostics and node ids produced since.
    fn restore(&mut self, s: Snapshot) {
        self.pos = s.pos;
        self.prev_hi = s.prev_hi;
        self.next_id = s.next_id;
        self.diags.truncate(s.ndiags);
        self.depth = s.depth;
    }

    /// Tries `f` without committing: on failure the parser is rewound and `None` returned.
    /// Diagnostics are suppressed meanwhile; a successful attempt produces none anyway because the
    /// speculated grammar (types, parameter lists) does no error recovery.
    fn speculate<T>(&mut self, f: impl FnOnce(&mut Self) -> PResult<T>) -> Option<T> {
        let snap = self.snapshot();
        self.speculating += 1;
        let result = f(self);
        self.speculating -= 1;
        match result {
            Ok(v) => Some(v),
            Err(Fail) => {
                self.restore(snap);
                None
            }
        }
    }

    /// Runs `f` one nesting level deeper, failing cleanly if the input nests absurdly deep.
    fn guarded<T>(&mut self, f: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        if self.depth >= MAX_DEPTH {
            let span = self.cur_span();
            self.error("expression or statement is nested too deeply", span);
            return Err(Fail);
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    /// Runs `f` where `in` is the operator again (`[+In]` in JavaScript's grammar: inside
    /// parentheses, brackets, braces, call arguments, template substitutions and a
    /// conditional's consequent), also within a `for` head's initializer.
    pub(super) fn allow_in<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let no_in = std::mem::replace(&mut self.no_in, false);
        let r = f(self);
        self.no_in = no_in;
        r
    }

    // ───────────────────────────── identifiers ─────────────────────────────

    fn text(&self, lo: u32, hi: u32) -> &'a str {
        self.src.get(lo as usize..hi as usize).unwrap_or("")
    }

    /// Identifier or contextual keyword usable as a name.
    fn is_ident_like(t: Tok) -> bool {
        match t {
            Tok::Ident => true,
            Tok::Kw(k) => k.is_soft(),
            _ => false,
        }
    }

    /// Any identifier or keyword (property / member names).
    fn is_name(t: Tok) -> bool {
        matches!(t, Tok::Ident | Tok::Kw(_))
    }

    /// Is the cursor at the plain identifier `word` (a contextual keyword such as `extend`)?
    fn at_word(&mut self, word: &str) -> bool {
        let t = self.tok(self.pos);
        // Compared as bytes: slicing the source as `str` checks character boundaries, which a
        // comparison does not need (a token's span is on them anyway).
        t.kind == Tok::Ident
            && self.src.as_bytes().get(t.lo as usize..t.hi as usize) == Some(word.as_bytes())
    }

    fn at_ident_like(&mut self) -> bool {
        Self::is_ident_like(self.peek())
    }

    fn parse_ident(&mut self) -> PResult<Ident> {
        if self.at_ident_like() {
            return Ok(self.take_ident());
        }
        self.error_expected("identifier");
        Err(Fail)
    }

    fn parse_prop_name(&mut self) -> PResult<Ident> {
        if Self::is_name(self.peek()) {
            return Ok(self.take_ident());
        }
        if self.at(Tok::PrivateName) {
            // TS18016; taken, so the rest of the declaration parses.
            let span = self.cur_span();
            self.error("private names are only allowed in class bodies", span);
            return Ok(self.take_ident());
        }
        self.error_expected("identifier");
        Err(Fail)
    }

    /// A property name that may be quoted, as in TypeScript: `name`, a keyword, or a string
    /// literal (`"content-type"`, `"client:load"`) whose text becomes the name. Used where a
    /// field is named (object types, interface fields, destructuring); object literals take
    /// quoted keys themselves (`parse_object_prop`). Also a number (`1.5: T`) and a computed
    /// key ([`Self::member_key_len`], with paths).
    fn parse_prop_key(&mut self) -> PResult<Ident> {
        self.parse_prop_key_with(true)
    }

    /// A key in a destructuring pattern: a computed key other than a symbol key (`[k]`,
    /// `["a"]`, `[1.5]`, `[-1]`; `parse_pattern_computed_key`), a number (`1.5`, through
    /// `number_key`), or [`Self::parse_prop_key`]'s.
    fn parse_pattern_key(&mut self) -> PResult<Ident> {
        match self.peek() {
            Tok::LBracket if !self.at_symbol_key() => self.parse_pattern_computed_key(),
            Tok::Int(_) | Tok::Float(_) => self.parse_number_name(),
            _ => self.parse_prop_key(),
        }
    }

    fn parse_prop_key_with(&mut self, paths: bool) -> PResult<Ident> {
        if self.at_inline_symbol_key() {
            return Err(self.reject_inline_symbol_key());
        }
        if self.member_key_len(0, paths) > 0 {
            return self.parse_member_key();
        }
        if matches!(self.peek(), Tok::Int(_) | Tok::Float(_)) {
            return self.parse_number_name();
        }
        if let Tok::Str(idx) = self.peek() {
            let key = Ident {
                name: self.payload_text(idx),
                span: self.cur_span(),
            };
            self.bump();
            self.check_quoted_key(&key);
            return Ok(key);
        }
        self.parse_prop_name()
    }

    /// A quoted property name whose text Velt uses for something else: `"#x"` reads as an ES
    /// private name, `"[Symbol.iterator]"` and names starting with the noncharacter U+FFFF as
    /// symbol keys internally, so they are rejected rather than silently taking that meaning;
    /// `"__proto__"` names the prototype in JS.
    fn check_quoted_key(&mut self, key: &Ident) {
        if key.name == "__proto__" {
            self.error(
                "the property name \"__proto__\" is not supported: in JavaScript it sets the object's prototype and creates no property",
                key.span,
            );
        } else if key.name.starts_with(crate::ast::PRIVATE_NAME_PREFIX)
            || key.name.starts_with("[Symbol.")
            || key.name.starts_with('\u{FFFF}')
        {
            self.error(
                format!(
                    "the property name {:?} is not supported: Velt uses names starting with {} for private names and symbol keys",
                    key.name,
                    match key.name.starts_with('\u{FFFF}') {
                        true => "`#`, `[Symbol.` and U+FFFF",
                        false => "`#` and `[Symbol.`",
                    }
                ),
                key.span,
            );
        }
    }

    /// Consumes the current token as an identifier (the caller checked its kind).
    fn take_ident(&mut self) -> Ident {
        let t = self.tok(self.pos);
        self.bump();
        Ident {
            name: self.text(t.lo, t.hi).to_string(),
            span: Span::new(self.file, t.lo, t.hi),
        }
    }
}
