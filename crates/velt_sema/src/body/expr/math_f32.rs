//! `Math` functions of `f32`s (#3375): a call whose arguments are `f32`s, or number literals
//! next to at least one, gives an `f32`, as `x * 0.8` does with `x: f32`. Its bits are those of
//! `Math.fround(Math.f(x))` in JavaScript: `sqrt`, `abs`, `sign`, the roundings, `min` and `max` are
//! `f32` operations that give them; the exponentials, logarithms, `sin`, `cos`, `tan` and the
//! hyperbolic functions have algorithms of their own that do (std/lang/hooks/math_f32_exp.velt);
//! every other function computes in `f64` and is rounded once.
//!
//! A call with a `number` among its arguments (a variable, or `x as number`) or an integer is the
//! `number` function, which takes an `f32` as the number it is. No signatures say so (std's `Math`
//! declares the functions on `number`): overloads would check every call of `Math` twice, and this
//! only looks at the arguments a call has converted already.
//!
//! An `f32` a call gives may be in a value whose type is fixed before a number meets it
//! (`const v = xs.map((e) => Math.abs(e)); v.push(n)`, a `Set`, a field, a `Promise`). So when a
//! check ends with errors, a later one (`kept_literals::retries`) has the calls whose values reach
//! an error as the functions of numbers they are in JavaScript. The other calls of the program
//! keep giving `f32`s.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::{hook_index, HOOKS};
use velt_common::Span;
use velt_syntax::ast;

use super::args::Checked;
use super::ops::untyped;
use crate::body::FnCx;
use crate::hir::{self, Callee, DefId, ExprKind as H, FloatTy, Intrinsic, TyId, TyKind, UnOp};

/// The number literals (and operators on them) an argument may give: itself, or a branch of its
/// `?:` or `??`. Next to an `f32` each is one: its value, rounded.
type Literals = Vec<Span>;

fn literals(e: &ast::Expr, out: &mut Literals) {
    if untyped(e) {
        out.push(e.span);
        return;
    }
    match &e.kind {
        ast::ExprKind::Paren(x) => literals(x, out),
        ast::ExprKind::Cond { then, els, .. } => {
            literals(then, out);
            literals(els, out);
        }
        ast::ExprKind::Binary {
            op: ast::BinaryOp::Nullish | ast::BinaryOp::Or | ast::BinaryOp::And,
            lhs,
            rhs,
        } => {
            literals(lhs, out);
            literals(rhs, out);
        }
        _ => {}
    }
}

/// Is `h` the value of one of the literals `lits`?
fn is_literal(h: &hir::Expr, lits: &Literals) -> bool {
    fn constant(h: &hir::Expr) -> bool {
        match &h.kind {
            H::Lit(_) => true,
            H::Unary { op, expr } => *op != UnOp::Not && constant(expr),
            H::Binary { lhs, rhs, .. } => constant(lhs) && constant(rhs),
            H::Cast(x) => constant(x),
            // The 32-bit operators of `1 << 3` and `~5` (int32.rs).
            H::Call { args, .. } => args.iter().all(constant),
            _ => false,
        }
    }
    let s = h.span;
    lits.iter()
        .any(|l| l.file == s.file && l.lo <= s.lo && s.hi <= l.hi)
        && constant(h)
}

/// What the values the arguments of a call may give are.
#[derive(Clone, Copy, Default)]
struct Seen {
    f32: bool,
    number: bool,
}

impl FnCx<'_, '_> {
    pub(super) fn f32_ty(&mut self) -> TyId {
        self.cx.ty.intern(TyKind::Float(FloatTy::F32))
    }

    /// Notes that `spread`, of `et` elements into an array of `elem`, is one of `f32`s into
    /// numbers.
    pub(super) fn note_f32_spread(&mut self, et: TyId, elem: TyId, spread: Span) {
        if self.is_f32(et) && self.float_spread(et, elem) {
            self.literal.f32_spreads.insert(spread);
        }
    }

    /// Notes what `h`, an argument converted to `number`, may be: an `f32` the conversion widened,
    /// a literal, or a number. A conversion written in the source (`x as number`) covers more of
    /// it than its operand, and makes a number.
    fn see(&self, h: &hir::Expr, lits: &Literals, seen: &mut Seen) {
        if h.ty == self.cx.ty.never || is_literal(h, lits) {
            return;
        }
        match &h.kind {
            H::Cast(x) if self.is_f32(x.ty) && x.span == h.span => seen.f32 = true,
            H::If { then, els, .. } => {
                self.see(then, lits, seen);
                self.see(els, lits, seen);
            }
            H::Match { arms, .. } => arms.iter().for_each(|a| self.see(&a.body, lits, seen)),
            H::Block(hir::Block { value: Some(v), .. }) => self.see(v, lits, seen),
            _ => seen.number = true,
        }
    }

    /// `h`, which `see` found to be `f32`s and literals, as an `f32`.
    fn as_f32(&mut self, mut h: hir::Expr, lits: &Literals) -> hir::Expr {
        let f32_ = self.f32_ty();
        if h.ty == self.cx.ty.never {
            return h;
        }
        if is_literal(&h, lits) {
            return self.rounded(h);
        }
        let take = |x: &mut hir::Expr| {
            let empty = hole(x);
            std::mem::replace(x, empty)
        };
        match &mut h.kind {
            H::Cast(x) => return take(x),
            H::If { then, els, .. } => {
                for x in [then, els] {
                    **x = self.as_f32(take(x), lits);
                }
            }
            H::Match { arms, .. } => {
                for a in arms {
                    a.body = self.as_f32(take(&mut a.body), lits);
                }
            }
            H::Block(hir::Block { value: Some(v), .. }) => **v = self.as_f32(take(v), lits),
            _ => panic!("ICE: an f32 argument of `Math` that is none"),
        }
        h.ty = f32_;
        h
    }

    /// The arguments `vals` of a function of numbers (`args`, each converted to `number`) as
    /// `f32`s when the call, at `span`, is one of `f32`s; `Err` gives them back.
    pub(super) fn math_args_f32(
        &mut self,
        args: &[ast::Expr],
        vals: Vec<hir::Expr>,
        span: Span,
    ) -> Result<Vec<hir::Expr>, Vec<hir::Expr>> {
        // Without an `f32` in sight nothing else is looked at.
        let mut seen = Seen::default();
        let none = vec![];
        vals.iter().for_each(|h| self.see(h, &none, &mut seen));
        if !seen.f32 {
            return Err(vals);
        }
        let mut lits = vec![];
        args.iter().for_each(|a| literals(a, &mut lits));
        let mut seen = Seen::default();
        vals.iter().for_each(|h| self.see(h, &lits, &mut seen));
        if seen.number || !seen.f32 || !self.math_gives_f32(span) {
            return Err(vals);
        }
        Ok(vals.into_iter().map(|h| self.as_f32(h, &lits)).collect())
    }

    /// The call of `def`, the static method `name` of the prelude's `Math`, whose arguments `ck`
    /// checked (`args` as written).
    pub(super) fn math_call(
        &mut self,
        def: DefId,
        name: &str,
        args: &[ast::Expr],
        mut ck: Checked,
        span: Span,
    ) -> hir::Expr {
        let (f32_, f64_) = (self.f32_ty(), self.cx.ty.f64);
        let numbers = !ck.args.is_empty() && ck.ret == f64_;
        let expanded = ck.expanded.take();
        let args = expanded.as_deref().unwrap_or(args);
        if !numbers || args.is_empty() {
            return self.def_call(def, ck, span);
        }
        let spread = args
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)));
        if spread {
            if !self.math_spread_f32(args, &mut ck.args, span) {
                return self.def_call(def, ck, span);
            }
        } else {
            let named = named_args(&ck.args);
            let Some(given) = given_args(&mut ck.args, args.len()) else {
                return self.def_call(def, ck, span);
            };
            let given = match self.math_args_f32(args, given, span) {
                Ok(given) => given,
                Err(given) => {
                    put_back(&mut ck.args, given, named);
                    return self.def_call(def, ck, span);
                }
            };
            let op = match name {
                "sqrt" => Some(Intrinsic::Sqrt),
                "abs" => Some(Intrinsic::FAbs),
                "floor" => Some(Intrinsic::Floor),
                "ceil" => Some(Intrinsic::Ceil),
                "trunc" => Some(Intrinsic::Trunc),
                "round" => Some(Intrinsic::Round),
                _ => None,
            };
            if let Some(op) = op {
                return self.intrinsic(op, given, f32_, span);
            }
            if name == "fround" {
                // Every `f32` is its own nearest one.
                return given.into_iter().next().expect("ICE: one argument");
            }
            if let Some(hook) = f32_hook(name) {
                if let Some(d) = self.cx.hook_fn(&HOOKS[hook], span) {
                    let kind = H::Call {
                        callee: Callee::Def(d, vec![]),
                        args: given,
                    };
                    return self.mk(kind, f32_, span);
                }
            }
            let given = given.into_iter().map(|h| self.widened(h)).collect();
            put_back(&mut ck.args, given, named);
        }
        let call = self.def_call(def, ck, span);
        self.mk(H::Cast(Box::new(call)), f32_, span)
    }

    /// The constant number `h` as the `f32` nearest it: a literal (negated or not) as one of that
    /// type.
    fn rounded(&mut self, h: hir::Expr) -> hir::Expr {
        let (f32_, span) = (self.f32_ty(), h.span);
        match h.kind {
            H::Lit(hir::Lit::Int(n)) => {
                self.mk(H::Lit(hir::Lit::Float(n.get() as f64)), f32_, span)
            }
            H::Lit(lit) => self.mk(H::Lit(lit), f32_, span),
            H::Unary {
                op: UnOp::Neg,
                expr,
            } if matches!(expr.kind, H::Lit(_)) => {
                let expr = Box::new(self.rounded(*expr));
                let op = UnOp::Neg;
                self.mk(H::Unary { op, expr }, f32_, span)
            }
            kind => {
                let h = hir::Expr { kind, ..h };
                self.mk(H::Cast(Box::new(h)), f32_, span)
            }
        }
    }

    /// The `f32` `h` as the number it is.
    pub(super) fn widened(&mut self, h: hir::Expr) -> hir::Expr {
        let (f64_, span) = (self.cx.ty.f64, h.span);
        self.mk(H::Cast(Box::new(h)), f64_, span)
    }

    /// Whether a call of `min`, `max` or `hypot` with a spread is one of `f32`s: `vals` has the
    /// arguments of the named parameters, then the array of the rest. The function runs on numbers
    /// either way (its result is rounded), so only the literals change here, to the `f32` nearest
    /// each.
    fn math_spread_f32(&mut self, args: &[ast::Expr], vals: &mut [hir::Expr], span: Span) -> bool {
        let f64_ = self.cx.ty.f64;
        let (spreads, plain): (Vec<_>, Vec<_>) = args
            .iter()
            .partition(|a| matches!(a.kind, ast::ExprKind::Spread(_)));
        if !spreads
            .iter()
            .all(|a| self.literal.f32_spreads.contains(&a.span))
        {
            return false;
        }
        let mut lits = vec![];
        plain.iter().for_each(|a| literals(a, &mut lits));
        let spans: FxHashSet<Span> = plain
            .iter()
            .map(|a| super::object_builtins::strip_parens(a).span)
            .collect();
        // The value of each argument that is no spread is the outermost number of its span (the
        // elements of a tuple spread share one); what it computes from is not looked at.
        let (mut seen, mut found, mut within) = (Seen::default(), 0, 0_usize);
        for v in vals.iter() {
            crate::visit_ref::exprs_in(v, &mut |h| {
                if within > 0 {
                    within -= 1;
                } else if h.ty == f64_ && spans.contains(&h.span) {
                    crate::visit_ref::exprs_in(h, &mut |_| within += 1);
                    within -= 1;
                    found += 1;
                    self.see(h, &lits, &mut seen);
                }
            });
        }
        if seen.number || found < plain.len() || !self.math_gives_f32(span) {
            return false;
        }
        for v in vals.iter_mut() {
            crate::visit::exprs_in(v, &mut |h| {
                if within > 0 {
                    within -= 1;
                } else if h.ty == f64_ && is_literal(h, &lits) {
                    let empty = hole(h);
                    let literal = std::mem::replace(h, empty);
                    let rounded = self.rounded(literal);
                    *h = self.widened(rounded);
                    crate::visit_ref::exprs_in(h, &mut |_| within += 1);
                    within -= 1;
                }
            });
        }
        true
    }

    /// `Math.min(a, b, …)` or `Math.max(a, b, …)` of `f32`s: the function of two (std/lang/hooks/
    /// math_f32.velt).
    pub(super) fn math_minmax_f32(&mut self, min: bool, span: Span) -> Option<DefId> {
        let hook = match min {
            true => hook_index::math_min_f32,
            false => hook_index::math_max_f32,
        };
        self.cx.hook_fn(&HOOKS[hook], span)
    }
}

/// The row of the hook that computes `Math`'s function `name` of one `f32`: without one it is the
/// number's, rounded.
fn f32_hook(name: &str) -> Option<usize> {
    use velt_common::std_hooks::hook_index as ix;
    Some(match name {
        "sign" => ix::math_sign_f32,
        "exp" => ix::math_exp_f32,
        "expm1" => ix::math_expm1_f32,
        "sinh" => ix::math_sinh_f32,
        "cosh" => ix::math_cosh_f32,
        "tanh" => ix::math_tanh_f32,
        "log" => ix::math_log_f32,
        "log2" => ix::math_log2_f32,
        "log10" => ix::math_log10_f32,
        "sin" => ix::math_sin_f32,
        "cos" => ix::math_cos_f32,
        "tan" => ix::math_tan_f32,
        _ => return None,
    })
}

/// The first `n` arguments of a call, taken out of `vals`: those of the named parameters, then the
/// elements of the array of the rest. `None` when they are not there as such.
fn given_args(vals: &mut Vec<hir::Expr>, n: usize) -> Option<Vec<hir::Expr>> {
    let named = named_args(vals);
    if n <= named {
        return Some(vals.drain(..n).collect());
    }
    let H::ArrayLit(rest) = &mut vals.get_mut(named)?.kind else {
        return None;
    };
    if rest.len() != n - named {
        return None;
    }
    let mut rest = std::mem::take(rest);
    let mut given: Vec<hir::Expr> = vals.drain(..named).collect();
    given.append(&mut rest);
    Some(given)
}

/// Puts the arguments [`given_args`] took back into `vals`, whose defaults of the parameters left
/// out follow them.
fn put_back(vals: &mut Vec<hir::Expr>, mut given: Vec<hir::Expr>, named: usize) {
    if let Some(H::ArrayLit(rest)) = vals.last_mut().map(|v| &mut v.kind) {
        if given.len() > named {
            *rest = given.split_off(named);
        }
    }
    vals.splice(..0, given);
}

/// How many of the arguments `vals` are those of named parameters (the others: the array of the
/// rest).
fn named_args(vals: &[hir::Expr]) -> usize {
    let rest = matches!(vals.last().map(|v| &v.kind), Some(H::ArrayLit(_)));
    vals.len() - usize::from(rest)
}

/// What stands in `h`'s place while it is taken out.
fn hole(h: &hir::Expr) -> hir::Expr {
    hir::Expr {
        kind: H::Lit(hir::Lit::Float(0.0)),
        ty: h.ty,
        span: h.span,
    }
}

impl FnCx<'_, '_> {
    /// Is a call of `c` one of an `f32` function of `Math`, which gives the same when it is read
    /// again?
    pub(super) fn is_math_f32(&self, c: &Callee) -> bool {
        use Intrinsic as I;
        match c {
            Callee::Intrinsic(i) => {
                matches!(
                    i,
                    I::Sqrt | I::FAbs | I::Floor | I::Ceil | I::Trunc | I::Round
                )
            }
            Callee::Def(d, _) => self.cx.fn_info(*d).name.contains("hooks/math_f32"),
            _ => false,
        }
    }
}
