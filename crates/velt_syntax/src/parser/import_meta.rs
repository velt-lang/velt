//! `import.meta` and `import(...)` in expressions. `import.meta` reads the module constant
//! `ast::IMPORT_META`, which the parser adds to a module that mentions it (the driver fills in its
//! fields). A dynamic `import(...)` is reported: every module is loaded while compiling.

use super::{Fail, PResult, Parser};
use crate::ast::*;
use crate::ast_names::{
    COMPLETION_PROMISE, NATIVE_COMPLETE_FN, NATIVE_COMPLETE_MODULE, NATIVE_THREADS_FN,
};
use crate::lexer::Tok;
use velt_common::Span;

impl<'a> Parser<'a> {
    /// At `import .`: `import.meta`, as the name [`IMPORT_META`].
    pub(super) fn parse_import_meta(&mut self) -> PResult<ExprKind> {
        let lo = self.cur_lo();
        self.bump(); // import
        self.bump(); // .
        if !self.at_word("meta") {
            self.error_expected("`meta` (`import.meta`)");
            return Err(Fail);
        }
        self.bump();
        let span = self.span_from(lo);
        self.import_meta.get_or_insert(span);
        Ok(ExprKind::Ident(Ident {
            name: IMPORT_META.into(),
            span,
        }))
    }

    /// At `import (`: reports the dynamic import.
    pub(super) fn dynamic_import(&mut self) {
        let lo = self.cur_lo();
        self.bump(); // import
        let constant = matches!(self.nth(1), Tok::Str(_)) && self.nth(2) == Tok::RParen;
        // The arguments, skipped: `(` up to its matching `)`.
        let mut depth = 0u32;
        loop {
            match self.peek() {
                Tok::LParen => depth += 1,
                Tok::RParen => depth -= 1,
                Tok::Eof => break,
                _ => {}
            }
            self.bump();
            if depth == 0 {
                break;
            }
        }
        let span = Span::new(self.file, lo, self.prev_hi);
        let note = match constant {
            true => "Velt loads every module while compiling: import it with a static `import` at the top of the module (`import * as m from \"…\"`)",
            false => "Velt loads every module while compiling, so a module named only at run time cannot be loaded",
        };
        if self.speculating == 0 {
            self.diags.push(
                velt_common::Diagnostic::error("dynamic `import()` is not supported", span)
                    .with_note(note),
            );
        }
    }

    /// The module constant `import.meta` stands for (first mentioned at `span`): `const
    /// import.meta: __ImportMeta = new __ImportMeta("", "", false, "");` (see [`IMPORT_META`]).
    pub(super) fn import_meta_item(&mut self, span: Span) -> Item {
        let ident = |name: &str| Ident {
            name: name.into(),
            span,
        };
        let class = TypeExpr {
            kind: TypeExprKind::Named {
                path: vec![ident(IMPORT_META_CLASS)],
                args: vec![],
            },
            span,
        };
        let string = |p: &mut Self| p.mk_expr(ExprKind::Lit(Lit::Str(String::new())), span);
        let args = vec![
            string(self),
            string(self),
            self.mk_expr(ExprKind::Lit(Lit::Bool(false)), span),
            string(self),
        ];
        let init = self.mk_expr(
            ExprKind::New {
                class: Box::new(class.clone()),
                args,
            },
            span,
        );
        let pattern = self.mk_pat(PatternKind::Ident(ident(IMPORT_META)), span);
        Item {
            kind: ItemKind::Var(VarDecl {
                kind: VarKind::Const,
                pattern,
                ty: Some(Box::new(class)),
                init: Some(init),
                span,
                c_const: false,
                c_global: None,
            }),
            exported: false,
            span,
        }
    }

    /// `import { ImportMeta as __ImportMeta } from "velt/lang/import_meta"`, the class of
    /// `import.meta`. Its span is empty, at the start of the file: it is not in the source
    /// (`crate::is_synthesized_import`).
    pub(super) fn import_meta_import(&self) -> Item {
        self.hidden_import("ImportMeta", IMPORT_META_CLASS, IMPORT_META_MODULE)
    }

    /// `import { SuppressedError as __SuppressedError } from "velt/lang/suppressed_error"`, the
    /// class the cleanup of a `using` declaration throws when the block it leaves threw too
    /// (velt_sema `body/using.rs`). As [`Self::import_meta_import`], not in the source; the
    /// loader leaves it out of a std module, whose hooks don't throw.
    pub(super) fn suppressed_error_import(&self) -> Item {
        self.hidden_import(
            "SuppressedError",
            SUPPRESSED_ERROR_CLASS,
            SUPPRESSED_ERROR_MODULE,
        )
    }

    /// `import { nativeCall as __nativeCall } from "velt/ffi/native_call"`, the function an async
    /// C function's calls go through (velt_sema `collect/c_async.rs`), and `nativeThreads as
    /// __nativeThreads`, the size of the library's pool they pass it. As
    /// [`Self::import_meta_import`], not in the source.
    pub(super) fn native_call_imports(&self) -> [Item; 2] {
        [
            self.hidden_import("nativeCall", NATIVE_CALL_FN, NATIVE_CALL_MODULE),
            self.hidden_import("nativeThreads", NATIVE_THREADS_FN, NATIVE_CALL_MODULE),
        ]
    }

    /// `import { nativeComplete as __nativeComplete } from "velt/ffi/native_complete"` and the
    /// type its calls return (`CompletionPromise as __CompletionPromise`), for an async C function
    /// with a `Completion<R>` (velt_sema `collect/c_async.rs`). As [`Self::native_call_imports`].
    pub(super) fn native_complete_imports(&self) -> [Item; 2] {
        let mut promise = self.hidden_import(
            "CompletionPromise",
            COMPLETION_PROMISE,
            NATIVE_COMPLETE_MODULE,
        );
        if let ItemKind::Import(i) = &mut promise.kind {
            i.names[0].type_only = true;
        }
        [
            self.hidden_import("nativeComplete", NATIVE_COMPLETE_FN, NATIVE_COMPLETE_MODULE),
            promise,
        ]
    }

    /// `import { holdLease as __holdLease } from "velt/ffi/held_lease"`, a function an async C
    /// function's arguments of a type are held by for the call (`crate::CALL_HOLDS`, velt_sema
    /// `collect/c_async.rs`). As [`Self::native_call_imports`].
    pub(super) fn call_hold_import(&self, hold: &crate::CallHold) -> Item {
        self.hidden_import(hold.name, hold.local, hold.module)
    }

    /// `import { type HeldPtr as __HeldPtr } from "velt/ffi/held_ptr"`, the type of the pointer
    /// parameters of an async C function's wrapper that takes handles (#4977, velt_sema
    /// `collect/c_async.rs`). As [`Self::native_call_import`].
    pub(super) fn held_ptr_import(&self) -> Item {
        let mut held = self.hidden_import("HeldPtr", crate::HELD_PTR_CLASS, crate::HELD_PTR_MODULE);
        if let ItemKind::Import(i) = &mut held.kind {
            i.names[0].type_only = true;
        }
        held
    }

    /// `import { name as alias } from "from"`, with an empty span at the start of the file.
    fn hidden_import(&self, name: &str, alias: &str, from: &str) -> Item {
        let span = Span::new(self.file, 0, 0);
        let import = Import {
            names: vec![ImportName {
                name: Ident {
                    name: name.into(),
                    span,
                },
                alias: Some(Ident {
                    name: alias.into(),
                    span,
                }),
                type_only: false,
            }],
            from: from.into(),
            from_span: span,
            namespace: None,
            all: false,
            default_import: false,
            type_only: false,
        };
        Item {
            kind: ItemKind::Import(import),
            exported: false,
            span,
        }
    }
}
