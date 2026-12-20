//! The order `Object.assign` copies a source's keys in (object_assign.rs, #5355): the order the
//! source lists them, as `Object.keys` does. An object of a struct or object type may list its
//! keys in an order of its own (a parsed object in the order of its text, a literal in the order
//! it writes them: `crate::key_order`, #1593), and that order shows in what the copies do: a
//! record target lists its new keys in the order they were added, an optional key that becomes
//! present goes last, a setter runs when its key is copied.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::consume::Synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The copies of the keys of the source bound to `sname` (of type `sty`), each `(key,
    /// statement)` in declaration order, added to `out`: in the order the source lists its keys
    /// when its type's objects may list them in another order (`for (const k of
    /// Object.keys(source)) if (k === "a") ... else if ...`), its symbol keys after them, as
    /// JavaScript copies them; one after another otherwise.
    pub(super) fn copy_in_order(
        &mut self,
        sname: &str,
        sty: TyId,
        copies: Vec<(String, ast::Stmt)>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let (strings, symbols): (Vec<_>, Vec<_>) = (copies.into_iter())
            .partition(|(k, _)| crate::property_order::symbol_key(k).is_none());
        if strings.len() < 2 || !self.lists_own_order(sty) {
            for (_, s) in strings.into_iter().chain(symbols) {
                self.stmt(&s, out);
            }
            return;
        }
        let syn = Synth::new(span, span.lo as usize);
        let source = self.expr(&syn.name(sname), None, Want::Borrow);
        let listed = self.object_keys(source, span);
        let keys = format!("{sname}:keys");
        self.named_temp(&keys, listed, out);
        let k = format!("{sname}:k");
        // `if (k === "a") copy a; else if (k === "b") copy b; ...`, the last key first.
        let mut chain: Option<Box<ast::Stmt>> = None;
        for (key, copy) in strings.into_iter().rev() {
            let name = syn.expr(ast::ExprKind::Lit(ast::Lit::Str(key)));
            let test = syn.binary(ast::BinaryOp::StrictEq, syn.name(&k), name);
            chain = Some(Box::new(syn.stmt(ast::StmtKind::If {
                cond: test,
                then: syn.block(vec![copy]),
                els: chain,
            })));
        }
        let body = chain.map(|c| vec![*c]).unwrap_or_default();
        let lp = syn.stmt(ast::StmtKind::ForOf {
            kind: ast::VarKind::Const,
            pattern: syn.ident_pat(&k),
            iter: syn.name(&keys),
            body: syn.block(body),
            is_await: false,
        });
        self.stmt(&lp, out);
        for (_, s) in symbols {
            self.stmt(&s, out);
        }
    }

    /// May objects of `t` list their keys in an order other than their type's declaration
    /// order? A struct or object type (`Intrinsic::KeysInOrder`); not a class, whose constructor
    /// adds every field in declaration order, nor a declared `struct`.
    fn lists_own_order(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => {
                (self.cx.adt(*d)).is_some_and(|a| a.kind != AdtKind::Class && !a.c_struct)
            }
            _ => false,
        }
    }
}
