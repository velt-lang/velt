//! Regular expression literals (`/ab+c/gi`). A `/` starts one where an operand is expected —
//! after an operator, `(`, `[`, `,`, `=`, `return`… — and is division after an operand (a name,
//! a literal, `)`, `]`, `}`). The body is kept raw (escapes and `[...]` classes, in which `/`
//! does not end the literal); the parser turns it into `new RegExp("ab+c", "gi")` (std/regex).

use super::{Kw, Lexer, Payload, Tok, TplPart};

impl Lexer<'_> {
    /// Is an operand expected here (no operand just ended)? Then a `/` starts a regular
    /// expression.
    pub(super) fn operand_expected(&self) -> bool {
        let Some(prev) = self.toks.last() else {
            return true;
        };
        match prev.kind {
            Tok::Ident
            | Tok::Int(_)
            | Tok::Float(_)
            | Tok::Str(_)
            | Tok::Regex(_)
            | Tok::RParen
            | Tok::RBracket
            | Tok::RBrace
            | Tok::PlusPlus
            | Tok::MinusMinus
            | Tok::JsxGt
            | Tok::JsxSlashGt
            | Tok::Template(_, TplPart::NoSub | TplPart::Tail) => false,
            Tok::Kw(Kw::Of) => self.loop_of(),
            // A contextual keyword may be a variable (`from / 2`).
            Tok::Kw(k) => !k.is_soft() && !matches!(k, Kw::This | Kw::True | Kw::False | Kw::Null),
            _ => true,
        }
    }

    /// Is the `of` just read a `for...of`'s (`for (const f of /a/g.flags)`)? It is right after a
    /// variable or a pattern, on the same line; anywhere else `of` is a variable (`of / 2`).
    fn loop_of(&self) -> bool {
        let [.., before, of] = self.toks.as_slice() else {
            return false;
        };
        matches!(before.kind, Tok::Ident | Tok::RBracket | Tok::RBrace)
            && !self.src[before.hi as usize..of.lo as usize].contains(&b'\n')
    }

    /// A regular expression literal at `self.pos`, if a `/` starts one here.
    pub(super) fn regex_start(&mut self) -> Option<Tok> {
        let c = self.at(0);
        if c != b'/' || matches!(self.at(1), b'/' | b'*' | b'=') || !self.operand_expected() {
            return None;
        }
        self.regex()
    }

    /// `/body/flags` at `self.pos` (a `/`); `None` (nothing consumed) when no closing `/`
    /// follows on the same line, so the `/` is lexed as division as before.
    fn regex(&mut self) -> Option<Tok> {
        let start = self.pos;
        let mut i = start + 1;
        let (mut class, mut escaped) = (false, false);
        loop {
            let c = *self.src.get(i)?;
            match c {
                b'\n' | b'\r' => return None,
                // U+2028 / U+2029 end a line too, also after a `\`.
                0xE2 if self.src.get(i + 1) == Some(&0x80)
                    && matches!(self.src.get(i + 2), Some(0xA8 | 0xA9)) =>
                {
                    return None
                }
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'[' => class = true,
                b']' => class = false,
                b'/' if !class => break,
                _ => {}
            }
            i += 1;
        }
        let source = self.text[start + 1..i].to_string();
        i += 1;
        let flags_at = i;
        while self.src.get(i).is_some_and(|c| c.is_ascii_alphabetic()) {
            i += 1;
        }
        let flags = self.text[flags_at..i].to_string();
        self.pos = i;
        Some(Tok::Regex(
            self.push_payload(Payload::Regex { source, flags }),
        ))
    }
}
