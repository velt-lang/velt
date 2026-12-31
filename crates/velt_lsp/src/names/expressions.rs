//! A class expression must repeat the name of its variable if it has a name.
//! A function expression has a name of its own. An exception is a generator
//! which, in Velt, calls itself through the constant it initializes.
use super::{Ident, Names, Role, Span, What};
use crate::text_scan::{self, Token, TokenKind};
use std::collections::HashMap;
use velt_syntax::scope::Use;

#[derive(Default)]
pub(super) struct Expressions<'a> {
    pub classes: Vec<&'a Ident>,
    pub functions: Vec<Span>,
    pub generators: HashMap<u32, &'a Ident>,
}

impl Expressions<'_> {
    pub fn record(&self, m: usize, text: &str, uses: &[Use<'_>], out: &mut Names) {
        if self.classes.is_empty() && self.functions.is_empty() {
            return;
        }
        let tokens = text_scan::scan(text, text.len());
        let starting = |lo| &tokens[tokens.partition_point(|t| t.lo < lo)..];
        let word = |t: &Token| &text[t.lo as usize..t.hi as usize];
        let declared = |lo| What::Declared(vec![(m, lo)]);

        // The parser keeps the first name of `const C = class C {}`.
        for id in &self.classes {
            let [eq, class, name, ..] = starting(id.span.hi) else {
                continue;
            };
            if word(eq) == "=" && word(class) == "class" && word(name) == id.name {
                let span = Span {
                    lo: name.lo,
                    hi: name.hi,
                    ..id.span
                };
                out.expressions.push((span, id.span));
                out.at.insert((span.lo, Role::Own), declared(id.span.lo));
            }
        }

        // Ordinary function expressions become arrows. Read only the
        // header at the expression's start: an inferred name has no token.
        for &expr in &self.functions {
            let mut start = starting(expr.lo);
            if start.first().is_some_and(|t| word(t) == "async") {
                start = &start[1..];
            }
            let [function, rest @ ..] = start else {
                continue;
            };
            if word(function) != "function" {
                continue;
            }
            let rest = match rest {
                [star, rest @ ..] if word(star) == "*" => rest,
                _ => rest,
            };
            let [name, next, ..] = rest else { continue };
            if name.kind != TokenKind::Ident
                || !matches!(word(next), "(" | "<")
                || next.hi > expr.hi
            {
                continue;
            }
            let span = Span {
                lo: name.lo,
                hi: name.hi,
                ..expr
            };
            out.at.insert((span.lo, Role::Own), declared(span.lo));
            let mut binding = span;
            // Keep the written scope even where the parser made an arrow:
            // a new name must not capture a default or a use in the body.
            let from = uses.partition_point(|(id, _)| id.span.lo < span.hi);
            for &(id, def) in &uses[from..] {
                if id.span.lo >= expr.hi {
                    break;
                }
                if id.name != word(name) {
                    continue;
                }
                if def.is_some_and(|d| d.span == span) {
                    if let Some(outer) = self.generators.get(&span.lo) {
                        binding = outer.span;
                    }
                } else if def.is_none_or(|d| d.span.lo < expr.lo || d.span.lo >= expr.hi) {
                    out.at.insert((id.span.lo, Role::Own), declared(span.lo));
                }
            }
            out.expressions.push((span, binding));
        }
    }
}
