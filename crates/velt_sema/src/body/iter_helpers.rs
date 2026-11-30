//! ES2025's iterator helpers on a `Map`'s or a `Set`'s iterator and on the `IteratorHelper` they
//! make (`it.map(f)`, `it.filter(f)`, `it.take(n)`, `it.reduce(f)`, …), and a join of such an
//! iterator with an array (`b ? m.keys() : []`). The helpers are functions of
//! std/lang/map/iterator_helpers.velt, which no program loads up front: a call of one demands the
//! module (`Ctx::demand_std`) and is a call of its function with the receiver first
//! (`it.map(f)` is `iterMap(it, f)`), so a program that calls none pays nothing for them. The
//! classes declare no such methods, so the call reaches here from `no_method`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::consume::Synth;
use super::FnCx;
use crate::ctx::Item;
use crate::hir::{self, TyId, TyKind};

/// The helpers' module.
const MODULE: &str = "std/lang/map/iterator_helpers";
/// `IteratorHelper`'s module (not in the prelude: the helpers' module imports it).
const CLASS_MODULE: &str = "std/lang/map/iterator_helper";
/// `IteratorHelper`, qualified.
const CLASS: &str = "std/lang/map/iterator_helper::IteratorHelper";

impl FnCx<'_, '_> {
    /// `recv.name(args…)` where `recv` is a std iterator and `name` one of its helpers: the call
    /// of the helper's function. `Err(recv)` when it is not one.
    pub(in crate::body) fn iterator_helper_call(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.is_iterator_value(recv.ty) {
            return Err(recv);
        }
        let f = match (prop.name.as_str(), args.len()) {
            ("map", _) => "iterMap",
            ("filter", _) => "iterFilter",
            ("flatMap", _) => "iterFlatMap",
            ("take", _) => "iterTake",
            ("drop", _) => "iterDrop",
            ("reduce", 1) => "iterReduceFirst",
            ("reduce", _) => "iterReduce",
            ("some", _) => "iterSome",
            ("every", _) => "iterEvery",
            ("find", _) => "iterFind",
            ("forEach", _) => "iterForEach",
            _ => return Err(recv),
        };
        // A helper that throws reads through the `E` form, whose callback throws what it does
        // (or nothing): `E | F` of two parameters does not reduce to `E` when `F` is `never`.
        let callback = !matches!(f, "iterTake" | "iterDrop");
        let f = match callback && !self.throws_nothing(recv.ty) {
            true => format!("{f}E"),
            false => f.to_string(),
        };
        Ok(self.std_helper_call(&f, recv, args, span))
    }

    /// The call `f(recv, rest…)` of the helpers' module's function `f`, the module demanded;
    /// `recv` is shared when it is a place, so the iterator stays usable after.
    pub(in crate::body) fn std_helper_call(
        &mut self,
        f: &str,
        recv: hir::Expr,
        rest: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        self.cx.demand_std(MODULE);
        let Some(Item::Def(d)) = self.cx.std_def(&format!("{MODULE}::{f}")) else {
            // A check that cannot load (the editor's without a load callback) leaves it
            // unchecked, as an unloaded hook's call is (`hook_call.rs`).
            if self.cx.loads.is_some() {
                let msg = format!("ICE: the iterator helper `{f}` ({MODULE}) is not loaded");
                self.cx.error(Diagnostic::error(msg, span));
            }
            self.check_args_loose(rest);
            return self.error_expr(span);
        };
        let syn = Synth::new(span, self.f.locals.len());
        let name = format!("<helper@{}>", self.f.locals.len());
        self.push_scope_until(span.hi);
        let mut lets = vec![];
        let recv = self.share_if_place(recv);
        self.hidden_local(syn.ident(&name), recv, false, &mut lets);
        let mut args = vec![syn.name(&name)];
        args.extend(rest.iter().cloned());
        let call = self.fn_call(d, f, &[], &args, None, span);
        self.pop_scope();
        self.with_lets(lets, call)
    }

    /// Is `t` the prelude's `MapIterator<T>`, `SetIterator<T>` or `IteratorHelper<T, E>`?
    pub(in crate::body) fn is_iterator_value(&self, t: TyId) -> bool {
        self.is_std_iterator(t) || self.is_iterator_helper(t)
    }

    /// Is `t` std's `IteratorHelper<T, E>` (none is, while its module is not loaded)?
    pub(in crate::body) fn is_iterator_helper(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Adt(d, _)
            if Some(*d) == self.cx.prelude_adt(CLASS))
    }

    /// `v instanceof IteratorHelper` of the dynamic `v` (a loop or a spread through `any`), the
    /// class's module demanded: `None` where it cannot be loaded (the editor's check), where no
    /// helper can exist either.
    pub(in crate::body) fn helper_test(&mut self, v: hir::Expr, span: Span) -> Option<hir::Expr> {
        // Without a load callback nothing is demanded (that would mark std as missed): no helper
        // exists unless its module was loaded already.
        if self.cx.loads.is_some() {
            self.cx.demand_std(CLASS_MODULE);
        }
        let class = self.cx.prelude_adt(CLASS)?;
        self.class_test(v, class, span)
    }

    /// `h`, a std iterator or an array of `elem`, as an `IteratorHelper<elem>` that reads it live
    /// (a join's arm): an `IteratorHelper` of `elem` that throws nothing as it is.
    pub(in crate::body) fn joined_helper(&mut self, h: hir::Expr, elem: TyId) -> hir::Expr {
        let span = h.span;
        if self.is_iterator_helper(h.ty) {
            if self.throws_nothing(h.ty) {
                return h;
            }
            return self.std_helper_call("joinIter", h, &[], span);
        }
        if self.is_std_iterator(h.ty) {
            // Open: a map's iterator has no `return()`, so a loop left early leaves it.
            return self.std_helper_call("joinOpen", h, &[], span);
        }
        let arr = self.cx.ty.array(elem);
        let h = self.coerce(h, arr);
        self.std_helper_call("joinArray", h, &[], span)
    }

    /// Does the std iterator `t`'s `next()` throw nothing (a map's or a set's iterator, an
    /// `IteratorHelper<T, never>`)?
    fn throws_nothing(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Adt(_, args) => args.get(1).is_none_or(|e| *e == self.cx.ty.never),
            _ => false,
        }
    }
}
