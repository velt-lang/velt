//! `console.log(fmt, x)` with a format string known only as the program runs (#4542): Node's
//! `util.format` reads the specifiers of any string first argument, not just a literal one. The
//! line is decided as the program runs: when std's `consoleFormats(fmt)`
//! (std/lang/hooks/console_format_plan.velt) finds a specifier or a `%%`, std writes it from the
//! arguments (console_format_typed.velt, console_format_scalars.velt or console_format_value.velt,
//! each loaded on demand, by the arguments' types); else the line is printed as
//! without specifiers, each argument as its type prints. The format string and every argument
//! are evaluated once, in order, before either (into temporaries), as Node evaluates them before
//! formatting.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;
use velt_syntax::ast;

use crate::any::Dynamic;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, IntTy, Intrinsic, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// An argument of a line formatted as the program runs, evaluated before the line is.
enum Held {
    /// A literal: its own value, in either branch.
    Lit(hir::Expr),
    /// The temporary holding it.
    Temp(ast::Expr, TyId),
}

impl Held {
    /// The argument's type.
    fn ty(&self) -> TyId {
        match self {
            Held::Lit(v) => v.ty,
            Held::Temp(_, t) => *t,
        }
    }
}

impl FnCx<'_, '_> {
    /// `console.log(fmt, ...more)` with `fmt` printed as `p` and not a literal: the line
    /// formatted as the program runs when `fmt` is a string and every argument can be held by
    /// an `any`; `Err(p)` otherwise (printed as it is, followed by the other arguments).
    pub(super) fn console_format_value(
        &mut self,
        intr: Intrinsic,
        fmt: &ast::Expr,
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
        // Without std's side of the line (a check that loads no module the program did not, or
        // whose demand of it was refused and is redone), printed without specifiers, as before.
        if !self.format_hook(ix::console_formats, span) {
            return Err(p);
        }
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
                    lw.coerce_read(h, any).ty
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
        // A variable no argument can assign (`const`) is read where it is, each time: a
        // temporary would copy the string.
        if let H::Local(id, _) = &p.kind {
            if matches!(
                self.local_kind(*id),
                LocalKind::Const | LocalKind::Using | LocalKind::This
            ) {
                let mut held = vec![];
                return Ok(self.format_value_held(intr, fmt, more, values, &mut held, span));
            }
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
        let ty = v.ty;
        let name = format!("#arg{}", held.len());
        self.with_temp(&name, v, span, span, |lw, ident| {
            held.push(Held::Temp(ident.clone(), ty));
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
            _ => matches!(self.cx.dynamic(t), Some(Dynamic::Any | Dynamic::Unknown)),
        };
        seen.pop();
        may
    }

    /// Is a value of `t` a number, a string, a boolean, `null` or `undefined`, whatever it
    /// holds (a nullable or a union of those)? `never` too, as [`Self::typed_kind`] takes it.
    fn is_scalar(&mut self, t: TyId) -> bool {
        let t = self.cx.widened(t);
        match self.cx.ty.kind(t).clone() {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Never => true,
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
            Held::Temp(e, _) => self.printed_expr(e),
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
        // std's side is loaded only by a program with such a line (velt_common `on_demand.rs`).
        if !self.format_hook(ix::console_formats, span) {
            return self.error_expr(span);
        }
        let h = self.printed_expr(f);
        let t = self.cx.widened(h.ty);
        let string = matches!(self.cx.ty.kind(t), TyKind::Str);
        // A string literal type's format string (`"x" | "y"`) is passed as the `string` it is.
        let cond = match string {
            true => {
                let h = self.widen_value(h);
                hooks::console_formats(ty::Str::of(h)).emit(self, bool_, span)
            }
            false => {
                let h = self.share_if_place(h);
                let h = self.coerce_read(h, any);
                hooks::console_formats_any(ty::Any::of(h)).emit(self, bool_, span)
            }
        };
        let h = self.printed_expr(f);
        let h = match string {
            true => self.widen_value(h),
            false => {
                let h = self.share_if_place(h);
                let h = self.coerce_read(h, any);
                hooks::console_format_string(ty::Any::of(h)).emit(self, str_, span)
            }
        };
        let line = self.format_value_text(h, held, span);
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

    /// The text of the line of the format string `text` and the arguments `held`, which formats:
    /// `consoleFormatTyped` when every argument is of type `number`, an integer, `boolean` or
    /// `string` (no `any`), `consoleFormatScalars` when each is one of those or `null` or
    /// `undefined` (no code that inspects objects), else `consoleFormatLine`.
    fn format_value_text(&mut self, text: hir::Expr, held: &[Held], span: Span) -> hir::Expr {
        let str_ = self.cx.ty.str_;
        let kinds: Option<Vec<u8>> = held
            .iter()
            .map(|h| {
                let t = h.ty();
                self.typed_kind(t)
            })
            .collect();
        if let Some(kinds) = kinds {
            return self.format_typed(text, held, &kinds, span);
        }
        let any = self
            .any_ty()
            .expect("ICE: console format: `any` checked before");
        let mut list = vec![];
        let mut scalars = true;
        for h in held {
            let v = self.held_value(h);
            scalars &= self.is_scalar(v.ty);
            let v = self.share_if_place(v);
            list.push(self.coerce_read(v, any));
        }
        let list_ty = self.cx.ty.array(any);
        let list = self.mk(H::ArrayLit(list), list_ty, span);
        if !scalars {
            // std's conversions call the `toString()` and the other methods of the classes the
            // arguments hold through `any`.
            self.note_dyn_members();
        }
        let (text, list) = (ty::Str::of(text), ty::Array::<ty::Any>::of(list));
        if scalars {
            if !self.format_hook(ix::console_format_scalars, span) {
                return self.error_expr(span);
            }
            return hooks::console_format_scalars(text, list).emit(self, str_, span);
        }
        if !self.format_hook(ix::console_format_line, span) {
            return self.error_expr(span);
        }
        hooks::console_format_line(text, list).emit(self, str_, span)
    }

    /// `consoleFormatTyped(text, kinds, nums, strs)`: argument `k` of kind `kinds[k]`, a
    /// `number` among `nums`, an integer, a boolean and a string among `strs` (the first two as
    /// `String(x)` writes them).
    fn format_typed(
        &mut self,
        text: hir::Expr,
        held: &[Held],
        kinds: &[u8],
        span: Span,
    ) -> hir::Expr {
        let (str_, f64) = (self.cx.ty.str_, self.cx.ty.f64);
        // Without a string argument, std's line leaves a string's conversions out (they parse
        // numbers), so a program checks them only for a line that may need them.
        let texts = kinds.contains(&TYPED_STR);
        let hook = if texts {
            ix::console_format_typed
        } else {
            ix::console_format_numeric
        };
        if !self.format_hook(hook, span) {
            return self.error_expr(span);
        }
        let (mut nums, mut strs) = (vec![], vec![]);
        for (h, &k) in held.iter().zip(kinds) {
            // A literal type's value (`"x" | "y"`, `1 | 2`) as its base type's, which its kind is
            // (`typed_kind`).
            let v = self.held_value(h);
            let v = self.widen_value(v);
            match k {
                TYPED_NUM => nums.push(self.coerce(v, f64)),
                TYPED_STR => strs.push(self.coerce(v, str_)),
                _ => strs.push(self.js_text(v, "a `console.log` argument")),
            }
        }
        let codes = kinds.iter().map(|&k| self.u8_lit(k, span)).collect();
        let u8_ = self.cx.ty.intern(TyKind::Int(IntTy::U8));
        let arrays = [(codes, u8_), (nums, f64), (strs, str_)];
        let [codes, nums, strs] = arrays.map(|(xs, t)| {
            let at = self.cx.ty.array(t);
            self.mk(H::ArrayLit(xs), at, span)
        });
        let (text, codes) = (ty::Str::of(text), ty::Array::<ty::U8>::of(codes));
        let (nums, strs) = (
            ty::Array::<ty::F64>::of(nums),
            ty::Array::<ty::Str>::of(strs),
        );
        if texts {
            hooks::console_format_typed(text, codes, nums, strs).emit(self, str_, span)
        } else {
            hooks::console_format_numeric(text, codes, nums, strs).emit(self, str_, span)
        }
    }

    /// Is std's function of hook table row `hook` there for this line? Not when this check's
    /// demand of its module was refused: the check is thrown away and the next has the module up
    /// front (`Ctx::hook_fn`); nor in an editor's check, which loads nothing.
    fn format_hook(&mut self, hook: usize, span: Span) -> bool {
        self.cx.hook_fn(&HOOKS[hook], span).is_some()
    }

    /// The kind std's `consoleFormatTyped` takes a value of `t` as, when it takes one. A `never`
    /// value (a `catch` variable's whose `try` throws nothing typed) is never reached: taken as
    /// a string, so that the line calls what it calls with that variable a `TypeError`, whose
    /// `catch` must check the same either way (`catch_any.rs` `takes_type_error`).
    fn typed_kind(&mut self, t: TyId) -> Option<u8> {
        let t = self.cx.widened(t);
        match self.cx.ty.kind(t) {
            TyKind::Float(_) => Some(TYPED_NUM),
            TyKind::Int(_) => Some(TYPED_INT),
            TyKind::Bool => Some(TYPED_BOOL),
            TyKind::Str | TyKind::Never => Some(TYPED_STR),
            _ => None,
        }
    }
}

/// The kinds of std/lang/hooks/console_format_typed.velt (`NUM`, `INT`, `BOOL`, a string).
const TYPED_NUM: u8 = 0;
const TYPED_INT: u8 = 1;
const TYPED_BOOL: u8 = 2;
const TYPED_STR: u8 = 3;
