//! Regular expression literals (`/ab+c/gi`). A `/` starts one where an operand is expected —
//! after an operator, `(`, `[`, `,`, `=`, `return`… — and is division after an operand (a name,
//! a literal, `)`, `]`, `}`, `x!`). The body is kept raw (escapes and `[...]` classes, in which `/`
//! does not end the literal); the parser turns it into `new RegExp("ab+c", "gi")` (std/regex).

use super::{Kw, Lexer, Payload, Tok, Token, TplPart};

impl Lexer<'_> {
    /// Is an operand expected here (no operand just ended)? Then a `/` starts a regular
    /// expression.
    pub(super) fn operand_expected(&self) -> bool {
        let mut before = self.toks.as_slice();
        while let [rest @ .., bang] = before {
            if bang.kind != Tok::Bang {
                break;
            }
            before = rest;
        }
        // `x! / 2`: a `!` after an operand is the non-null assertion, which ends one too.
        match (before.last(), self.toks.get(before.len())) {
            (Some(prev), Some(bang)) if self.asserts_non_null(before, prev, bang) => false,
            _ => expects_operand(&self.toks),
        }
    }

    /// Is the `bang` after `prev`, the last token of `before`, the non-null assertion? It is on the
    /// line of the operand it is about, where the operator `!` starts one of its own:
    /// `if (x) !/re/.test(s) || f();`, `} !/re/.test(s);`.
    fn asserts_non_null(&self, before: &[Token], prev: &Token, bang: &Token) -> bool {
        if expects_operand(before) || prev.kind == Tok::RBrace {
            return false;
        }
        let between = &self.text[prev.hi as usize..bang.lo as usize];
        !between.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
            && !(prev.kind == Tok::RParen && closes_statement_head(before))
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

/// Does the `)` that ends `toks` close the head of an `if`, a `while` or a `for`, after which a
/// statement starts?
fn closes_statement_head(toks: &[Token]) -> bool {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate().rev() {
        match t.kind {
            Tok::RParen => depth += 1,
            Tok::LParen => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let kind = |back: usize| Some(toks.get(i.checked_sub(back)?)?.kind);
            return match kind(1) {
                Some(Tok::Kw(Kw::If | Kw::While | Kw::For)) => !is_member(&toks[..i]),
                Some(Tok::Kw(Kw::Await)) => kind(2) == Some(Tok::Kw(Kw::For)),
                _ => false,
            };
        }
    }
    false
}

/// Is what follows `toks` directly in the parentheses of a `for`? An `of` anywhere else is a
/// variable, also at the start of a line after an operand (`let x = a` and then `of / 2 / b`).
fn in_loop_head(toks: &[Token]) -> bool {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate().rev() {
        match t.kind {
            Tok::RParen | Tok::RBracket | Tok::RBrace => depth += 1,
            Tok::LParen if depth == 0 => {
                let (before, _) = toks.split_at(i);
                return match before {
                    [.., f, a] if a.kind == Tok::Kw(Kw::Await) => f.kind == Tok::Kw(Kw::For),
                    [.., f] => f.kind == Tok::Kw(Kw::For) && !is_member(before),
                    [] => false,
                };
            }
            Tok::LBracket | Tok::LBrace if depth == 0 => return false,
            Tok::LParen | Tok::LBracket | Tok::LBrace => depth -= 1,
            _ => {}
        }
    }
    false
}

/// Is the last token of `toks` a member's name (`o.for`, `o?.of`)?
fn is_member(toks: &[Token]) -> bool {
    let before = toks.len().checked_sub(2).and_then(|i| toks.get(i));
    before.is_some_and(|t| matches!(t.kind, Tok::Dot | Tok::QuestionDot))
}

/// Does an operand follow the last token of `toks`: is it an operator, an opening bracket, a
/// keyword?
fn expects_operand(toks: &[Token]) -> bool {
    let [before @ .., prev] = toks else {
        return true;
    };
    match prev.kind {
        Tok::Ident
        | Tok::PrivateName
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
        Tok::Kw(_) if is_member(toks) => false,
        Tok::Kw(Kw::This | Kw::True | Kw::False | Kw::Null) => false,
        // Reserved words of JavaScript: no variable has these names.
        Tok::Kw(Kw::Case | Kw::In | Kw::Default) => true,
        // `for (const x of /a/.exec(s) ?? [])`: after the binding; a variable `of` has no operand
        // before it.
        Tok::Kw(Kw::Of) => {
            // `for (const of of /a/…)`: of a run, every other one is the keyword.
            let names = |t: &&Token| t.kind == Tok::Kw(Kw::Of);
            let run = before.iter().rev().take_while(names).count();
            let (bound, _) = before.split_at(before.len() - run);
            (run % 2 == 0) != expects_operand(bound) && in_loop_head(bound)
        }
        // A contextual keyword may be a variable (`from / 2`).
        Tok::Kw(k) => !k.is_soft(),
        _ => true,
    }
}
