//! Binary operators (`&&` and `||` are in `truthiness`, the unary operators in `unary`).
//! `==`/`!=` on non-primitive types (objects, enums, options, interface and function values,
//! generic `T`, ...) is `Intrinsic::Same` (JS `===`: objects by identity; `!=` wraps it in `Not`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::type_tests::LitEq;
use crate::body::narrow::{is_null, nothing_word, typeof_compare};
use crate::body::{FnCx, Want};
use crate::hir::{self, BinOp, ExprKind as H, Intrinsic, Nothing, TyId, TyKind};

/// Literal-ish expression whose type is decided by context (`1`, `-2.5`, `(1 + 2)`).
pub(crate) fn untyped(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(
            ast::Lit::Int { suffix: None, .. } | ast::Lit::Float { suffix: None, .. },
        ) => true,
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg | ast::UnaryOp::Plus | ast::UnaryOp::BitNot,
            expr,
        } => untyped(expr),
        ast::ExprKind::Paren(x) => untyped(x),
        ast::ExprKind::Binary { op, lhs, rhs } => {
            !is_comparison(*op) && untyped(lhs) && untyped(rhs)
        }
        _ => false,
    }
}

pub(crate) fn is_comparison(op: ast::BinaryOp) -> bool {
    use ast::BinaryOp as B;
    matches!(
        op,
        B::Eq
            | B::NotEq
            | B::StrictEq
            | B::StrictNotEq
            | B::Lt
            | B::LtEq
            | B::Gt
            | B::GtEq
            | B::And
            | B::Or
            | B::Nullish
    )
}

pub(crate) fn op_str(op: ast::BinaryOp) -> &'static str {
    use ast::BinaryOp as B;
    match op {
        B::Add => "+",
        B::Sub => "-",
        B::Mul => "*",
        B::Div => "/",
        B::Rem => "%",
        B::Pow => "**",
        B::Eq => "==",
        B::NotEq => "!=",
        B::StrictEq => "===",
        B::StrictNotEq => "!==",
        B::Lt => "<",
        B::LtEq => "<=",
        B::Gt => ">",
        B::GtEq => ">=",
        B::And => "&&",
        B::Or => "||",
        B::Nullish => "??",
        B::BitAnd => "&",
        B::BitOr => "|",
        B::BitXor => "^",
        B::Shl => "<<",
        B::Shr => ">>",
        B::UShr => ">>>",
        B::In => "in",
    }
}

pub(crate) fn hir_binop(op: ast::BinaryOp) -> Option<BinOp> {
    use ast::BinaryOp as B;
    Some(match op {
        B::Add => BinOp::Add,
        B::Sub => BinOp::Sub,
        B::Mul => BinOp::Mul,
        B::Div => BinOp::Div,
        B::Rem => BinOp::Rem,
        B::Pow => BinOp::Pow,
        B::Eq | B::StrictEq => BinOp::Eq,
        B::NotEq | B::StrictNotEq => BinOp::NotEq,
        B::Lt => BinOp::Lt,
        B::LtEq => BinOp::LtEq,
        B::Gt => BinOp::Gt,
        B::GtEq => BinOp::GtEq,
        B::BitAnd => BinOp::BitAnd,
        B::BitOr => BinOp::BitOr,
        B::BitXor => BinOp::BitXor,
        B::Shl => BinOp::Shl,
        B::Shr => BinOp::Shr,
        B::UShr => BinOp::UShr,
        B::And | B::Or | B::Nullish | B::In => return None,
    })
}

impl FnCx<'_, '_> {
    /// Check both operands, letting a typed operand decide the type of an untyped literal one.
    /// A `string` hint (a `+` whose result is a string) and a string operand only type an
    /// operand that has no type of its own (`concat_side`, #4506).
    pub(crate) fn operands(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        hint: Option<TyId>,
        want: Want,
    ) -> (hir::Expr, hir::Expr) {
        self.operands_hinted((lhs, rhs), hint, want, false, false)
    }

    /// [`Self::operands`]; with `numbers` (a bitwise operator's) a literal next to an `f32` is a
    /// `number`, not one rounded to `f32`: `x | 16777217` has every bit written.
    fn operands_hinted(
        &mut self,
        (lhs, rhs): (&ast::Expr, &ast::Expr),
        hint: Option<TyId>,
        want: Want,
        numbers: bool,
        concat: bool,
    ) -> (hir::Expr, hir::Expr) {
        let f32_ = numbers.then(|| self.f32_ty());
        let hint = match hint.is_some() && hint == f32_ {
            true => Some(self.cx.ty.f64),
            false => hint,
        };
        let storage_hint = self.storage_literal_hint();
        let str_ = self.cx.ty.str_;
        let pick = |s: &mut Self, first: &hir::Expr| {
            if s.cx.ty.is_bottom(first.ty) {
                hint
            } else if first.ty == str_ || concat && s.literal_text(first.ty) {
                Some(str_) // beside a literal type too: `x.kind + (c ? 1 : "")`
            } else if s.cx.ty.is_storage_float(first.ty) || Some(first.ty) == f32_ {
                storage_hint
            } else {
                // A literal next to a value of a type parameter bounded by a primitive is one of
                // that primitive (`x + 1` with `T extends i64`, #4025).
                s.primitive_bound(first.ty).or(Some(first.ty))
            }
        };
        let side = |s: &mut Self, e: &ast::Expr, h: Option<TyId>| match h {
            Some(t) if t == str_ => s.concat_side(e, want),
            _ => s.expr(e, h, want),
        };
        if untyped(lhs) && !untyped(rhs) {
            let r = side(self, rhs, hint);
            let h = pick(self, &r);
            let l = side(self, lhs, h);
            (l, r)
        } else {
            let l = side(self, lhs, hint);
            let h = pick(self, &l);
            let r = side(self, rhs, h);
            (l, r)
        }
    }

    /// The operands of `lhs op rhs`, checked. Arithmetic and comparisons use the payload of a
    /// narrowed operand (`checked_copies`), except that `+` with a string converts the other
    /// operand as it is (`"a" + s` gives `"anull"` after a call cleared `s`). The string must
    /// be one for sure: `s + t` with both narrowed reads both payloads. A branch of a ternary
    /// operand is one too (`"a" + (c ? s : "z")`).
    fn checked_operands(
        &mut self,
        op: ast::BinaryOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        hint: Option<TyId>,
    ) -> (hir::Expr, hir::Expr) {
        let numbers = super::int32::is_bitwise(op);
        let concat = op == ast::BinaryOp::Add;
        if !self.has_breakable_narrowing() {
            return self.operands_hinted((lhs, rhs), hint, Want::Borrow, numbers, concat);
        }
        let lc = self.value_may_read_cleared(lhs);
        let rc = self.value_may_read_cleared(rhs);
        let lhs_as_is = concat && lc && !rc && self.text_operand(rhs);
        let rhs_as_is = concat && rc && !lc && self.text_operand(lhs);
        let marks = (self.as_is_spans.len(), self.payload_spans.len());
        for (e, as_is) in [(lhs, lhs_as_is), (rhs, rhs_as_is)] {
            if !self.narrowed_literals(e) {
                self.mark_value(e, as_is);
            }
        }
        let r = self.operands_hinted((lhs, rhs), hint, Want::Borrow, numbers, concat);
        self.as_is_spans.truncate(marks.0);
        self.payload_spans.truncate(marks.1);
        r
    }

    pub(crate) fn binary(
        &mut self,
        op: ast::BinaryOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        use ast::BinaryOp as B;
        // `x === (s as Route)` of a `string` `s` compares the string (#1410).
        if matches!(op, B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq) {
            if let Some(h) = self.literal_cast_compare(op, lhs, rhs, exp, span) {
                return h;
            }
            let (l, r) = (self.sentinel(lhs), self.sentinel(rhs));
            if l.is_some() || r.is_some() {
                let (l, r) = (l.unwrap_or(lhs), r.unwrap_or(rhs));
                return self.binary(op, l, r, exp, want, span);
            }
            // So does `x === (n as Level)` of a number `n`.
            let (l, r) = (self.number_as_enum(lhs), self.number_as_enum(rhs));
            if l.is_some() || r.is_some() {
                let (l, r) = (l.map_or(lhs, |n| n.0), r.map_or(rhs, |n| n.0));
                return self.binary(op, l, r, exp, want, span);
            }
        }
        // `===` is `==` except against `null` / `undefined` (`null_compare`).
        let (strict, written) = (op.is_strict(), op);
        let op = op.loose();
        match op {
            B::And => {
                return self
                    .with_shown_there(lhs, rhs, |s| s.logical(op, lhs, rhs, exp, want, span));
            }
            B::Or => return self.logical(op, lhs, rhs, exp, want, span),
            B::In => {
                if let Some(h) = self.browser_global_in(lhs, rhs, span) {
                    return h;
                }
                return match &lhs.kind {
                    ast::ExprKind::Ident(x) if x.is_private_name() => {
                        self.private_in(lhs, rhs, span)
                    }
                    _ => self.key_in(lhs, rhs, span),
                };
            }
            B::Nullish => return self.nullish(lhs, rhs, exp, want, span),
            B::Eq | B::NotEq if is_null(rhs) || is_null(lhs) => {
                let (other, word) = match nothing_word(rhs) {
                    Some(w) => (lhs, w),
                    None => (rhs, nothing_word(lhs).unwrap_or("null")),
                };
                return self.null_compare(other, word, strict, op == B::Eq, span);
            }
            B::Eq | B::NotEq => {
                if let Some((x, tag)) = typeof_compare(lhs, rhs) {
                    if let Some(h) = self.thenable_test(x, tag, op == B::NotEq, span) {
                        return h;
                    }
                    return self.typeof_test(x, tag, op == B::NotEq, span);
                }
                if strict {
                    if let Some(h) = self.cast_null_eq(op, lhs, rhs, span) {
                        return h;
                    }
                }
                if let Some(h) = self.method_value_identity(lhs, rhs, span) {
                    return h;
                }
            }
            _ => {}
        }
        // A `string` result types only an operand with no type of its own: `+` converts what
        // each is (`const s: string = xs.reduce(f, 0) + "!"`, `concat_side`, #4506).
        let hint = if is_comparison(op) {
            None
        } else {
            let str_ = (op == B::Add).then_some(self.cx.ty.str_);
            (self.hint(exp)).filter(|t| self.cx.ty.is_numeric(*t) || Some(*t) == str_)
        };
        // `==` compares what each side holds, also a narrowed one a call cleared.
        let marks = self.mark_operands(matches!(op, B::Eq | B::NotEq), lhs, rhs);
        let lit_eq = matches!(op, B::Eq | B::NotEq)
            .then(|| {
                (self.unique_symbol_eq(lhs, rhs, op == B::NotEq, span))
                    .or_else(|| self.asserted_eq(lhs, rhs, op == B::NotEq, span))
                    .or_else(|| self.compared_literal((lhs, rhs), op == B::NotEq, strict, span))
            })
            .flatten();
        let operands = match lit_eq {
            Some(LitEq::Done(h)) => {
                self.unmark_operands(marks);
                return h;
            }
            Some(LitEq::Operands(l, r)) => (l, r),
            None if !matches!(op, B::Eq | B::NotEq) => {
                let mark = self.cast_member_numbers.len();
                if !matches!(op, B::Add) {
                    let reads = self.number_operands(lhs, rhs);
                    self.cast_member_numbers.extend(reads);
                }
                let lr = self.checked_operands(op, lhs, rhs, hint);
                self.cast_member_numbers.truncate(mark);
                lr
            }
            None => {
                let (l, r) = self.operands(lhs, rhs, hint, Want::Borrow);
                self.erased_operands(l, r)
            }
        };
        self.unmark_operands(marks);
        let (l, r) = operands;
        // An operand narrowed to no member stops there.
        let (l, r) = match self.never_operands(l, r) {
            Ok(h) => return h,
            Err(lr) => *lr,
        };
        // A bigint beside an `any` in arithmetic (`b - a`): a bigint, as TypeScript types it,
        // the `any` converted to one (operator_bigint.rs).
        let (l, r) = match self.bigint_beside_any(op, l, r) {
            Ok(lr) => lr,
            Err(lr) => *lr,
        };
        let (l, r) = self.json_value_operands(op, l, r);
        // An `any` or `unknown` operand, by its checked type (a variable, a field, an element,
        // a call, a capture).
        if self.cx.maybe_dynamic(l.ty) || self.cx.maybe_dynamic(r.ty) {
            let (l, r) = match self.per_branch_binary(written, (l, r), (lhs, rhs), span) {
                Ok(h) => return h,
                Err(lr) => *lr,
            };
            return match op {
                B::Eq | B::NotEq => self.dynamic_eq(l, r, strict, op == B::NotEq, span),
                B::Add => self.dynamic_concat(l, r, span),
                B::Lt | B::LtEq | B::Gt | B::GtEq if self.no_unknown_operand(&l, &r) => {
                    let bop = hir_binop(op).expect("ICE: a comparison is a binary op");
                    self.dynamic_relational(bop, l, r, span)
                }
                B::Sub
                | B::Mul
                | B::Div
                | B::Rem
                | B::Pow
                | B::BitAnd
                | B::BitOr
                | B::BitXor
                | B::Shl
                | B::Shr
                | B::UShr => self.dynamic_arith(op, l, r, span),
                _ => self.dynamic_operator(op_str(op), &l, &r, span),
            };
        }
        if matches!(op, B::Eq | B::NotEq) && self.union_beside_indexed(l.ty, r.ty) {
            return self.dynamic_eq(l, r, strict, op == B::NotEq, span);
        }
        // Branded values are operands as their primitives.
        let (l, r) = (self.unbrand(l), self.unbrand(r));
        // So are values of a type parameter bounded by a primitive (`a + b` with `T extends
        // number`, #4025).
        let (l, r) = (self.bound_operand(l), self.bound_operand(r));
        let (l, r) = self.bound_member_operands(op, l, r);
        // An enum value beside a value of its type is that string or number (`enum_values.rs`).
        let (l, r) = self.enum_operands(l, r, matches!(op, B::Eq | B::NotEq));
        let (l, r) = match op {
            // `kind + 1` is text.
            B::Add => (self.enum_as_text(l), self.enum_as_text(r)),
            B::Lt | B::LtEq | B::Gt | B::GtEq => {
                match self.text_or_number_ordering(op, l, r, span) {
                    Ok(h) => return h,
                    Err(lr) => *lr,
                }
            }
            _ => (l, r),
        };
        // A class, struct, vector or type parameter: its operator method (`operators.rs`).
        let (l, r) = match self.may_call_operator(op, &l, &r) {
            true => match self.binary_operator(op, (lhs, rhs), l, r, exp, span) {
                Ok(h) => return h,
                Err(lr) => *lr,
            },
            false => (l, r),
        };
        let (l, r) = if matches!(op, B::Eq | B::NotEq) {
            // A read-only array is compared as its array: identity reads nothing (#3061).
            let (l, r) = (self.compared_array(l), self.compared_array(r));
            let (l, r) = self.nullable_operands(l, r);
            let (l, r) = self.union_operands(l, r);
            self.identity_operands(l, r)
        } else {
            (l, r)
        };
        // Promises of two types (one passed where a `Promise<unknown>` is expected): one promise
        // is itself, as TypeScript allows comparing them (#1682).
        if matches!(op, B::Eq | B::NotEq) && self.two_promise_types(l.ty, r.ty) {
            return self.structural_eq(l, r, op == B::NotEq, span);
        }
        // Two interfaces, one extending the other (`Node` and `Element`): by identity (`identity_eq`).
        if matches!(op, B::Eq | B::NotEq) && self.related_ifaces(l.ty, r.ty) {
            return self.dynamic_eq(l, r, strict, op == B::NotEq, span);
        }
        // `a == b` on `T | null | undefined` values: `null == undefined`, as in JavaScript.
        if !strict && matches!(op, B::Eq | B::NotEq) {
            let (l, r) = match self.loose_eq((lhs, rhs), l, r, op == B::NotEq, span) {
                Ok(h) => return h,
                Err(lr) => *lr,
            };
            return self.binary_checked(op, l, r, span);
        }
        self.binary_checked(op, l, r, span)
    }

    /// The rest of [`binary`](Self::binary) once the operands are checked and converted.
    pub(crate) fn binary_checked(
        &mut self,
        op: ast::BinaryOp,
        l: hir::Expr,
        r: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        use ast::BinaryOp as B;
        // Two bigints are equal by value, as in JavaScript (`compareTo`, `bigint_eq`).
        let (l, r) = match self.bigint_eq(op, l, r, span) {
            Ok(h) => return h,
            Err(lr) => *lr,
        };
        // An open record's read is its `V` in arithmetic and ordering (`record_present`).
        // Text (`"k" + r[k]`) writes a missing value as `undefined`, as in Node.
        let text = op == B::Add && (l.ty == self.cx.ty.str_ || r.ty == self.cx.ty.str_);
        let (l, r) = match op {
            B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq => (l, r),
            _ if text => (l, r),
            B::Lt | B::LtEq | B::Gt | B::GtEq => match self.record_ordering(op, l, r, span) {
                Ok(h) => return h,
                Err(lr) => (self.record_operand(lr.0), self.record_operand(lr.1)),
            },
            _ => (self.record_operand(l), self.record_operand(r)),
        };
        let (l, r) = self.literal_operand_bases(op, l, r);
        // `"k" + n`: the number is written as `String(n)` writes it.
        let s = self.cx.ty.str_;
        if op == B::Add
            && (l.ty == s) != (r.ty == s)
            && (self.reject_symbol_text(&l)
                || self.reject_symbol_text(&r)
                || self.reject_ptr_text(&l)
                || self.reject_ptr_text(&r))
        {
            return self.error_expr(span);
        }
        let (l, r) = if op == B::Add && (l.ty == s) != (r.ty == s) {
            self.concat_operands(l, r)
        } else {
            self.literal_operands(op, &l, &r);
            (l, r)
        };
        let (l, r) = self.std_int_operands(l, r);
        // An `f16`/`bf16` operand is read as a `number` (#2049): every operator, bitwise ones
        // with JS's ToInt32, computes on the f64 it widens to.
        let (l, r) = (self.storage_widened(l), self.storage_widened(r));
        // Bitwise operators on numbers: JS's 32-bit semantics (`int32.rs`).
        if let Some(bop) = self.js_bitwise_applies(op, &l, &r) {
            return self.js_bitwise(bop, l, r, span);
        }
        let (l, r) = if is_comparison(op) {
            self.compared_numbers(l, r)
        } else {
            (l, r)
        };
        let (l, r) = self.mix_numbers(l, r);
        let bop = hir_binop(op).expect("ICE: logical op in binary");
        if let Some(found) = self.param_ordering(bop, l.ty, r.ty) {
            return self.compare_via(found, bop, l, r, span);
        }
        let Some(t) = self.check_operands(op, l.ty, &r, span) else {
            return self.error_expr(span);
        };
        if op == B::Add && t == self.cx.ty.str_ {
            let (l, r) = (self.missing_text(l), self.missing_text(r));
            return self.concat(l, r, span);
        }
        if matches!(op, B::Eq | B::NotEq) && !self.primitive_eq(t) {
            if self.prototype_operands(l.ty, r.ty) {
                return self.prototype_eq(l, r, op == B::NotEq, span);
            }
            crate::body::pure_init::check_identity(self.cx, [&l, &r]);
            return self.structural_eq(l, r, op == B::NotEq, span);
        }
        if op == B::Div {
            return self.divide(l, r, t, span);
        }
        let (l, r) = match self.missing_order(op, l, r, span) {
            Ok(h) => return h,
            Err(lr) => *lr,
        };
        let ty = if is_comparison(op) {
            self.cx.ty.bool_
        } else {
            t
        };
        self.mk(
            H::Binary {
                op: bop,
                lhs: Box::new(l),
                rhs: Box::new(r),
            },
            ty,
            span,
        )
    }

    /// The type two values of types `a` and `b` are compared as, where one is a union, the other
    /// one or some of its members, and `null` or `undefined` is in either (`f === es[0]` with `f: F
    /// | undefined` and `es: (F | D)[]`, #5632): the union with the nothings of both.
    fn wider_nullable(&mut self, a: TyId, b: TyId) -> Option<TyId> {
        let nothing = match (self.cx.ty.nothing_of(a), self.cx.ty.nothing_of(b)) {
            (Some(x), Some(y)) if x != y => Nothing::Both,
            (Some(x), _) | (None, Some(x)) => x,
            (None, None) => return None,
        };
        let core = |s: &Self, t: TyId| s.cx.ty.core(t).unwrap_or(t);
        let (ca, cb) = (core(self, a), core(self, b));
        if ca == cb {
            return None;
        }
        let members = |s: &mut Self, t: TyId| s.cx.union_members(t).unwrap_or_else(|| vec![t]);
        let (ma, mb) = (members(self, ca), members(self, cb));
        let union = match () {
            _ if ma.len() > 1 && mb.iter().all(|m| ma.contains(m)) => ca,
            _ if mb.len() > 1 && ma.iter().all(|m| mb.contains(m)) => cb,
            _ => return None,
        };
        Some(self.cx.ty.option_of(union, nothing))
    }

    /// `a === b` where one side is `T | null` and the other a `T` (#264): the `T` side
    /// converts to `T | null` (as at any typed position), so the comparison is the one two
    /// `T | null` values get: identity for classes, by value for primitives, `false` for `null`
    /// against a value. Operands that do not convert are left for the mismatch report.
    pub(crate) fn nullable_operands(
        &mut self,
        l: hir::Expr,
        r: hir::Expr,
    ) -> (hir::Expr, hir::Expr) {
        let t = &self.cx.ty;
        if t.is_bottom(l.ty) || t.is_bottom(r.ty) {
            return (l, r);
        }
        if let Some(to) = self.wider_nullable(l.ty, r.ty) {
            let (l0, r0) = (l.clone(), r.clone());
            return match (self.try_coerce(l, to), self.try_coerce(r, to)) {
                (Ok(l), Ok(r)) => (l, r),
                _ => (l0, r0),
            };
        }
        let t = &self.cx.ty;
        // `T | null | undefined` against a `T | null` or `T | undefined` (or those two against
        // each other): both as the option holding every nothing either does (#1218).
        if let (Some(a), Some(b)) = (t.nothing_of(l.ty), t.nothing_of(r.ty)) {
            if a == b {
                return (l, r);
            }
            let to = if a == Nothing::Both {
                l.ty
            } else if b == Nothing::Both {
                r.ty
            } else {
                let core = t.core(l.ty).unwrap_or(l.ty);
                self.cx.ty.option_of(core, Nothing::Both)
            };
            let l = self.try_coerce(l, to).unwrap_or_else(|l| l);
            let r = self.try_coerce(r, to).unwrap_or_else(|r| r);
            return (l, r);
        }
        let nullable = |x: TyId| t.opt_payload(x).is_some();
        if nullable(l.ty) == nullable(r.ty) {
            return (l, r);
        }
        if nullable(l.ty) {
            let to = l.ty;
            let r = self.try_coerce(r, to).unwrap_or_else(|r| r);
            (l, r)
        } else {
            let to = r.ty;
            let l = self.try_coerce(l, to).unwrap_or_else(|l| l);
            (l, r)
        }
    }

    /// `o.m === f` where `o.m` reads a method as a value: an error. Each read is a new function
    /// value (JS returns the one function of the prototype, so `o.m === o.m` is `true` there).
    fn method_value_identity(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let read = match self.method_value_read_text(lhs) {
            Some(r) => r,
            None => self.method_value_read_text(rhs)?,
        };
        let d = Diagnostic::error(
            format!("method value `{read}` compared by identity: each read of a method is a new function"),
            span,
        )
        .with_note(format!(
            "store it in a `const` first and compare that: `const f = {read};`"
        ));
        self.cx.error(d);
        Some(self.error_expr(span))
    }

    /// `a === b` between a union and one of its members, in either order (`string | number`
    /// and `number`, #741): the member side converts to the union, so the two compare like two
    /// union values: equal only when they hold the same member with equal values, as `===` in
    /// JS (no coercion: the string `"3"` never equals the number `3`).
    pub(super) fn union_operands(&mut self, l: hir::Expr, r: hir::Expr) -> (hir::Expr, hir::Expr) {
        let union = |s: &Self, t: TyId| s.cx.union_def(t).is_some();
        if l.ty == r.ty || self.cx.ty.is_bottom(l.ty) || self.cx.ty.is_bottom(r.ty) {
            return (l, r);
        }
        if union(self, l.ty) {
            let to = l.ty;
            match self.try_coerce(r, to) {
                Ok(r) => return (l, r),
                Err(r) if !union(self, r.ty) => return (l, r),
                Err(r) => {
                    let to = r.ty;
                    let l = self.try_coerce(l, to).unwrap_or_else(|l| l);
                    return (l, r);
                }
            }
        }
        if union(self, r.ty) {
            let to = r.ty;
            let l = self.try_coerce(l, to).unwrap_or_else(|l| l);
            return (l, r);
        }
        // A `K extends keyof M` and a `keyof M`: as its bound.
        let (lt, rt) = (l.ty, r.ty);
        match self.exact_bound_value(r, lt) {
            Ok(r) => (l, r),
            Err(r) => (self.exact_bound_value(l, rt).unwrap_or_else(|l| l), r),
        }
    }

    /// Are `a` and `b` two different promise types, compared by identity (#1682)?
    pub(super) fn two_promise_types(&self, a: TyId, b: TyId) -> bool {
        let promise = |t: TyId| matches!(self.cx.ty.kind(t), TyKind::Promise(..));
        a != b && promise(a) && promise(b)
    }

    pub(crate) fn primitive_eq(&self, t: TyId) -> bool {
        let ty = &self.cx.ty;
        ty.is_numeric(t) || t == ty.bool_ || t == ty.str_ || t == ty.never
    }

    /// `a == b` on non-primitive types → `Intrinsic::Same(a, b)` (both borrowed).
    pub(crate) fn structural_eq(
        &mut self,
        l: hir::Expr,
        r: hir::Expr,
        negate: bool,
        span: Span,
    ) -> hir::Expr {
        let b = self.cx.ty.bool_;
        let eq = self.intrinsic(Intrinsic::Same, vec![l, r], b, span);
        if !negate {
            return eq;
        }
        self.mk(
            H::Unary {
                op: hir::UnOp::Not,
                expr: Box::new(eq),
            },
            b,
            span,
        )
    }

    /// Can `==` compare values of `t`? Interface and function values compare by identity
    /// (#365): the object behind an interface value, and the function value itself (each
    /// evaluation of an arrow is a new one, as in JS). A C struct has no identity: lowering
    /// compares its content (velt_vir same.rs).
    fn equatable(&self, t: TyId) -> bool {
        !matches!(self.cx.ty.kind(t), TyKind::Unit | TyKind::Simd(_))
    }

    /// Validate `lhs op rhs`; returns the (common) operand type, or None after reporting an error.
    pub(crate) fn check_operands(
        &mut self,
        op: ast::BinaryOp,
        lt: TyId,
        r: &hir::Expr,
        span: Span,
    ) -> Option<TyId> {
        use ast::BinaryOp as B;
        let rt = r.ty;
        if lt == self.cx.ty.error || rt == self.cx.ty.error {
            return None;
        }
        let t = if lt == self.cx.ty.never { rt } else { lt };
        if !self.compatible(t, rt) && !self.cx.same_ty(t, rt) {
            // `o.k * 2` with `o.k: number | undefined`: the operand that may be a nothing is
            // the problem, not the other one's type (TypeScript's TS18048).
            // `a` is `b` with `null`, `undefined` or both (`T | null | undefined`): which.
            let nothing = |s: &Self, a: TyId, b: TyId| {
                let (mut core, mut null, mut undefined) = (a, false, false);
                while let Some(n) = s.cx.ty.nothing_of(core) {
                    null |= n.has_null();
                    undefined |= n.has_undefined();
                    core = s.cx.ty.opt_payload(core)?;
                }
                (core == b && core != a).then_some((null, undefined))
            };
            if let Some((n, at, nt)) = (nothing(self, t, rt).map(|n| (n, span, t)))
                .or_else(|| nothing(self, rt, t).map(|n| (n, r.span, rt)))
                .filter(|_| !matches!(op, B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq))
            {
                let (word, test) = match n {
                    (true, true) => ("`null` or `undefined`", "`!= null`"),
                    (false, _) => ("`undefined`", "`!== undefined`"),
                    (true, false) => ("`null`", "`!== null`"),
                };
                let shown = self.cx.display(nt);
                self.cx.error(
                    Diagnostic::error(
                        format!("an operand may be {word}: its type is `{shown}`"),
                        at,
                    )
                    .with_note(format!(
                        "check it first ({test}), or give a default with `??`"
                    )),
                );
                return None;
            }
            let (e, f) = (self.cx.display(t), self.cx.display(rt));
            let mut d = Diagnostic::error("mismatched types", r.span)
                .with_note(format!("expected {e}, found {f}"));
            if let Some(note) = self.number_note(t, rt) {
                d = d.with_note(note);
            }
            if is_comparison(op) && self.cx.is_ctor_type(t) && self.cx.is_ctor_type(rt) {
                d = d.with_note(super::ctor_values::TWO_SIGNATURES_NOTE);
            }
            if op == B::Add && (t == self.cx.ty.str_ || rt == self.cx.ty.str_) {
                d = d.with_note(
                    "use a template literal to combine strings with other values: `${a}${b}`",
                );
            }
            self.cx.error(d);
            return None;
        }
        if t == self.cx.ty.never {
            return Some(t);
        }
        let ty = &self.cx.ty;
        let ok = match op {
            B::Add => ty.is_numeric(t) || t == ty.str_,
            B::Sub | B::Mul | B::Div | B::Rem | B::Pow => ty.is_numeric(t),
            B::BitAnd | B::BitOr | B::BitXor | B::Shl | B::Shr | B::UShr => ty.is_int(t),
            B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq => self.equatable(t),
            B::Lt | B::LtEq | B::Gt | B::GtEq => ty.is_numeric(t) || t == ty.str_,
            B::And | B::Or | B::Nullish | B::In => false,
        };
        if !ok {
            let tn = self.cx.display(t);
            let message = format!(
                "cannot apply binary operator `{}` to type `{tn}`",
                op_str(op)
            );
            let mut d = Diagnostic::error(message, span);
            if matches!(self.cx.ty.kind(t), TyKind::Simd(_)) {
                d = d.with_note(simd_method_note(op));
            }
            // A C pointer has no arithmetic and no order (#3094): its address is a number.
            if self.cx.is_ptr_value(t) {
                d = d.with_note("a C pointer is compared only with `===` and `!==`: `Ptr.addressOf(p)` gives its address, a number");
            }
            self.cx.error(d);
            return None;
        }
        Some(t)
    }
}

/// What to write instead of operator `op` on SIMD values: comparisons are methods giving a mask;
/// the other operators exist where the vector type has the lane operation.
pub(super) fn simd_method_note(op: ast::BinaryOp) -> String {
    use ast::BinaryOp as B;
    let method = match op {
        B::Eq | B::StrictEq => "eq",
        B::NotEq | B::StrictNotEq => "ne",
        B::Lt => "lt",
        B::LtEq => "le",
        B::Gt => "gt",
        B::GtEq => "ge",
        _ => return "this vector type has no lane operation for this operator".into(),
    };
    format!(
        "SIMD values are compared lane by lane with a method, which gives a mask: \
         `a.{method}(b).all()` or `a.{method}(b).any()`"
    )
}
