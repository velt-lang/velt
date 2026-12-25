//! ES2025's iterator helpers on a `Map`'s or a `Set`'s iterator, a generator and the
//! `IteratorHelper` they make (`it.map(f)`, `it.filter(f)`, `it.take(n)`, `it.reduce(f)`, …), and a join of such an
//! iterator with an array (`b ? m.keys() : []`). The helpers are functions of
//! std/lang/map/iterator_helpers.velt (`iterator_helpers_throwing.velt`, `iterator_slices.velt`),
//! which no program loads up front: a call of one demands its module (`Ctx::demand_std`) and is a
//! call of its function with the receiver first (`it.map(f)` is `iterMap(it, f)`), so a program
//! that calls none pays nothing for them. The classes declare no such methods, so the call reaches
//! here from `no_method`.
//!
//! A loop or a spread through `any` tests for an `IteratorHelper` only where its class is loaded
//! (`helper_test`): a program that makes none cannot hold one. One that loads the class after such
//! a test was left out is checked again with the class up front (`StdLoads::refuse_served`), so
//! every test sees it.

use velt_common::std_hooks::{hook_index as ix, iter_hooks, Hook, HOOKS};
use velt_common::{std_hook, std_item, std_module, Diagnostic, Span};
use velt_syntax::ast;

use super::consume::Synth;
use super::FnCx;
use crate::hir::{self, TyId, TyKind};

/// The helpers for a source that throws nothing.
pub(crate) const MODULE: &str = std_module!(lang_map_iterator_helpers);
/// The helpers for a helper that throws (the `E` forms).
pub(crate) const THROWING: &str = std_module!(lang_map_iterator_helpers_throwing);
/// `take`, `drop` and the arms of a join.
pub(crate) const SLICES: &str = std_module!(lang_map_iterator_slices);
/// `IteratorHelper`'s module (not in the prelude: the helpers' modules import it).
pub(crate) const CLASS_MODULE: &str = std_module!(lang_map_iterator_helper);
/// `IteratorHelper`, qualified.
const CLASS: &str = std_item!(lang_map_iterator_helper, "IteratorHelper");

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
        let generator = self.is_generator_value(recv.ty);
        if !generator && !self.is_iterator_value(recv.ty) {
            return Err(recv);
        }
        // An `IteratorHelper`'s own method, which a generator has once it is wrapped (#6220). A
        // check by units loads nothing: it has all of std from the start.
        let has_std =
            self.cx.loads.is_some() || self.cx.std_def(std_hook!(open_generator)).is_some();
        if generator && prop.name == "toArray" && has_std {
            let helper = self.open_helper(recv);
            return Ok(self.method_call_at(helper, prop, &[], args, None, span, false));
        }
        // A helper that throws reads through the `E` form, whose callback throws what it does
        // (or nothing): `E | F` of two parameters does not reduce to `E` when `F` is `never`,
        // and `E` is not inferred from a helper's `never`.
        let throws = !self.throws_nothing(recv.ty);
        let Some(hook) = iter_hooks::helper(&prop.name, args.len(), throws) else {
            return Err(recv);
        };
        if prop.name == "flatMap" && self.flat_maps_strings(recv.ty, args) {
            // Reported; the callback is not checked again (without its parameters' types).
            return Ok(self.error_expr(span));
        }
        if self.cx.loads.is_none() && self.cx.std_def(std_hook!(iter_map)).is_none() {
            // A check that cannot load the helpers (`check_for_ide` without a load callback, as
            // `velt check --perf` runs it): the callbacks are checked with the parameter types
            // the helper gives them.
            self.unloaded_helper_args(hook.item, recv.ty, args);
            return Ok(self.error_expr(span));
        }
        // The helpers read a helper: a map's or a set's iterator is wrapped first.
        let recv = self.open_helper(recv);
        Ok(self.std_helper_call(hook, recv, args, span))
    }

    /// The std iterator `h` as a helper: a map's or a set's iterator wrapped (`joinOpen`,
    /// `joinOpenSet`: open, as it has no `return()`), a generator wrapped (`openGenerator`), a
    /// helper as it is.
    fn open_helper(&mut self, h: hir::Expr) -> hir::Expr {
        let span = h.span;
        if self.is_generator_value(h.ty) {
            return self.std_helper_call(&HOOKS[ix::open_generator], h, &[], span);
        }
        let set = matches!(self.cx.ty.kind(h.ty), TyKind::Adt(d, _)
            if Some(*d) == self.cx.prelude_adt("SetIterator"));
        match (self.is_std_iterator(h.ty), set) {
            (false, _) => h,
            (true, false) => self.std_helper_call(&HOOKS[ix::join_open], h, &[], span),
            (true, true) => self.std_helper_call(&HOOKS[ix::join_open_set], h, &[], span),
        }
    }

    /// The call `f(recv, rest…)` of the helper `hook` (its row of the hook table), its module
    /// demanded; `recv` is shared when it is a place, so the iterator stays usable after.
    pub(in crate::body) fn std_helper_call(
        &mut self,
        hook: &'static Hook,
        recv: hir::Expr,
        rest: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        let (f, module) = (hook.item, hook.module());
        let fresh = self.cx.prelude_adt(CLASS).is_none();
        self.cx.demand_std(&module);
        if let Some(l) = self
            .cx
            .loads
            .filter(|l| fresh && l.kept.had_helperless_walk())
        {
            // A loop or a spread through `any` was checked without testing for a helper, which
            // the program now makes: check it again with the class up front (module docs).
            l.kept.refuse_served(CLASS_MODULE);
        }
        // A check that cannot load (`check_for_ide` without a load callback): the callbacks were
        // checked by `unloaded_helper_args`; a join's arm is left unchecked, as an unloaded
        // hook's call is (`hook_call.rs`). A loaded check without it is an internal error.
        let Some(d) = self.cx.hook_fn(hook, span) else {
            if self.cx.loads.is_some() {
                self.check_args_loose(rest);
            }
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
        self.note_range_fault(&call);
        self.pop_scope();
        self.with_lets(lets, call)
    }

    /// The arguments of helper `f` (`iterMap`, …) on a `recv` iterator checked as the helper takes
    /// them, where its module cannot be loaded: a callback as a function of the value (and the
    /// accumulator, for `reduce`) and its `number` position, a count as a `number`.
    fn unloaded_helper_args(&mut self, f: &str, recv: TyId, args: &[ast::Expr]) {
        let (f64_, error) = (self.cx.ty.f64, self.cx.ty.error);
        let elem = self.std_iterator_elem(recv);
        let callback = |s: &mut Self, params: Vec<TyId>| {
            s.cx.ty.intern(TyKind::FnPtr {
                params,
                ret: error,
                throws: error,
                rest: false,
            })
        };
        let base = f.trim_end_matches('E');
        match (base, args) {
            ("iterTake" | "iterDrop", [n, ..]) => {
                self.expr(n, Some(f64_), super::Want::Move);
            }
            ("iterReduce", [cb, init, ..]) => {
                let init = self.expr(init, None, super::Want::Move);
                let fty = callback(self, vec![init.ty, elem, f64_]);
                self.expr(cb, Some(fty), super::Want::Move);
            }
            ("iterReduceFirst", [cb, ..]) => {
                let fty = callback(self, vec![elem, elem, f64_]);
                self.expr(cb, Some(fty), super::Want::Move);
            }
            (_, [cb, ..]) => {
                let fty = callback(self, vec![elem, f64_]);
                self.expr(cb, Some(fty), super::Want::Move);
            }
            _ => {}
        }
        if let Some(extra) = args.get(if base == "iterReduce" { 2 } else { 1 }..) {
            self.check_args_loose(extra);
        }
    }

    /// Is `t` a `Generator<T, E, N>`, which has the helpers too (#6220)?
    fn is_generator_value(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Adt(d, _) if Some(*d) == self.cx.generator_class())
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

    /// `v instanceof IteratorHelper` of the dynamic `v` (a loop or a spread through `any`):
    /// `None` while the class is not loaded, where no helper can exist; the check is done again
    /// if the program loads it later (module docs).
    pub(in crate::body) fn helper_test(&mut self, v: hir::Expr, span: Span) -> Option<hir::Expr> {
        let Some(class) = self.cx.prelude_adt(CLASS) else {
            if let Some(l) = self.cx.loads {
                l.kept.note_helperless_walk();
            }
            return None;
        };
        self.class_test(v, class, span)
    }

    /// Does `flatMap`'s callback (`args[0]`) return a string? Node's `flatMap` refuses one with a
    /// `TypeError` (it iterates objects only), where Velt's `Iterable<U>` would take its
    /// characters: a compile error instead, reported here.
    fn flat_maps_strings(&mut self, recv: TyId, args: &[ast::Expr]) -> bool {
        let Some(cb) = args.first() else {
            return false;
        };
        let (elem, i64_, error) = (
            self.std_iterator_elem(recv),
            self.cx.ty.i64,
            self.cx.ty.error,
        );
        let expected = self.cx.ty.intern(TyKind::FnPtr {
            params: vec![elem, i64_],
            ret: error,
            throws: error,
            rest: false,
        });
        let ret = self.trial_with(|lw| {
            let h = lw.expr(cb, Some(expected), super::Want::Move);
            match lw.cx.ty.kind(h.ty) {
                TyKind::Closure(d) => lw.cx.fn_info(*d).ret,
                TyKind::FnPtr { ret, .. } => *ret,
                _ => lw.cx.ty.error,
            }
        });
        let Some(ret) = ret else {
            return false;
        };
        if self.cx.widened(ret) != self.cx.ty.str_ {
            return false;
        }
        self.cx.error(
            Diagnostic::error(
                "`flatMap`'s callback returns a string, which JavaScript's `flatMap` refuses (`TypeError: Iterator.prototype.flatMap called on non-object`)",
                cb.span,
            )
            .with_note("return an array (`[s]`, or `[...s]` for its characters)"),
        );
        true
    }

    /// `h`, a std iterator or an array of `elem`, as an `IteratorHelper<elem>` that reads it live
    /// (a join's arm): an `IteratorHelper` of `elem` that throws nothing as it is.
    pub(in crate::body) fn joined_helper(&mut self, h: hir::Expr, elem: TyId) -> hir::Expr {
        let span = h.span;
        if self.is_iterator_helper(h.ty) {
            if self.throws_nothing(h.ty) {
                return h;
            }
            return self.std_helper_call(&HOOKS[ix::join_iter], h, &[], span);
        }
        if self.is_std_iterator(h.ty) {
            // Open: a map's iterator has no `return()`, so a loop left early leaves it.
            return self.open_helper(h);
        }
        let arr = self.cx.ty.array(elem);
        let h = self.coerce(h, arr);
        self.std_helper_call(&HOOKS[ix::join_array], h, &[], span)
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
