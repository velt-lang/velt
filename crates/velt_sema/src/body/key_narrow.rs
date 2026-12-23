//! Narrowing of `r[k]` with a `const` key (`field_narrow`), as TypeScript narrows an element
//! access whose key is a `const`: after `if (!slots[name]) slots[name] = [];`, `slots[name]` is
//! not `undefined`, and in `for (const k in r)` neither is `r[k]` (the loop tests `r[RECORD_HAS](k)`
//! first, `object_keys`). The key is part of the field path (`\0` and the key local's index,
//! which no property name written in a program has), so the path is narrowed, joined and
//! dropped like `r.name`: assigning `r` or `r[k]`, or `delete r[k]`, drops it. A narrowed read
//! is checked again where it happens (`UnwrapSome` of a value that is not a local), as for
//! fields: a call in between may have deleted the key.
//!
//! So is an element with a literal index (`if (os[0].f !== null) os[0].f(7)`, #5604), `\0#` and the
//! index. A method that moves or removes elements (`os.shift()`), and an assignment to an element
//! whose index is no literal, drop it too: TypeScript goes on with what it tested, but the
//! program may read another element then, whose `null` it prints or passes on as Node does.

use velt_syntax::ast;

use super::switch::cases::strip_parens;
use super::{FnCx, Want};
use crate::hir;

/// What the path element of a literal index starts with.
pub(super) const ELEMENT: &str = "\0#";

/// The methods of an array that put other elements at its indexes.
const MOVES_ELEMENTS: &[&str] = &[
    "copyWithin",
    "fill",
    "pop",
    "reverse",
    "shift",
    "sort",
    "splice",
    "truncate",
    "unshift",
];

impl FnCx<'_, '_> {
    /// The operand `inner` of `inner!`, borrowed. `xs[0]!` needs the value, so an element is read
    /// as what a test narrowed it to.
    pub(crate) fn asserted_read(&mut self, inner: &ast::Expr) -> hir::Expr {
        match strip_parens(inner).kind {
            ast::ExprKind::Index { .. } => self.payload_expr(inner, None, Want::Borrow),
            _ => self.expr(inner, None, Want::Borrow),
        }
    }

    /// `object[k]` where `k` names a `const` local (in parentheses or not): the object and the
    /// path element that stands for the key (the key itself when `k` holds one literal).
    pub(crate) fn keyed_view<'e>(
        &mut self,
        e: &'e ast::Expr,
    ) -> Option<(&'e ast::Expr, ast::Ident)> {
        let ast::ExprKind::Index {
            object,
            index,
            more,
            optional: false,
        } = &e.kind
        else {
            return None;
        };
        if !more.is_empty() {
            return None;
        }
        // A `const` holding one literal key is that key (`o[K]` reads as `o.k`, `member`).
        if let Some(name) = self.path_key(index) {
            let span = index.span;
            return Some((object, ast::Ident { name, span }));
        }
        let prop = self.key_prop(index)?;
        Some((object, prop))
    }

    /// The one key `index` is: a string (`single_key`), or the text of an element's index (`p[0]`).
    pub(crate) fn path_key(&mut self, index: &ast::Expr) -> Option<String> {
        match &index.kind {
            ast::ExprKind::Paren(inner) => self.path_key(inner),
            ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => Some(value.to_string()),
            _ => self.single_key(index),
        }
    }

    /// The path element of key `index` when it names a `const` local (`for (const k in r)`,
    /// `const name = …`): nothing can make it another key between a test and a read.
    pub(crate) fn key_prop(&mut self, index: &ast::Expr) -> Option<ast::Ident> {
        let mut inner = index;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if let ast::ExprKind::Lit(ast::Lit::Int {
            value,
            suffix: None,
        }) = &inner.kind
        {
            let (name, span) = (format!("{ELEMENT}{value}"), index.span);
            return Some(ast::Ident { name, span });
        }
        if !matches!(inner.kind, ast::ExprKind::Ident(_)) {
            return None;
        }
        let l = self.named_local(inner)?;
        if self.f.locals[l.0 as usize].mutable {
            return None;
        }
        Some(ast::Ident {
            name: format!("\0{}", l.0),
            span: index.span,
        })
    }

    /// After a call of `callee`: a method that moves the elements of its array drops what is known
    /// of the elements read by literal indexes.
    pub(crate) fn unnarrow_moved_elements(&mut self, callee: &ast::Expr) {
        if self.f.field_tokens.is_empty() {
            return;
        }
        if let ast::ExprKind::Member { object, prop, .. } = &callee.kind {
            if MOVES_ELEMENTS.contains(&prop.name.as_str()) {
                self.unnarrow_elements(object);
            }
        }
    }
}
