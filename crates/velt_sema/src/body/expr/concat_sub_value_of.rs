//! A class instance as the operand of a string `+` whose static class has no `valueOf()` while
//! subclasses of it declare one (#4494): `+` asks for the value's primitive with the hint
//! `"default"`, so JS calls the object's `valueOf()` before its `toString()`, and the object's
//! class decides which runs. `a + ""` of an `a: A` holding a `class V extends A { valueOf() {
//! return 42 } }` is `"42"`, while `String(a)` and `${a}` (hint `"string"`) call `toString()`
//! first.
//!
//! The operand becomes an `Intrinsic::ConcatToString`, which lowering writes as `ToString` does,
//! except that an object goes through its class's `String(x)` entry with the
//! hint `"default"` (`velt_vir` `hooks.rs`), which each class declaring or inheriting a
//! `valueOf()` (and each instantiation of a generic one) has. Where no subclass declares one,
//! the operand stays a plain `ToString`.

use crate::body::FnCx;
use crate::hir::{self, AdtKind, DefId, Intrinsic, TyId, TyKind};

impl FnCx<'_, '_> {
    /// [`Self::concat_value_of`] for a class (`h`'s type) without a `valueOf()` of its own or
    /// inherited, by the subclasses that declare one (module docs). `Err` gives `h` back when
    /// none does.
    pub(crate) fn concat_sub_value_of(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        // Also a class or `null` (`a: A | null`), whose `null` is written as `String(null)`.
        let class_ty = match self.cx.ty.kind(h.ty) {
            TyKind::Option(inner, _) => *inner,
            _ => h.ty,
        };
        let Some((c, _)) = self.cx.class_of(class_ty) else {
            return Err(h);
        };
        let candidates = self.value_of_classes();
        if candidates.is_empty() || self.primitive_hooks(c).is_some() {
            return Err(h);
        }
        let below = candidates.into_iter().any(|d| {
            d != c && self.cx.class_extends(d, c) && self.primitive_hooks(d) == Some(true)
        });
        if !below {
            return Err(h);
        }
        let (str_, span) = (self.cx.ty.str_, h.span);
        Ok(self.intrinsic(Intrinsic::ConcatToString, vec![h], str_, span))
    }

    /// The classes of the program that declare a `valueOf()` of their own, found again when
    /// definitions were added since (`Ctx::value_of_classes`).
    fn value_of_classes(&mut self) -> Vec<DefId> {
        let n = self.cx.info.len();
        if self.cx.value_of_classes.0 != n {
            let found: Vec<DefId> = (0..n as u32)
                .map(DefId)
                .filter(|&d| {
                    self.cx.adt(d).is_some_and(|a| {
                        a.kind == AdtKind::Class && a.methods.contains_key("valueOf")
                    })
                })
                .collect();
            self.cx.value_of_classes = (n, found);
        }
        self.cx.value_of_classes.1.clone()
    }

    /// Does class `d` (its own methods or inherited ones) convert to a primitive by a hook:
    /// `Some(true)` by a `valueOf()` callable without arguments that returns one, or that
    /// returns a type mentioning a type parameter (`valueOf(): T`, a primitive for some
    /// instantiations: lowering's entries decide per instantiation), `Some(false)` by another
    /// `valueOf()` or a `[Symbol.toPrimitive]`, `None` by neither.
    fn primitive_hooks(&mut self, d: DefId) -> Option<bool> {
        let n = self.cx.adt(d).map_or(0, |a| a.generics.len());
        let params: Vec<TyId> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        if self
            .callable_method(d, &params, "[Symbol.toPrimitive]")
            .is_some()
        {
            return Some(false);
        }
        match self.callable_method(d, &params, "valueOf")? {
            (ret, 0) => Some(self.primitive_ty(ret) || self.cx.has_type_params(ret)),
            _ => Some(false),
        }
    }
}
