//! Which programs read JSON with comments or trailing commas in it (`JsonParseOptions`). Only there does a
//! reader's own wording of a fault show, with the character it stopped at (std/encoding/json/reader_steps.velt
//! `readerDetail`): text that is no JSON for Node either has Node's message. So each use of a function that takes
//! the options notes it for std (`stdUsed("jsonComments")`), but a call that gives none or whose options
//! plainly are others.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H};

const JSON_COMMENTS: &str = "jsonComments";

impl FnCx<'_, '_> {
    /// `h`, a use of the static method `name` of class `d`, with the note where its options may allow
    /// either: `args` of a call, `None` for the method as a value.
    pub(in crate::body::expr) fn noting_json_options(
        &mut self,
        h: hir::Expr,
        (d, name): (DefId, &str),
        args: Option<&[ast::Expr]>,
    ) -> hir::Expr {
        let plain = match args {
            // (What a spread holds isn't seen here; `JSON.parse.apply(JSON, list)` is one.)
            Some([text]) => !matches!(text.kind, ast::ExprKind::Spread(_)),
            Some([_, options]) => plainly_neither(options),
            _ => false,
        };
        // (Std hands on what it is given.)
        if plain || !matches!(name, "parse" | "parseValue") || self.cx.scopes[self.module].is_std {
            return h;
        }
        let class = self.cx.adt(d).map(|a| a.name.as_str());
        if !matches!(class, Some("JSON" | "JsonValue")) || !self.cx.declared_in_std(d) {
            return h;
        }
        let (ty, span): (_, Span) = (h.ty, h.span);
        let name = self.str_lit(JSON_COMMENTS, span);
        let unit = self.cx.ty.unit;
        let note = self.intrinsic(hir::Intrinsic::NoteStdUse, vec![name], unit, span);
        let note = hir::Stmt {
            kind: hir::StmtKind::Expr(note),
            span,
        };
        let block = super::super::accessor_rmw::block(vec![note], Some(h), span);
        self.mk(H::Block(block), ty, span)
    }
}

/// Do the options `e` say neither, as they are written? So do `null`, a reviver, and a literal without these
/// names.
fn plainly_neither(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(e) => plainly_neither(e),
        ast::ExprKind::Lit(ast::Lit::Null) | ast::ExprKind::Arrow { .. } => true,
        ast::ExprKind::Object(props) => props.iter().all(|p| match p {
            ast::ObjectProp::KeyValue(key, _) | ast::ObjectProp::Shorthand(key) => {
                matches!(key.name.as_str(), "unknownKeys" | "maxDepth")
            }
            ast::ObjectProp::Spread(_) | ast::ObjectProp::Method(_) => false,
        }),
        _ => false,
    }
}
