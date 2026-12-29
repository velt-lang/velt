//! The order `Object.assign` copies a source's keys in (object_assign.rs, #5355): the order the
//! source lists them, as `Object.keys` does. An object of a struct or object type may list its
//! keys in an order of its own (a parsed object in the order of its text, a literal in the order
//! it writes them: `crate::key_order`, #1593), and that order shows in what the copies do: a
//! record target lists its new keys in the order they were added, an optional key that becomes
//! present goes last, a setter runs when its key is copied.
//!
//! JavaScript lists keys that are array indices first, in ascending order, then the other
//! string keys in the order they were added, then the symbol keys. The string keys are copied
//! in the order of the source's key order word (`Intrinsic::KeyOrderWord`, as a generated
//! `JSON.stringify` writes them): no list is built. A type of more fields than a word holds
//! copies them in the order of `Object.keys(source)`.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::consume::Synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, TyId, TyKind};
use crate::property_order::{array_index, symbol_key};

impl FnCx<'_, '_> {
    /// The copies of the keys of the source bound to `sname` (of type `sty`) into a target of
    /// type `tty` (`record`: a `Record`), each `(key, statement)` in declaration order, added to
    /// `out`: in the order the source lists its keys when its type's objects may list them in
    /// another order and the target shows the order (`order_shows`); one after another
    /// otherwise.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn copy_in_order(
        &mut self,
        sname: &str,
        sty: TyId,
        tty: TyId,
        record: bool,
        copies: Vec<(String, ast::Stmt)>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let plain = |k: &str| symbol_key(k).is_none() && array_index(k).is_none();
        let keys: Vec<String> = (copies.iter())
            .filter(|(k, _)| plain(k))
            .map(|(k, _)| k.clone())
            .collect();
        let fields = (self.own_order_fields(sty))
            .filter(|_| keys.len() > 1 && (record || self.order_shows(tty, &keys)));
        let Some(fields) = fields else {
            for (_, s) in copies {
                self.stmt(&s, out);
            }
            return;
        };
        let (symbols, rest): (Vec<_>, Vec<_>) = copies
            .into_iter()
            .partition(|(k, _)| symbol_key(k).is_some());
        let (mut index, strings): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|(k, _)| array_index(k).is_some());
        index.sort_by_key(|(k, _)| array_index(k));
        for (_, s) in index {
            self.stmt(&s, out);
        }
        let syn = Synth::new(span, span.lo as usize);
        if fields.len() <= crate::key_order::MAX_PER_OBJECT_KEYS {
            self.copy_by_word(&syn, sname, &fields, strings, out);
        } else {
            self.copy_by_keys(&syn, sname, strings, span, out);
        }
        for (_, s) in symbols {
            self.stmt(&s, out);
        }
    }

    /// `copies` (string keys) in the order of the source's key order word, each field index a
    /// nibble after the count (velt_vir `key_order_word.rs`): `let rest = order >> 4; let n =
    /// order & 15; while (n > 0) { const at = rest & 15; rest = rest >> 4; n = n - 1; if (at ==
    /// 0) copy ... else if ... }`. A field the copies don't name (one the target leaves out, an
    /// array index) is skipped.
    fn copy_by_word(
        &mut self,
        syn: &Synth,
        sname: &str,
        fields: &[String],
        copies: Vec<(String, ast::Stmt)>,
        out: &mut Vec<hir::Stmt>,
    ) {
        let span = syn.at;
        let source = self.expr(&syn.name(sname), None, Want::Borrow);
        let u64_ = self.cx.ty.u64;
        let word = self.intrinsic(hir::Intrinsic::KeyOrderWord, vec![source], u64_, span);
        let order = format!("{sname}:order");
        self.named_temp(&order, word, out);
        let (rest, n, at) = (
            format!("{sname}:rest"),
            format!("{sname}:n"),
            format!("{sname}:at"),
        );
        let int = |v: usize| syn.int(v);
        let var = |kind, name: &str, init: ast::Expr| {
            syn.stmt(ast::StmtKind::Var(Box::new(ast::VarDecl {
                kind,
                pattern: syn.ident_pat(name),
                ty: Some(Box::new(syn.named_type("u64"))),
                init: Some(init),
                span,
                c_const: false,
                c_global: None,
            })))
        };
        let set = |name: &str, value: ast::Expr| {
            syn.expr_stmt(syn.expr(ast::ExprKind::Assign {
                op: None,
                target: Box::new(syn.name(name)),
                value: Box::new(value),
            }))
        };
        let shr = |e: ast::Expr| syn.binary(ast::BinaryOp::Shr, e, int(4));
        let low = |e: ast::Expr| syn.binary(ast::BinaryOp::BitAnd, e, int(15));
        let mut chain: Option<Box<ast::Stmt>> = None;
        for (key, copy) in copies.into_iter().rev() {
            let Some(i) = fields.iter().position(|f| *f == key) else {
                continue;
            };
            let test = syn.binary(ast::BinaryOp::Eq, syn.name(&at), int(i));
            chain = Some(Box::new(syn.stmt(ast::StmtKind::If {
                cond: Box::new(test),
                then: syn.block(vec![copy]),
                els: chain,
            })));
        }
        let mut body = vec![
            var(ast::VarKind::Const, &at, low(syn.name(&rest))),
            set(&rest, shr(syn.name(&rest))),
            set(&n, syn.binary(ast::BinaryOp::Sub, syn.name(&n), int(1))),
        ];
        body.extend(chain.map(|c| *c));
        let stmts = [
            var(ast::VarKind::Let, &rest, shr(syn.name(&order))),
            var(ast::VarKind::Let, &n, low(syn.name(&order))),
            syn.stmt(ast::StmtKind::While {
                cond: Box::new(syn.binary(ast::BinaryOp::Gt, syn.name(&n), int(0))),
                body: syn.block(body),
            }),
        ];
        for s in stmts {
            self.stmt(&s, out);
        }
    }

    /// `copies` (string keys) in the order of `Object.keys(source)`: `for (const k of keys) if
    /// (k === "a") copy a; else if ...`.
    fn copy_by_keys(
        &mut self,
        syn: &Synth,
        sname: &str,
        copies: Vec<(String, ast::Stmt)>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let source = self.expr(&syn.name(sname), None, Want::Borrow);
        let listed = self.object_keys(source, span);
        let keys = format!("{sname}:keys");
        self.named_temp(&keys, listed, out);
        let k = format!("{sname}:k");
        let mut chain: Option<Box<ast::Stmt>> = None;
        for (key, copy) in copies.into_iter().rev() {
            let name = syn.expr(ast::ExprKind::Lit(ast::Lit::Str(key)));
            let test = syn.binary(ast::BinaryOp::StrictEq, syn.name(&k), name);
            chain = Some(Box::new(syn.stmt(ast::StmtKind::If {
                cond: Box::new(test),
                then: syn.block(vec![copy]),
                els: chain,
            })));
        }
        let lp = syn.stmt(ast::StmtKind::ForOf {
            kind: ast::VarKind::Const,
            pattern: Box::new(syn.ident_pat(&k)),
            iter: Box::new(syn.name(&keys)),
            body: syn.block(chain.map(|c| vec![*c]).unwrap_or_default()),
            is_await: false,
        });
        self.stmt(&lp, out);
    }

    /// Does the order the `keys` are copied into an object or class target of type `t` show? A
    /// required field written keeps its place among its object's keys, so only through a setter
    /// (which runs when its key is copied) or two optional fields that may become present (each
    /// goes last as it does).
    fn order_shows(&mut self, t: TyId, keys: &[String]) -> bool {
        if keys.iter().any(|k| self.has_setter(t, k)) {
            return true;
        }
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return false;
        };
        let Some(a) = self.cx.adt(*d) else {
            return false;
        };
        let optional = (a.fields.iter())
            .filter(|f| f.optional && keys.contains(&f.name))
            .count();
        optional > 1
    }

    /// The field names of `t`, in declaration order, when its objects may list their keys in
    /// an order other than that: a struct or object type (`Intrinsic::KeysInOrder`); not a
    /// class, whose constructor adds every field in declaration order, nor a declared `struct`.
    fn own_order_fields(&self, t: TyId) -> Option<Vec<String>> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return None;
        };
        let a = self.cx.adt(*d)?;
        (a.kind != AdtKind::Class && !a.c_struct)
            .then(|| a.fields.iter().map(|f| f.name.clone()).collect())
    }
}
