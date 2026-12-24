//! An object whose functions take a type argument seen as one whose functions take `never` there
//! (velt_sema `iface_adapt_never.rs`: `Arms<string, R>` as an `Arms<never, R>`), an `Upcast`: the
//! same object, as no function can be called through the target.
//!
//! An `any` holding the object as the target (or one of its functions) can call them, by a function
//! type that says they take `never`. So a call through an `any` asks the function's code whether it
//! does ([`FnLower::never_code_stop`]), and stops with a `TypeError` where it takes a value.

use velt_sema::hir::{AdtKind, Def, TyId, TyKind};

use super::glue::Glue;
use super::operand::proj;
use super::FnLower;
use crate::vir::{self, Callee, Const, Operand, Place, Proj, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Is the `Upcast` of a `from` to a `to` one of these: two object types of the same fields, but
    /// for functions that take `never` in `to`? Told by the fields: an instance of a generic type
    /// and an object type written with its fields are one type here, of either's definition.
    fn seen_at_never(&mut self, from: TyId, to: TyId) -> bool {
        let (TyKind::Adt(a, _), TyKind::Adt(b, _)) = (self.cx.kind(from), self.cx.kind(to)) else {
            return false;
        };
        let object = |d| matches!(self.cx.hir.def(d), Def::Adt(x) if x.kind != AdtKind::Class);
        if from == to || !object(a) || !object(b) {
            return false;
        }
        let names = |d| self.cx.adt_def(d).fields.iter().map(|f| &f.name);
        if !names(a).eq(names(b)) {
            return false;
        }
        let (xs, ys) = (self.cx.adt_field_tys(from), self.cx.adt_field_tys(to));
        let differ: Vec<(TyId, TyId)> = (xs.into_iter().zip(ys))
            .map(|(x, y)| (self.cx.canon(x), self.cx.canon(y)))
            .filter(|(x, y)| x != y)
            .collect();
        !differ.is_empty() && differ.into_iter().all(|(x, y)| self.as_taking_never(x, y))
    }

    /// Is `y` a function type (or an optional one) as `x` is, that takes `never` where they differ?
    fn as_taking_never(&self, x: TyId, y: TyId) -> bool {
        match (self.cx.kind(x), self.cx.kind(y)) {
            (TyKind::Option(x, _), TyKind::Option(y, _)) => self.as_taking_never(x, y),
            (TyKind::FnPtr { params: p, .. }, TyKind::FnPtr { params: q, .. }) => {
                p.len() == q.len()
                    && (p.iter().zip(&q)).all(|(a, b)| a == b || self.cx.is_never(*b))
            }
            _ => false,
        }
    }

    /// Is the `Upcast` of a `from` to a `to` one of these that is built as a new value from the
    /// same fields? As with a function with properties ([`FnLower::callable_copy`]), the two types
    /// are counted boxes once the program has been lowered with it, and then the value is the same
    /// box ([`Self::never_layout_stop`]).
    pub(super) fn never_copy(&mut self, from: TyId, to: TyId) -> bool {
        if !self.seen_at_never(from, to) {
            return false;
        }
        for t in [from, to] {
            self.cx.note_share(t);
            self.cx.note_identity(t);
        }
        !(self.cx.boxed(from) && self.cx.boxed(to))
    }

    /// At the `Upcast` of a `from` to a `to`, one of these, that keeps the box: stops with a
    /// `TypeError` where the two are laid out otherwise, as when the program adds keys through an
    /// `any` to objects of one of them only.
    pub(super) fn never_layout_stop(&mut self, from: TyId, to: TyId) {
        if self.dead() || !self.seen_at_never(from, to) {
            return;
        }
        let at = |cx: &mut super::Cx, t| {
            let a = cx.value_agg(t);
            let l = &cx.aggs[a.0 as usize];
            (l.size, l.fields.iter().map(|f| f.1).collect::<Vec<u32>>())
        };
        if at(self.cx, from) == at(self.cx, to) {
            return;
        }
        let name = self.any_target_name(from);
        self.panic_msg(&format!(
            "TypeError: a {name} can't be given to a method made at `never` in a program that adds keys to one through an `any`: not supported yet (#6287)"
        ));
        self.terminate(Terminator::Unreachable);
        let next = self.new_block();
        self.switch_to(next);
    }

    /// Before the function at `fp`, held in an `any` as an `fty` of the parameters `params`, is
    /// called through it: stops with a `TypeError` where the type says it takes `never` and the
    /// function takes a value, since the call has none to pass (module docs).
    pub(super) fn never_code_stop(&mut self, fp: &Place, fty: TyId, params: &[TyId]) {
        if !params.iter().any(|p| self.cx.is_never(*p)) {
            return;
        }
        let f = self.cx.fn_table_of(Glue::FnTakesValue, fty);
        let code = Operand::Copy(proj(fp, Proj::Field(0)));
        let takes = Place::local(self.temp(Ty::Bool));
        self.call(Callee::Func(f), vec![code], Some(takes.clone()), false);
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(takes), bad, ok);
        self.switch_to(bad);
        self.panic_msg("TypeError: a value was passed where the function type takes `never`");
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
    }

    /// The body of `Glue::FnTakesValue` of the function type `ty`.
    pub(super) fn fn_takes_value_body(&mut self, code: vir::Local, ty: TyId) {
        let bool_ = |b| Operand::Const(Const::Bool(b), Ty::Bool);
        if let TyKind::FnPtr { params, .. } = self.cx.kind(ty) {
            for f in self.cx.codes_taking_values(&params) {
                let next = self.on_code(code, f);
                self.terminate(Terminator::Return(bool_(true)));
                self.switch_to(next);
            }
        }
        self.terminate(Terminator::Return(bool_(false)));
    }
}
