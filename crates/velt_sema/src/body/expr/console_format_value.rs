//! `console.log(fmt, x)` with a format string known only as the program runs (#4542): Node's
//! `util.format` reads the specifiers of any string first argument, not just a literal one. The
//! line is decided as the program runs: when std's `consoleFormats(fmt)` finds a specifier or a
//! `%%`, std's `consoleFormatLine` writes it from the arguments as `any`
//! (std/prelude/console_format.velt); else the line is printed as without specifiers, each
//! argument as its type prints. The format string and every argument are evaluated once, in
//! order, before either (into temporaries), as Node evaluates them before formatting.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::any::Dynamic;
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// An argument of a line formatted as the program runs, evaluated before the line is.
enum Held {
    /// A literal: its own value, in either branch.
    Lit(hir::Expr),
    /// The temporary holding it.
    Temp(ast::Expr),
}

impl FnCx<'_, '_> {
    /// `console.log(first, ...more)` with `first` printed as `p` and not a literal: the line
    /// formatted as the program runs when `first` is a string and every argument can be held by
    /// an `any`; `Err(p)` otherwise (printed as it is, followed by the other arguments).
    pub(super) fn console_format_value(
        &mut self,
        intr: Intrinsic,
        p: hir::Expr,
        more: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let t = self.cx.widened(p.ty);
        let string = matches!(self.cx.ty.kind(t), TyKind::Str);
        if !string && !self.may_hold_string(t, &mut vec![]) {
            return Err(p);
        }
        let Some(any) = self.any_ty() else {
            return Err(p);
        };
        let values: Vec<hir::Expr> = more.iter().map(|a| self.printed_expr(a)).collect();
        // An atomic is used where it is (it cannot be moved into a temporary), and a value an
        // `any` cannot hold has no line std could write: printed without specifiers, as before.
        // A first argument that may hold a string is asked as an `any`.
        let first = (!string).then(|| p.clone());
        let held = !values.iter().any(|v| self.cx.holds_atomic(v.ty))
            && !self.cx.holds_atomic(p.ty)
            && values.iter().chain(&first).all(|v| {
                let probe = v.clone();
                self.trial_with(|lw| {
                    let h = lw.share_if_place(probe);
                    lw.coerce(h, any).ty
                })
                .is_some()
            });
        if !held {
            let mut out = vec![p];
            for (a, v) in more.iter().zip(values) {
                out.push(self.print_value(a, v));
            }
            return Ok(self.intrinsic(intr, out, self.cx.ty.unit, span));
        }
        // A value of a string literal type (`f: "%s!"`) held as the `string` std takes.
        let f = self.share_if_place(p);
        let f = match string {
            true => self.coerce(f, t),
            false => f,
        };
        Ok(self.with_temp("#fmt", f, span, span, |lw, f| {
            let mut held = vec![];
            lw.format_value_held(intr, f, more, values, &mut held, span)
        }))
    }

    /// The line with the arguments `values` evaluated into temporaries one by one, in order
    /// (`held`: the ones before; a literal is its own value), then `if (consoleFormats(f))
    /// print(consoleFormatLine(f, [args])) else print(f, args…)`.
    fn format_value_held(
        &mut self,
        intr: Intrinsic,
        f: &ast::Expr,
        more: &[ast::Expr],
        mut values: Vec<hir::Expr>,
        held: &mut Vec<Held>,
        span: Span,
    ) -> hir::Expr {
        if values.is_empty() {
            return self.format_value_line(intr, f, more, held, span);
        }
        let v = values.remove(0);
        if matches!(v.kind, H::Lit(_)) {
            held.push(Held::Lit(v));
            let r = self.format_value_held(intr, f, more, values, held, span);
            held.pop();
            return r;
        }
        let v = self.share_if_place(v);
        let name = format!("#arg{}", held.len());
        self.with_temp(&name, v, span, span, |lw, ident| {
            held.push(Held::Temp(ident.clone()));
            let r = lw.format_value_held(intr, f, more, values, held, span);
            held.pop();
            r
        })
    }

    /// May a value of `t` be a string as the program runs (Node formats the line then): a
    /// string, an `any` or `unknown`, or a nullable or a union with a member that may.
    fn may_hold_string(&mut self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        let t = self.cx.widened(t);
        if seen.contains(&t) {
            return false;
        }
        seen.push(t);
        let may = match self.cx.ty.kind(t).clone() {
            TyKind::Str => true,
            TyKind::Option(e, _) => self.may_hold_string(e, seen),
            TyKind::Adt(d, args) => match self.cx.enum_info(d) {
                Some(e) if e.is_union => {
                    let members: Vec<TyId> =
                        e.variants.iter().flat_map(|v| v.payload.clone()).collect();
                    members.into_iter().any(|m| {
                        let m = self.cx.subst(m, &args);
                        self.may_hold_string(m, seen)
                    })
                }
                _ => false,
            },
            _ => matches!(
                self.cx.dynamic(t),
                Some(Dynamic::Any | Dynamic::Unknown)
            ),
        };
        seen.pop();
        may
    }

    /// Is a value of `t` a number, a string, a boolean, `null` or `undefined`, whatever it
    /// holds (a nullable or a union of those)?
    fn is_scalar(&mut self, t: TyId) -> bool {
        let t = self.cx.widened(t);
        match self.cx.ty.kind(t).clone() {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str => true,
            TyKind::Option(e, _) => self.is_scalar(e),
            TyKind::Adt(d, args) => match self.cx.enum_info(d) {
                Some(e) if e.is_union => {
                    let members: Vec<TyId> =
                        e.variants.iter().flat_map(|v| v.payload.clone()).collect();
                    members.into_iter().all(|m| {
                        let m = self.cx.subst(m, &args);
                        self.is_scalar(m)
                    })
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Argument `h` as it is held: the literal, or its temporary read.
    fn held_value(&mut self, h: &Held) -> hir::Expr {
        match h {
            Held::Lit(v) => v.clone(),
            Held::Temp(e) => self.printed_expr(e),
        }
    }

    /// [`Self::format_value_held`]'s line, the format string in `f` and the arguments `held`.
    fn format_value_line(
        &mut self,
        intr: Intrinsic,
        f: &ast::Expr,
        more: &[ast::Expr],
        held: &[Held],
        span: Span,
    ) -> hir::Expr {
        let (unit, bool_, str_) = (self.cx.ty.unit, self.cx.ty.bool_, self.cx.ty.str_);
        let any = self
            .any_ty()
            .expect("ICE: console format: `any` checked before");
        let h = self.printed_expr(f);
        let t = self.cx.widened(h.ty);
        let string = matches!(self.cx.ty.kind(t), TyKind::Str);
        let cond = match string {
            true => hooks::console_formats(ty::Str::of(h)).emit(self, bool_, span),
            false => {
                let h = self.share_if_place(h);
                let h = self.coerce(h, any);
                hooks::console_formats_any(ty::Any::of(h)).emit(self, bool_, span)
            }
        };
        // `consoleFormatLine(f, [args as any])`; `consoleFormatScalars` when every argument is a
        // number, a string, a boolean, `null` or `undefined`, which needs none of the code that
        // inspects objects.
        let mut list = vec![];
        let mut scalars = true;
        for h in held {
            let v = self.held_value(h);
            scalars &= self.is_scalar(v.ty);
            let v = self.share_if_place(v);
            list.push(self.coerce(v, any));
        }
        let list_ty = self.cx.ty.array(any);
        let list = self.mk(H::ArrayLit(list), list_ty, span);
        if !scalars {
            // std's conversions call the `toString()` and the other methods of the classes the
            // arguments hold through `any`.
            self.note_dyn_members();
        }
        let h = self.printed_expr(f);
        let h = match string {
            true => h,
            false => {
                let h = self.share_if_place(h);
                let h = self.coerce(h, any);
                hooks::console_format_string(ty::Any::of(h)).emit(self, str_, span)
            }
        };
        let (text, list) = (ty::Str::of(h), ty::Array::<ty::Any>::of(list));
        let line = match scalars {
            true => hooks::console_format_scalars(text, list).emit(self, str_, span),
            false => hooks::console_format_line(text, list).emit(self, str_, span),
        };
        let then = self.intrinsic(intr, vec![line], unit, span);
        // Else as without specifiers.
        let h = self.printed_expr(f);
        let mut out = vec![h];
        for (a, h) in more.iter().zip(held) {
            let v = self.held_value(h);
            out.push(self.print_value(a, v));
        }
        let els = self.intrinsic(intr, out, unit, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, unit, span)
    }
}
