//! More uses of an `s[i]` that may be past the end of its string (str_index.rs), where JavaScript
//! has `undefined` and the `""` it compiles to would give another answer (#5927):
//!
//! - given to a method of std: one of a string takes the text `undefined` (`"aeiou".includes(s[i])`
//!   is `false`), and `xs.indexOf(s[i])` finds nothing. An array that holds an `s[i]` has its `""`,
//!   so there this is as wrong as finding the `""` of `"a,,b".split(",")` was; that one is met more;
//! - `JSON.stringify(s[i])` is `undefined` itself;
//! - `switch (s[i])` with a `case undefined:`, a `case "":` or one that is no literal;
//! - `s[n / 2]`, `s[1.5]` and `s[NaN]`: no string has a character at an index that isn't whole.
//!
//! What a `Map`, a `Set` or a record keeps under an `s[i]` is kept under `""`, and found there.

use velt_syntax::ast;

use super::object_builtins::strip_parens;
use crate::body::{FnCx, Want};
use crate::hir::{self, Callee, ExprKind as H};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// What a missing `s[i]` is looked for as in an array, or split at: no text a program writes.
const NOWHERE: &str = "\u{FFFF}undefined";

impl FnCx<'_, '_> {
    /// `h`, the expression `e` checked, where it is a call: where an argument that may be missing would be taken for `""` by
    /// std's code (module docs), the call with what JavaScript gives.
    pub(super) fn missing_in_call(&mut self, e: &ast::Expr, mut h: hir::Expr) -> hir::Expr {
        if !self.any_index_read() || self.cx.modules[self.module].is_std {
            return h;
        }
        // A call whose receiver is a temporary of its own.
        if let H::Block(b) = &mut h.kind {
            b.value = (b.value.take()).map(|v| Box::new(self.missing_in_call(e, *v)));
            return h;
        }
        let H::Call {
            callee: Callee::Def(d, _),
            args,
        } = &mut h.kind
        else {
            return h;
        };
        if !args.iter().any(|a| self.needs_test(a)) {
            return h;
        }
        let info = self.cx.fn_info(*d);
        if !self.cx.scopes[info.module].is_std {
            return h;
        }
        // A method's name follows its owner's.
        let name = info.name.rsplit('.').next().unwrap_or("").to_string();
        if !args.iter().skip(1).any(|a| self.needs_test(a)) {
            return h;
        }
        let list = self.cx.ty.array_elem(args[0].ty).is_some();
        // A literal that has no `undefined` in it has none to find.
        let literal = matches!(&args[0].kind, H::Lit(hir::Lit::Str(s)) if !s.contains("undefined"));
        let finds = matches!(name.as_str(), "includes" | "indexOf" | "lastIndexOf");
        let hit = (name == "includes" && (list || literal))
            || (name == "indexOf" && literal && one_argument(e));
        if hit && self.only_missing(&args[1]) && quiet(&args[1]) {
            // The needle is evaluated before the array, where neither changes what the other sees.
            // (A literal's elements are looked at: making one array is no such change.)
            let made = match &args[0].kind {
                H::ArrayLit(xs) => xs.iter().any(crate::effects::may_change_memory),
                _ => crate::effects::may_change_memory(&args[0]),
            };
            // Tested where something is found, which most characters pay nothing for.
            if let Some((mut stmts, there, needle)) = self.there_test(e).filter(|_| !made) {
                args[1] = needle;
                let span = h.span;
                let e = if name == "includes" {
                    let no = self.bool_lit(false, span);
                    self.if_shown(h, there, no)
                } else {
                    // `""` is found at 0, where a first character is.
                    let (ty, b) = (h.ty, self.cx.ty.bool_);
                    let at = self.temp_ident("#found", h, &mut stmts);
                    let [found, first] = [(); 2].map(|()| self.expr(&at, None, Want::Borrow));
                    let [zero, one] = [0, 1].map(|n| {
                        self.mk(H::Lit(hir::Lit::Int(velt_common::U128::new(n))), ty, span)
                    });
                    let none = H::Unary {
                        op: hir::UnOp::Neg,
                        expr: Box::new(one),
                    };
                    let none = self.mk(none, ty, span);
                    let first = H::Binary {
                        op: hir::BinOp::Eq,
                        lhs: Box::new(first),
                        rhs: Box::new(zero),
                    };
                    let first = self.mk(first, b, span);
                    let gone = self.negated(there, true, span);
                    let no = self.bool_lit(false, span);
                    let gone = self.if_shown(first, gone, no);
                    self.index_reads.found.insert(span);
                    self.if_shown(gone, none, found)
                };
                return self.with_temps_value(stmts, e);
            }
        }
        // `join` and `split` have a default for a separator that is `undefined`: a comma, and none.
        let separator = match name.as_str() {
            "join" if list => Some(","),
            "split" if args[0].ty == self.cx.ty.str_ => Some(NOWHERE),
            _ => None,
        };
        if let Some(word) = separator.filter(|_| self.needs_test(&args[1])) {
            args[1] = self.missing_word(args[1].clone(), word);
        } else if list && finds && self.needs_test(&args[1]) {
            args[1] = self.missing_word(args[1].clone(), NOWHERE);
        } else if args[0].ty == self.cx.ty.str_ && (finds || text_method(&name)) {
            self.missing_as_text(args);
        }
        h
    }

    /// May `h` be missing, and isn't known to be there?
    fn needs_test(&self, h: &hir::Expr) -> bool {
        self.maybe_missing(h) && !self.known_inside(h)
    }

    /// The first argument of the call `e`, an `s[i]` or a variable that holds one, with the test
    /// that it is there, made of its index (never_null.rs `element_test`): no string is kept for it.
    fn there_test(&mut self, e: &ast::Expr) -> Option<(Vec<hir::Stmt>, hir::Expr, hir::Expr)> {
        let ast::ExprKind::Call { args, .. } = &strip_parens(e).kind else {
            return None;
        };
        let arg = strip_parens(args.first()?);
        if let ast::ExprKind::Ident(_) = &arg.kind {
            let needle = self.expr(arg, None, Want::Borrow);
            if !matches!(needle.kind, H::Local(..)) {
                return None;
            }
            let (stmts, test, needle) = self.missing_test(needle);
            let there = self.negated(test, true, arg.span);
            return Some((stmts, there, needle));
        }
        let (stmts, cond, read) = self.element_test(arg)?;
        let there = self.expr(&cond, Some(self.cx.ty.bool_), Want::Borrow);
        let needle = self.expr(&read, None, Want::Borrow);
        Some((stmts, there, needle))
    }

    /// The `string` arguments `args` of std's `s.name(…)` as JavaScript writes them in text.
    fn missing_as_text(&mut self, args: &mut [hir::Expr]) {
        let str_ = self.cx.ty.str_;
        for a in args[1..].iter_mut().filter(|a| a.ty == str_) {
            if self.needs_test(a) {
                *a = self.missing_text(a.clone());
            }
        }
    }

    /// `h`, the expression `e` checked: where that is `JSON.stringify(s[i])`, or of a variable that
    /// holds one, `""` where it is missing, which stands for `undefined` there too.
    pub(super) fn missing_json(&mut self, e: &ast::Expr, h: hir::Expr) -> hir::Expr {
        if h.ty != self.cx.ty.str_ || !self.any_index_read() {
            return h;
        }
        let value = super::str_index::json_value(e).map(strip_parens);
        let Some(value) = value.filter(|v| {
            matches!(
                v.kind,
                ast::ExprKind::Ident(_) | ast::ExprKind::Index { .. }
            )
        }) else {
            return h;
        };
        // Checked again for its test alone: its errors are reported.
        let mark = self.cx.diags.len();
        let read = self.expr(value, None, Want::Borrow);
        self.cx.diags.truncate(mark);
        if !self.only_missing(&read) || !quiet(&read) {
            return h;
        }
        let (stmts, test, _) = self.missing_test(read);
        let none = self.str_lit("", h.span);
        let text = self.if_shown(test, none, h);
        self.index_reads.json.insert(text.span);
        self.with_temps_value(stmts, text)
    }

    /// `read`, the `s.charAt(i)` that `s[i]` compiles to: with an `i` that may be a
    /// fraction (`body/fractions.rs`), std's `stringIndex`: one is past every end, where `charAt`
    /// rounds it.
    pub(super) fn whole_index(&mut self, read: hir::Expr, index: &ast::Expr) -> hir::Expr {
        if !self.may_be_fraction(index) {
            return read;
        }
        let H::Call { args, .. } = &read.kind else {
            return read;
        };
        let [s, at] = args.as_slice() else {
            return read;
        };
        let H::Cast(i) = &at.kind else {
            return read;
        };
        if !self.cx.ty.is_float(i.ty) || self.cx.modules[self.module].is_std {
            return read;
        }
        let (f64_, str_) = (self.cx.ty.f64, self.cx.ty.str_);
        let i = match i.ty == f64_ {
            true => (**i).clone(),
            false => self.mk(H::Cast(i.clone()), f64_, i.span),
        };
        // `None`: a unit test's check without std.
        let whole = hooks::string_index(ty::Str::of(s.clone()), ty::F64::of(i));
        (whole.plain(self.cx, str_, read.span)).unwrap_or(read)
    }
}

/// Does evaluating `h`, an `s[i]` or a variable, change nothing else?
fn quiet(h: &hir::Expr) -> bool {
    match &h.kind {
        H::Call { args, .. } => !args.iter().any(crate::effects::may_change_memory),
        _ => !crate::effects::may_change_memory(h),
    }
}

fn one_argument(e: &ast::Expr) -> bool {
    matches!(&strip_parens(e).kind, ast::ExprKind::Call { args, .. } if args.len() == 1)
}

/// Does `s.name(…)` of a string `s` read its `string` arguments as text, as `String(x)` writes
/// them?
fn text_method(name: &str) -> bool {
    matches!(
        name,
        "startsWith" | "endsWith" | "concat" | "localeCompare" | "replace" | "replaceAll"
    )
}

/// Does `case test:` tell a missing `s[i]` from `""`: is it `undefined`, `""` or no literal?
pub(crate) fn tells_missing(test: &ast::Expr) -> bool {
    match &strip_parens(test).kind {
        ast::ExprKind::Lit(ast::Lit::Str(s)) => s.is_empty(),
        ast::ExprKind::Lit(l) => matches!(l, ast::Lit::Undefined),
        _ => true,
    }
}
