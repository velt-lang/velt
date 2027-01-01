//! `Object.isFrozen(x)` (`crate::freezable`, #2623): `true` for a primitive, as in Node, and for
//! a value of a type `Object.freeze` made of a literal (readonly fields); the value's frozen
//! mark for an object type or an interface value's object (`Intrinsic::IsFrozen`, which makes
//! the types frozen values of reach it freezable); `false` for other values, which Velt can't
//! freeze. `Object.isSealed` answers the same, and `Object.isExtensible` the opposite:
//! `Object.freeze` is the only way a Velt program seals an object or stops it being extended
//! (`seal` and `preventExtensions` are not supported yet). In a generic body, a value of a type
//! parameter is asked at each instance (#5092).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::setters::synth;
use super::thrown_values::as_any;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Intrinsic, TyKind};

/// The key an object or an array held as `any` answers with whether it is frozen (velt_vir
/// any_has.rs).
const FROZEN_ASKED: &str = "\u{FFFF}frozen";

impl FnCx<'_, '_> {
    /// `Object.isFrozen(arg)`, `Object.isSealed(arg)` (`name`), or the negation of either,
    /// `Object.isExtensible(arg)` (`negate`; module docs).
    pub(super) fn object_is_frozen(
        &mut self,
        name: &str,
        negate: bool,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        let [arg] = args else {
            return self.arity_error(&format!("Object.{name}"), 1, args, span);
        };
        if let Some(h) = self.record_is_frozen(arg, negate, span) {
            return h;
        }
        let h = self.expr(arg, None, Want::Borrow);
        if self.cx.ty.is_bottom(h.ty) {
            return self.bottom_operand(vec![], h, span);
        }
        let bool_ = self.cx.ty.bool_;
        let t = h.ty;
        let frozen_literal = matches!(self.cx.ty.kind(t), TyKind::Adt(d, _) if self.cx.objects.frozen_defs.contains(d));
        // An array's frozen mark (`frozen_array.rs`): `false` for a type never frozen.
        let object = (matches!(self.cx.ty.kind(t), TyKind::Adt(..)) && self.cx.is_object_type(t))
            || self.cx.ty.array_elem(t).is_some();
        let answer = match () {
            _ if frozen_literal => Some(true),
            // A generic body's value (`T`): asked at each instance, as the instance's type is
            // outside generics (velt_vir `frozen_mark.rs`). Every type `Object.freeze` is given
            // then keeps the mark (`object_views::check_frozen`, #5092).
            _ if self.cx.has_type_params(t) => None,
            _ if object => None,
            // An interface value: the mark of its object, when that object's type keeps one
            // (a literal frozen as its interface value, `object_views::check_frozen`; #5060).
            _ if matches!(self.cx.ty.kind(t), TyKind::Dyn(..)) => None,
            _ if self.cx.ty.opt_payload(t).is_some() || self.cx.union_members(t).is_some() => {
                let shown = self.cx.display(t);
                self.cx.error(
                    Diagnostic::error(
                        format!("`Object.{name}` of a `{shown}` is not supported yet"),
                        arg.span,
                    )
                    .with_note(
                        "narrow the value to one object type first (`if (x !== undefined)`)",
                    ),
                );
                return self.error_expr(span);
            }
            _ => Some(!self.may_hold_object(t)),
        };
        match answer {
            Some(b) => {
                let value = self.mk(H::Lit(hir::Lit::Bool(b != negate)), bool_, span);
                let block = hir::Block {
                    stmts: vec![hir::Stmt {
                        kind: hir::StmtKind::Expr(h),
                        span,
                    }],
                    value: Some(Box::new(value)),
                    span,
                };
                self.mk(H::Block(block), bool_, span)
            }
            None => {
                self.cx.objects.is_frozen_types.push(t);
                if self.cx.frozen_checked(t) {
                    self.cx.frozen_through_proxy(span);
                }
                let frozen = self.intrinsic(Intrinsic::IsFrozen, vec![h], bool_, span);
                match negate {
                    true => self.mk(
                        H::Unary {
                            op: hir::UnOp::Not,
                            expr: Box::new(frozen),
                        },
                        bool_,
                        span,
                    ),
                    false => frozen,
                }
            }
        }
    }

    /// The question of a record with string keys, which may be the view of a frozen object (`const r:
    /// Record<string, unknown> = Object.freeze({ … })`, #7498): asked of the object through `any`
    /// (velt_vir any_has.rs `FROZEN_ASKED`), so every type `Object.freeze` is given keeps its mark
    /// (`object_views::check_frozen`). `None` for anything else, and in a program that makes
    /// proxies, whose `has` trap would be asked.
    fn record_is_frozen(&mut self, arg: &ast::Expr, negate: bool, span: Span) -> Option<hir::Expr> {
        let t = self.trial_type(arg)?;
        let (k, _) = self.record_args(t)?;
        if k != self.cx.ty.str_ || self.cx.program_constructs_proxies() {
            return None;
        }
        self.cx.objects.is_frozen_types.push(t);
        let asked = synth(ast::ExprKind::Lit(ast::Lit::Str(FROZEN_ASKED.into())), span);
        let is = self.dynamic_in(&asked, &as_any(arg), span)?;
        Some(match negate {
            true => {
                let not = H::Unary {
                    op: hir::UnOp::Not,
                    expr: Box::new(is),
                };
                self.mk(not, self.cx.ty.bool_, span)
            }
            false => is,
        })
    }

    /// Is a value of type `t` an object in JavaScript (not a primitive): a class instance,
    /// an array, a function, a collection, an object type?
    fn may_hold_object(&mut self, t: hir::TyId) -> bool {
        !matches!(
            self.cx.ty.kind(t),
            TyKind::Bool
                | TyKind::Str
                | TyKind::Int(_)
                | TyKind::Float(_)
                | TyKind::Symbol
                | TyKind::Unit
                | TyKind::Literal(_)
                | TyKind::Simd(_)
        )
    }
}
