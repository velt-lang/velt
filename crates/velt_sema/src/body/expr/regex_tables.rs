//! Which programs need the Unicode tables of regular expressions (std/text/regex/unicode_tables.velt,
//! 80 KB): those with a pattern that names a property (`\p{L}`), or one under the `i` flag with characters
//! past ASCII, whose other case the tables say. The pattern of `/…/` and of `new RegExp("…")` is known
//! here; any other may ask for all of them, and is noted as one that does. std's code reads the note
//! (`stdUsed("regexTables")`), and a program without it has neither the tables nor what reads them.
//!
//! A build for WebAssembly may compile the patterns itself (`CheckOptions::regex_images`): each known one is
//! noted there with its text ([`regex_noted`]), and any other as one that needs std's pattern compiler.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind as H};

/// The `stdUsed` name of "a pattern of the program may ask for the tables".
const REGEX_TABLES: &str = "regexTables";

/// The `stdUsed` name of "the program compiles patterns when it runs" (std/text/regex/engine.velt).
pub const REGEX_TEXT: &str = "regexText";

/// Before the length of the flags, a colon, the flags and the pattern in the note of a known one: either may
/// hold any character.
const KNOWN: &str = "regexKnown:";

/// The flags and the pattern that `noted`, a name of `hir::Program::std_noted`, tells of.
pub fn regex_noted(noted: &str) -> Option<(&str, &str)> {
    let (flags, texts) = noted.strip_prefix(KNOWN)?.split_once(':')?;
    texts.split_at_checked(flags.parse().ok()?)
}

impl FnCx<'_, '_> {
    /// `call`, a call of the constructor `ctor` with `args` (of `new` or `super`), noting that the
    /// program needs the tables where `ctor` is `RegExp`'s and its pattern may.
    pub(crate) fn noting_regex_tables(
        &mut self,
        call: hir::Expr,
        ctor: DefId,
        args: &[ast::Expr],
    ) -> hir::Expr {
        // Std makes no pattern of its own, only a copy (`new RegExp(this)`). What else calls the constructor
        // in its module is the class as a value (`ctor_values.rs`), which takes any pattern.
        let copies = matches!(args, [a] if matches!(a.kind, ast::ExprKind::This));
        let copies = copies && self.cx.scopes[self.module].is_std;
        if copies || !self.constructs_regexp(ctor) {
            return call;
        }
        let known = super::super::regex_args::literal_texts(args);
        let mut names = vec![];
        if known.is_none_or(|(pattern, flags)| asks_tables(pattern, flags)) {
            names.push(REGEX_TABLES.to_string());
        }
        if self.cx.wasm32 {
            names.push(match known {
                Some((pattern, flags)) => format!("{KNOWN}{}:{flags}{pattern}", flags.len()),
                None => REGEX_TEXT.to_string(),
            });
        }
        if names.is_empty() {
            return call;
        }
        let (ty, span): (_, Span) = (call.ty, call.span);
        let mut notes = vec![];
        for name in names {
            let name = self.str_lit(&name, span);
            let unit = self.cx.ty.unit;
            let note = self.intrinsic(hir::Intrinsic::NoteStdUse, vec![name], unit, span);
            notes.push(hir::Stmt {
                kind: hir::StmtKind::Expr(note),
                span,
            });
        }
        let block = super::super::accessor_rmw::block(notes, Some(call), span);
        self.mk(H::Block(block), ty, span)
    }

    /// Is `ctor` the constructor of std's `RegExp`?
    fn constructs_regexp(&self, ctor: DefId) -> bool {
        let Some(DefInfo::Fn(f)) = self.cx.info.get(ctor.0 as usize) else {
            return false;
        };
        let class = f.owner.and_then(|o| self.cx.adt(o));
        class.is_some_and(|a| a.qual_name == velt_common::std_item!(text_regex_regexp, "RegExp"))
    }
}

/// May compiling `pattern` with `flags` ask for a table? Yes where it isn't sure: std's parser
/// (std/text/regex/parse_escape.velt) says what each part means, this only what it can hold.
fn asks_tables(pattern: &str, flags: &str) -> bool {
    let any = |of: &str| flags.contains(|c| of.contains(c));
    let (unicode, folds) = (any("uv"), flags.contains('i'));
    // Sets of sets, which are closed over case one by one.
    if folds && flags.contains('v') {
        return true;
    }
    // A group's name takes any letter.
    let named = pattern.contains("(?<");
    if !pattern.is_ascii() && (folds || named) {
        return true;
    }
    let mut class = false;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => class = true,
            ']' => class = false,
            '\\' => match chars.next() {
                Some('p' | 'P') if unicode => return true,
                // A character by its number.
                Some('u') if folds || named => return true,
                Some('x' | 'c' | '0'..='9') if folds => return true,
                // All but some characters, which the class around is then closed over. (Alone such a
                // set is the complement of a closed one. White space has one case.)
                Some('D' | 'W' | 'S') if folds && class => return true,
                _ => {}
            },
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::asks_tables;

    #[test]
    fn a_pattern_of_ascii_asks_for_no_table() {
        for (pattern, flags) in [
            (r"(\d+)-([a-z]+)", "g"),
            (r"^\s*[\w\s-]+.*$", "imsu"),
            (r"[^a-z]|\W|\S|\D", "i"),
            // Without `u` a letter, and an escaped backslash before one.
            (r"\p{L}", ""),
            (r"\\p{L}", "u"),
            ("é+", "u"),
            (r"\u00e9[\x80-\xff]", ""),
            (r"(?<year>\d{4})", "i"),
        ] {
            assert!(!asks_tables(pattern, flags), "/{pattern}/{flags}");
        }
    }

    #[test]
    fn a_property_or_another_case_past_ascii_asks_for_one() {
        for (pattern, flags) in [
            (r"\p{L}", "u"),
            (r"[^\P{Lu}]", "v"),
            ("é", "i"),
            (r"\u00e9", "iu"),
            (r"\xe9", "i"),
            (r"\351", "i"),
            (r"[\W_]", "i"),
            (r"[\S]", "i"),
            ("[a-z]", "iv"),
            ("(?<jahr_ä>x)", ""),
            (r"(?<\u00e4>x)", ""),
        ] {
            assert!(asks_tables(pattern, flags), "/{pattern}/{flags}");
        }
    }
}
