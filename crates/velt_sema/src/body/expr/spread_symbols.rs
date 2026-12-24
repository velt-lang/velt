//! The symbol keys of `{ ...o }` with an `any` `o`, in a program that loads `Proxy` (without it, no
//! `any` is written or tested with a symbol). The hook `spreadAnyProxy` copies those of a record
//! and of a proxy, which hold them as keys. Any other object keeps such a property as a member
//! named by the symbol constant (`crate::symbols`), and its member's name doesn't give the symbol
//! back at run time: each constant the program's own object types, classes and literals have as a
//! key is asked for (`Intrinsic::AnySymbolField`), and copied by a call of `spreadAnySym` where the
//! object's type has such a field. An object converted from a record has the record's
//! (`spreadAnySource`).

use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use crate::body::{FnCx, LocalKind};
use crate::ctx::{Ctx, Item};
use crate::hir::{self, DefId, ExprKind as H, StmtKind as S, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The computed keys (`[KEY]`) of the members a module declares.
#[derive(Default)]
struct Keys<'a>(Vec<&'a ast::Ident>);

impl<'a> Keys<'a> {
    fn add(&mut self, k: &'a ast::Ident) {
        if crate::symbols::is_computed_key(k) {
            self.0.push(k);
        }
    }
}

impl<'a> Visit<'a> for Keys<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            ast::ItemKind::Struct(t) | ast::ItemKind::Class(t) => {
                let own = t.fields.iter().filter(|f| !f.is_static);
                own.for_each(|f| self.add(&f.name));
            }
            ast::ItemKind::Interface(i) => i.fields.iter().for_each(|f| self.add(&f.name)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if let ast::ExprKind::Object(props) = &e.kind {
            for p in props {
                if let ast::ObjectProp::KeyValue(k, _) = p {
                    self.add(k);
                }
            }
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        if let ast::TypeExprKind::Object(fields) | ast::TypeExprKind::IndexSig { fields, .. } =
            &t.kind
        {
            fields.iter().for_each(|f| self.add(&f.name));
        }
    }
}

impl Ctx<'_> {
    /// The symbol constants that name a member some type or literal of the program's own modules
    /// has, each with that name, in the order they are declared.
    pub(crate) fn symbol_members(&mut self) -> Rc<Vec<(String, DefId)>> {
        if let Some(known) = &self.symbol_members {
            return known.clone();
        }
        let mut seen = FxHashSet::default();
        let mut out: Vec<(String, DefId)> = vec![];
        for i in 0..self.modules.len() {
            if self.modules[i].is_std {
                continue;
            }
            let mut keys = Keys::default();
            visit::walk_module(&self.modules[i].ast, &mut keys);
            for k in keys.0 {
                let inner = &k.name[1..k.name.len() - 1];
                let Some(Item::Def(d)) = self.lookup_item(i, inner) else {
                    continue;
                };
                let Some(sym) = self.known_symbol(d) else {
                    continue;
                };
                let name = self.key_name(sym);
                if seen.insert(name.clone()) {
                    out.push((name, d));
                }
            }
        }
        out.sort_by_key(|(_, d)| *d);
        let out = Rc::new(out);
        self.symbol_members = Some(out.clone());
        out
    }
}

impl FnCx<'_, '_> {
    /// `{ ...e }` of an `any` `e` into the record in temporary `t` (of type `rty`), in a program that
    /// loads `Proxy` (module docs): `e` in a temporary, the hook, then the symbols that name
    /// members of it. False in another program, with nothing done.
    pub(super) fn spread_any_with_symbols(
        &mut self,
        (t, rty): (hir::LocalId, hir::TyId),
        e: &ast::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> bool {
        if !self.uses_proxy() {
            return false;
        }
        let symbols = self.cx.symbol_members();
        let Some(any) = self.any_ty() else {
            return false;
        };
        // Into a record of `any` values only (another is reported: `spread_any`).
        if !matches!(self.cx.ty.kind(rty), TyKind::Adt(_, args) if args.get(1) == Some(&any)) {
            return false;
        }
        let span = e.span;
        let v = self.expr(e, Some(any), crate::body::Want::Move);
        let v = self.coerce(v, any);
        let o = self.new_local("<spread>", any, false, span, LocalKind::Temp);
        stmts.push(hir::Stmt {
            kind: S::Let {
                local: o,
                init: Some(v),
            },
            span,
        });
        let unit = self.cx.ty.unit;
        let r = self.mk(H::Local(t, UseMode::Borrow), rty, span);
        let from = self.mk(H::Local(o, UseMode::Borrow), any, span);
        let call = hooks::spread_any_proxy(ty::Record::of(r), ty::Any::of(from));
        stmts.push(hir::Stmt {
            kind: S::Expr(call.emit(self, unit, span)),
            span,
        });
        let symbol = self.cx.ty.intern(TyKind::Symbol);
        let r = self.mk(H::Local(t, UseMode::Borrow), rty, span);
        let from = self.mk(H::Local(o, UseMode::Borrow), any, span);
        let call = hooks::spread_any_source(ty::Record::of(r), ty::Any::of(from));
        let mut asked = vec![hir::Stmt {
            kind: S::Expr(call.emit(self, unit, span)),
            span,
        }];
        for (name, key) in symbols.iter() {
            let r = self.mk(H::Local(t, UseMode::Borrow), rty, span);
            let from = self.mk(H::Local(o, UseMode::Borrow), any, span);
            let named = self.mk(H::Lit(hir::Lit::Str(name.clone())), self.cx.ty.str_, span);
            let key = self.mk(H::Global(*key), symbol, span);
            let call = hooks::spread_any_sym(
                ty::Record::of(r),
                ty::Any::of(from),
                ty::Str::of(named),
                ty::Symbol::of(key),
            );
            let call = hir::Stmt {
                kind: S::Expr(call.emit(self, unit, span)),
                span,
            };
            asked.push(self.if_symbol_field((o, any), name, vec![call], span));
        }
        stmts.push(self.if_symbol_field((o, any), "", asked, span));
        self.note_dyn_members();
        true
    }

    /// `then`, where the object in temporary `o` may have a field named by the symbol key name
    /// `name`, or by any symbol for `""` (`Intrinsic::AnySymbolField`).
    fn if_symbol_field(
        &mut self,
        (o, any): (hir::LocalId, hir::TyId),
        name: &str,
        then: Vec<hir::Stmt>,
        span: Span,
    ) -> hir::Stmt {
        let from = self.mk(H::Local(o, UseMode::Borrow), any, span);
        let name = self.mk(H::Lit(hir::Lit::Str(name.into())), self.cx.ty.str_, span);
        let field = H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::AnySymbolField),
            args: vec![from, name],
        };
        hir::Stmt {
            kind: S::If {
                cond: self.mk(field, self.cx.ty.bool_, span),
                then: hir::Block {
                    stmts: then,
                    value: None,
                    span,
                },
                els: None,
            },
            span,
        }
    }
}
