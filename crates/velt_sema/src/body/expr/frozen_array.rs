//! Frozen arrays (#3513, `crate::freezable`): `Object.freeze(xs)` of an array sets the frozen mark
//! in the count word of the array's box (velt_vir `frozen_mark.rs`), and `Object.isFrozen(xs)`
//! reads it. In the round that knows the array types the program freezes
//! (`Ctx::frozen_array_checked`), each write of one tests the mark first and calls std's
//! `frozenArrayWrite` / `frozenArrayFail` (std/lang/hooks/frozen.velt), which throw the
//! `TypeError` of the first write Node's algorithm makes (a runtime fault that a `catch` of the
//! same function takes: `catch_any.rs`), after the write's operands are evaluated, as in Node:
//!
//! | write | test |
//! |---|---|
//! | `xs[i] = v` (also `+=`, `??=`, `++`) | after `v`, before the store (`frozen_write.rs`'s guard) |
//! | `xs.length = n` | the same |
//! | `xs.push(…)`, `pop`, `shift`, `unshift`, `splice` | `IsFrozen(xs) ? (the arguments, then the error) : xs.m(…)` |
//! | `xs.fill(…)`, `copyWithin`, `sort`, `reverse` (they hand back the array) | `{ if (IsFrozen(xs)) (the arguments, then the error where Node writes) else xs.m(…); xs }` |
//!
//! The array is named by a plain path (`xs`, `this.items`), or for a method by the path that
//! starts calls handing the array back (`xs.reverse().fill(0)`): another receiver or an index
//! with effects is refused, as for frozen objects. An array of a type parameter's elements is tested
//! in every program that freezes an array (lowering's test is `false` for an instance whose array
//! type is never frozen). A conversion of such an array to `any` is refused: a write through
//! `any` would not test the mark.

use crate::units::asked::Question;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::assign_paths::is_plain_path;
use super::callback::synth;
use crate::body::{FnCx, Want};
use crate::ctx::Ctx;
use crate::hir::{self, ExprKind as H, Intrinsic, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The array methods that write their array: whether each returns it when Node's algorithm
/// writes nothing (else it always fails on a frozen array), and the arguments that are numbers
/// the error depends on (their positions).
const MUTATORS: [(&str, bool, &[usize]); 9] = [
    ("push", false, &[]),
    ("pop", false, &[]),
    ("shift", false, &[]),
    ("unshift", false, &[]),
    ("splice", false, &[0, 1]),
    ("fill", true, &[1, 2]),
    ("copyWithin", true, &[0, 1, 2]),
    ("sort", true, &[]),
    ("reverse", true, &[]),
];

impl Ctx<'_> {
    /// The key of array type `t` (`T[]` or `readonly T[]`) for the rounds (`Assumed::frozen`):
    /// its element type as shown, then `[]`. `None` for another type.
    pub(crate) fn frozen_array_key(&mut self, t: TyId) -> Option<String> {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let e = self.ty.array_elem(t)?;
        Some(format!("{}[]", self.display(e)))
    }

    /// Does this round test the writes of array type `t` against the frozen mark: an array type
    /// the program freezes, or one of a type parameter's elements in a program that freezes an
    /// array (module docs)?
    pub(crate) fn frozen_array_checked(&mut self, t: TyId) -> bool {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let Some(e) = self.ty.array_elem(t) else {
            return false;
        };
        self.ask(Question::Freezes);
        if !self.objects.frozen_keys.iter().any(|k| k.ends_with("[]")) {
            return false;
        }
        if super::iface_adapt::has_params(self, e) {
            return true;
        }
        let key = format!("{}[]", self.display(e));
        self.objects.frozen_keys.contains(&key)
    }
}

impl FnCx<'_, '_> {
    /// `Object.freeze(xs)` of the array `h` (module docs): the array, its mark set in the round
    /// that knows its type is frozen; its type is found for the next round otherwise.
    pub(super) fn freeze_array(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        let t = h.ty;
        if let Some(key) = self.cx.frozen_array_key(t) {
            self.cx.objects.frozen_found.insert(key);
        }
        if !self.cx.frozen_array_checked(t) {
            return h;
        }
        self.intrinsic(Intrinsic::Freeze, vec![h], t, span)
    }

    /// The path naming the array `object` (of type `t`) when this round tests it, which can be
    /// read again: `object` itself, or for a method's receiver (`chain`) the start of the calls
    /// that hand it back (`xs.reverse().fill(0)` writes `xs`, [`hand_back_root`]). A receiver
    /// that is neither is an error (module docs).
    fn frozen_array_receiver<'e>(
        &mut self,
        object: &'e ast::Expr,
        t: TyId,
        chain: bool,
    ) -> Option<&'e ast::Expr> {
        // The standard library writes the arrays it makes; a program's array reaches its writes
        // only through the methods tested at the program's call.
        if self.cx.scopes[self.module].is_std || !self.cx.frozen_array_checked(t) {
            return None;
        }
        let path = if chain {
            hand_back_root(object)
        } else {
            object
        };
        if is_plain_path(path) || pure_path(path) {
            if std::ptr::eq(path, object) || self.same_array(path, t) {
                return Some(path);
            }
        } else if path.id == ast::NodeId(u32::MAX)
            || matches!(
                strip(path).kind,
                ast::ExprKind::Array(_) | ast::ExprKind::NumArray(_)
            )
        {
            // A new array (`[…].push(x)`), or the copy `sort_probe` sorts: never frozen.
            return None;
        }
        let shown = self.cx.display(t);
        self.cx.error(
            Diagnostic::error(
                format!("a write to a `{shown}` reached through a call, in a program that freezes `{shown}` values, is not supported yet"),
                object.span,
            )
            .with_note("the write is checked against the array's frozen mark (`Object.freeze`): hold the array in a variable first"),
        );
        None
    }

    /// Is `path`, the start of a chain of calls handing back their receiver, an array of type
    /// `t`: the calls are the array's own (a class's `sort()` may give back another array)?
    fn same_array(&mut self, path: &ast::Expr, t: TyId) -> bool {
        let h = self.expr(path, None, Want::Borrow);
        let ty = &self.cx.ty;
        ty.opt_payload(h.ty).unwrap_or(h.ty) == ty.opt_payload(t).unwrap_or(t)
    }

    /// `object.length` as a number, for the error (module docs).
    fn frozen_array_len(&mut self, object: &ast::Expr, span: Span) -> hir::Expr {
        let len = synth(
            ast::ExprKind::Member {
                object: Box::new(object.clone()),
                prop: ast::Ident {
                    name: "length".to_string(),
                    span,
                },
                optional: false,
            },
            span,
        );
        let f64_ = self.cx.ty.f64;
        let h = self.expr(&len, Some(f64_), Want::Borrow);
        self.coerce(h, f64_)
    }

    /// A number argument of the error: `NaN` when left out.
    fn frozen_array_num(&mut self, e: Option<&ast::Expr>, span: Span) -> hir::Expr {
        let f64_ = self.cx.ty.f64;
        match e {
            Some(e) => {
                // Checked as the method or the store checks it (an `i64` index stays one), then
                // converted for the message.
                let h = self.expr(e, None, Want::Borrow);
                match self.cx.ty.is_numeric(h.ty) {
                    true if h.ty == f64_ => h,
                    true => self.mk(H::Cast(Box::new(h)), f64_, span),
                    false => {
                        // Evaluated for its effects; not a number the error reads.
                        let stmt = hir::Stmt {
                            kind: hir::StmtKind::Expr(h),
                            span,
                        };
                        let nan = self.mk(H::Lit(hir::Lit::Float(f64::NAN)), f64_, span);
                        self.with_lets(vec![stmt], nan)
                    }
                }
            }
            None => self.mk(H::Lit(hir::Lit::Float(f64::NAN)), f64_, span),
        }
    }

    /// `if (IsFrozen(object)) frozenArrayWrite(op, object.length, a, NaN, NaN, 1)`.
    fn frozen_array_guard(
        &mut self,
        object: &ast::Expr,
        op: &str,
        index: Option<&ast::Expr>,
        span: Span,
    ) -> hir::Expr {
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_frozen));
        let (bool_, unit, f64_) = (self.cx.ty.bool_, self.cx.ty.unit, self.cx.ty.f64);
        let x = self.expr(object, None, Want::Borrow);
        let cond = self.intrinsic(Intrinsic::IsFrozen, vec![x], bool_, span);
        let name = ty::Str::of(self.str_lit(op, span));
        let len = self.frozen_array_len(object, span);
        let a = self.frozen_array_num(index, span);
        let nan = |cx: &mut Self| cx.mk(H::Lit(hir::Lit::Float(f64::NAN)), f64_, span);
        let (b, c) = (nan(self), nan(self));
        let one = self.mk(H::Lit(hir::Lit::Float(1.0)), f64_, span);
        let args = (
            ty::F64::of(len),
            ty::F64::of(a),
            ty::F64::of(b),
            ty::F64::of(c),
        );
        // An element or `length` store always fails on a frozen array: a call that never
        // returns, so the test stays out of a loop of stores (velt_codegen_llvm `tbaa.rs`).
        let never = self.cx.ty.never;
        let fail = hooks::frozen_array_fail(name, args.0, args.1, args.2, args.3, ty::F64::of(one))
            .emit_fault(self, never, span);
        let then = self.coerce(fail, unit);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(self.unit_expr(span)),
        };
        self.mk(kind, unit, span)
    }

    /// Before the store `object[index] = …` or `object.length = …` (`length`) of an array of
    /// type `t`: the test of its mark when this round tests the type, put before the
    /// assignment (`call_temps`), where `frozen_after_value` takes it to put it after the value.
    pub(super) fn frozen_array_write_check(
        &mut self,
        object: &ast::Expr,
        t: TyId,
        index: Option<&ast::Expr>,
        span: Span,
    ) {
        if self.frozen_array_receiver(object, t, false).is_none() {
            return;
        }
        if let Some(i) = index {
            if !pure_index(i) {
                let shown = self.cx.display(t);
                self.cx.error(
                    Diagnostic::error(
                        format!("an element write of a `{shown}` with an index that calls or assigns, in a program that freezes `{shown}` values, is not supported yet"),
                        i.span,
                    )
                    .with_note("the write is checked against the array's frozen mark (`Object.freeze`), which reads the index again: hold the index in a variable first"),
                );
                return;
            }
        }
        let op = if index.is_some() { "set" } else { "length" };
        let guard = self.frozen_array_guard(object, op, index, span);
        self.call_temps.push(hir::Stmt {
            kind: hir::StmtKind::Expr(guard),
            span,
        });
    }

    /// `object.m(args)` (`call`, checked) of a method `m` that writes the array `object`
    /// (module docs): `IsFrozen(object) ? (args, then the error) : call` when this round tests
    /// its type; `call` otherwise.
    pub(super) fn frozen_array_call(
        &mut self,
        object: &ast::Expr,
        recv_ty: TyId,
        prop: &ast::Ident,
        args: &[ast::Expr],
        call: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let Some(&(name, returns, nums)) = MUTATORS.iter().find(|m| m.0 == prop.name) else {
            return call;
        };
        if self.cx.ty.array_elem(recv_ty).is_none() || self.cx.ty.is_bottom(call.ty) {
            return call;
        }
        if args
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
        {
            if !self.cx.scopes[self.module].is_std && self.cx.frozen_array_checked(recv_ty) {
                let shown = self.cx.display(recv_ty);
                self.cx.error(
                    Diagnostic::error(
                        format!("a spread argument of `{name}` on a `{shown}`, in a program that freezes `{shown}` values, is not supported yet"),
                        span,
                    )
                    .with_note("the write is checked against the array's frozen mark (`Object.freeze`): pass the arguments one by one"),
                );
            }
            return call;
        }
        // The array the chain starts from, which the calls before this one handed back.
        let Some(object) = self.frozen_array_receiver(object, recv_ty, true) else {
            return call;
        };
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_frozen));
        let (bool_, f64_, ret) = (self.cx.ty.bool_, self.cx.ty.f64, call.ty);
        // The new length (`push`, `unshift`): the test stands before the call, which stays the
        // value, a number in the program (`numbers.rs`).
        let length = !returns && self.is_std_api_value(&call);
        let then_ty = if length { self.cx.ty.unit } else { ret };
        let x = self.expr(object, None, Want::Borrow);
        let cond = self.intrinsic(Intrinsic::IsFrozen, vec![x], bool_, span);
        // The arguments, in order (Node evaluates them before the method runs): the numbers the
        // error reads kept, the others evaluated and dropped.
        let mut stmts = vec![];
        let mut picked = [None, None, None];
        for (i, a) in args.iter().enumerate() {
            match nums.iter().position(|&n| n == i) {
                Some(slot) => picked[slot] = Some(self.frozen_array_num(Some(a), a.span)),
                // Nothing to evaluate for its effects (a function written there is made in the
                // other branch, where its parameters have their types).
                None if pure_index(a) || probe_safe(a) => {}
                None => {
                    let h = self.expr(a, None, Want::Move);
                    stmts.push(hir::Stmt {
                        kind: hir::StmtKind::Expr(h),
                        span: a.span,
                    });
                }
            }
        }
        // `sort`'s comparator runs before the first write, as in Node: on a copy.
        if name == "sort" {
            if let Some(cmp) = args.first().filter(|c| probe_safe(c)) {
                stmts.push(self.sort_probe(object, cmp, span));
            }
        }
        let mut num = |cx: &mut Self, slot: usize| match picked[slot].take() {
            Some(h) => h,
            None => cx.mk(H::Lit(hir::Lit::Float(f64::NAN)), f64_, span),
        };
        let (a, b, c) = (num(self, 0), num(self, 1), num(self, 2));
        // The numbers are evaluated where they stand among the arguments: into locals first.
        let mut lets = vec![];
        let mut held = |cx: &mut Self, h: hir::Expr| {
            let l = cx.new_local(
                "frozen_arg",
                f64_,
                false,
                span,
                crate::body::LocalKind::Temp,
            );
            lets.push(hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: l,
                    init: Some(h),
                },
                span,
            });
            cx.mk(H::Local(l, hir::UseMode::Copy), f64_, span)
        };
        let (a, b, c) = (held(self, a), held(self, b), held(self, c));
        lets.append(&mut stmts);
        let len = self.frozen_array_len(object, span);
        let opname = ty::Str::of(self.str_lit(name, span));
        let argc = self.mk(H::Lit(hir::Lit::Float(args.len() as f64)), f64_, span);
        let nums = (
            ty::F64::of(len),
            ty::F64::of(a),
            ty::F64::of(b),
            ty::F64::of(c),
        );
        let value = match returns {
            true => {
                let unit = self.cx.ty.unit;
                let check = hooks::frozen_array_write(
                    opname,
                    nums.0,
                    nums.1,
                    nums.2,
                    nums.3,
                    ty::F64::of(argc),
                )
                .emit_fault(self, unit, span);
                lets.push(hir::Stmt {
                    kind: hir::StmtKind::Expr(check),
                    span,
                });
                if self.is_hand_back(&call) {
                    let then = self.with_lets(lets, self.unit_expr(span));
                    return frozen_hand_back(call, cond, then, unit);
                }
                // What the method returns where it writes nothing: the array (nothing where
                // its result isn't used).
                match ret == self.cx.ty.unit {
                    true => self.unit_expr(span),
                    false => {
                        let again = self.expr(object, Some(ret), Want::Move);
                        self.coerce(again, ret)
                    }
                }
            }
            false => {
                let never = self.cx.ty.never;
                let fail = hooks::frozen_array_fail(
                    opname,
                    nums.0,
                    nums.1,
                    nums.2,
                    nums.3,
                    ty::F64::of(argc),
                )
                .emit_fault(self, never, span);
                self.coerce(fail, then_ty)
            }
        };
        let then = self.with_lets(lets, value);
        let (els, after) = match length {
            true => (self.unit_expr(span), Some(call)),
            false => (call, None),
        };
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        let test = self.mk(kind, then_ty, span);
        let Some(call) = after else {
            return test;
        };
        let kind = hir::StmtKind::Expr(test);
        self.with_lets(vec![hir::Stmt { kind, span }], call)
    }

    /// `if (object.length >= 2) object.slice().sort(cmp)`: the comparator's calls (and errors)
    /// before a frozen array's `sort` fails, as in Node.
    fn sort_probe(&mut self, object: &ast::Expr, cmp: &ast::Expr, span: Span) -> hir::Stmt {
        let member = |object: ast::Expr, name: &str| {
            synth(
                ast::ExprKind::Member {
                    object: Box::new(object),
                    prop: ast::Ident {
                        name: name.to_string(),
                        span,
                    },
                    optional: false,
                },
                span,
            )
        };
        let call = |callee: ast::Expr, args: Vec<ast::Expr>| {
            synth(
                ast::ExprKind::Call {
                    callee: Box::new(callee),
                    type_args: vec![],
                    args,
                    optional: false,
                },
                span,
            )
        };
        let copy = call(member(object.clone(), "slice"), vec![]);
        let sorted = call(member(copy, "sort"), vec![cmp.clone()]);
        let two = synth(
            ast::ExprKind::Lit(ast::Lit::Float {
                value: 2.0,
                suffix: None,
            }),
            span,
        );
        let cond = synth(
            ast::ExprKind::Binary {
                op: ast::BinaryOp::GtEq,
                lhs: Box::new(member(object.clone(), "length")),
                rhs: Box::new(two),
            },
            span,
        );
        let bool_ = self.cx.ty.bool_;
        let unit = self.cx.ty.unit;
        let cond = self.expr(&cond, Some(bool_), Want::Borrow);
        let run = self.expr(&sorted, None, Want::Move);
        let run = hir::Stmt {
            kind: hir::StmtKind::Expr(run),
            span,
        };
        let then = self.with_lets(vec![run], self.unit_expr(span));
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(self.unit_expr(span)),
        };
        hir::Stmt {
            kind: hir::StmtKind::Expr(self.mk(kind, unit, span)),
            span,
        }
    }
}

/// The block of a call that hands back its receiver (`hand_back.rs`, `{ xs.sort(); xs }`), with
/// the frozen array's test around the call inside it (`{ if (IsFrozen(xs)) then else
/// xs.sort(); xs }`): the block keeps its shape, so a chain (`xs.sort().join()`) still runs its
/// statements first and borrows the receiver (`split_hand_back`), and either way the block gives
/// the receiver, which is what the method returns where it writes nothing.
fn frozen_hand_back(
    mut call: hir::Expr,
    cond: hir::Expr,
    then: hir::Expr,
    unit: TyId,
) -> hir::Expr {
    let H::Block(b) = &mut call.kind else {
        unreachable!("ICE: a hand-back call is a block");
    };
    let Some(last) = b.stmts.last_mut() else {
        unreachable!("ICE: a hand-back call's block runs the call");
    };
    let hir::StmtKind::Expr(inner) = &mut last.kind else {
        unreachable!("ICE: a hand-back call's block ends with the call");
    };
    let span = inner.span;
    let placeholder = hir::Expr {
        kind: H::Lit(hir::Lit::Unit),
        ty: unit,
        span,
    };
    let mut els = std::mem::replace(inner, placeholder);
    // A call that keeps its own result (`hand_back_call` with no method): a statement.
    if els.ty != unit {
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(els),
                span,
            }],
            value: None,
            span,
        };
        els = hir::Expr {
            kind: H::Block(block),
            ty: unit,
            span,
        };
    }
    *inner = hir::Expr {
        kind: H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        },
        ty: unit,
        span,
    };
    call
}

/// `object` past the calls of `sort`, `reverse`, `fill` and `copyWithin` whose result it is
/// (`xs.reverse()` in `xs.reverse().fill(0)`): each hands back its receiver (`hand_back.rs`), so
/// a method called on the result writes the array the chain starts from.
fn hand_back_root(object: &ast::Expr) -> &ast::Expr {
    if let ast::ExprKind::Call {
        callee,
        optional: false,
        ..
    } = &strip(object).kind
    {
        if let ast::ExprKind::Member {
            object: inner,
            prop,
            optional: false,
        } = &strip(callee).kind
        {
            if MUTATORS.iter().any(|m| m.1 && m.0 == prop.name) {
                return hand_back_root(inner);
            }
        }
    }
    object
}

/// Can an index be read again for the error: no call or assignment in it?
fn pure_index(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::Lit(_) | ast::ExprKind::This => true,
        ast::ExprKind::Paren(inner) => pure_index(inner),
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => pure_index(object),
        ast::ExprKind::Unary { expr, .. } => pure_index(expr),
        ast::ExprKind::Binary { lhs, rhs, .. } => pure_index(lhs) && pure_index(rhs),
        ast::ExprKind::Index { .. } => pure_path(e),
        _ => false,
    }
}

/// A path that can be read again: names, fields and elements at indexes that can be
/// (`grid[i].cells`).
fn pure_path(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Paren(inner) => pure_path(inner),
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => pure_path(object),
        ast::ExprKind::Index {
            object,
            index,
            more,
            optional: false,
        } => more.is_empty() && pure_path(object) && pure_index(index),
        _ => false,
    }
}

fn strip(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(inner) => strip(inner),
        _ => e,
    }
}

/// Can `sort`'s comparator be evaluated again for the copy's `sort` (module docs): a function
/// written there or a name of one?
fn probe_safe(e: &ast::Expr) -> bool {
    matches!(
        e.kind,
        ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_)
    ) || is_plain_path(e)
}

impl FnCx<'_, '_> {
    /// `h` (an array of a type the program freezes, in a program's own code) converted to `any`
    /// (`exp`): an error, since a write through `any` would not test the frozen mark (module
    /// docs). Whether it was reported.
    pub(super) fn reject_frozen_array_dynamic(&mut self, h: &hir::Expr, exp: TyId) -> bool {
        // An `unknown` or `object` is written only once narrowed back to an array type, whose
        // writes test the mark.
        if !matches!(self.cx.dynamic(exp), Some(crate::any::Dynamic::Any))
            || self.cx.scopes[self.module].is_std
            || self.cx.ty.array_elem(h.ty).is_none()
            || super::iface_adapt::has_params(self.cx, h.ty)
            || !self.cx.frozen_array_checked(h.ty)
        {
            return false;
        }
        let (shown, to) = (self.cx.display(h.ty), self.cx.display(exp));
        self.cx.error(
            Diagnostic::error(
                format!("a `{shown}` converted to `{to}`, in a program that freezes `{shown}` values, is not supported yet"),
                h.span,
            )
            .with_note("Node refuses a write to a frozen array, and a write through a dynamic type doesn't test the array's frozen mark (`Object.freeze`): pass a copy (`[...xs]`) or keep the array's type"),
        );
        true
    }
}
