//! Patterns of destructuring declarations and `for...of` bindings, and literal patterns (the
//! `case` values of `switch`, literal tests on unions).
//!
//! Binding modes: Copy payloads are `Copy`; otherwise a binding into a *temporary* value
//! moves (`Move`), a binding into a *place* borrows (`Borrow`, turned into `Move` by the
//! ownership pass if the binding is moved from — which then moves the destructured place).
//! `for...of` bindings always borrow. Negative integer literal patterns are encoded as the two's
//! complement bit pattern in the value's width (`-1i64` → `Lit::Int(0xffff_ffff_ffff_ffff)`).

use velt_common::Span;
use velt_syntax::ast;

use super::{FnCx, LocalKind};
use crate::hir::{self, PatKind as P, TyId, TyKind, UseMode};
use crate::types::{int_max, int_name};

#[derive(Clone, Copy, Debug)]
pub(crate) enum BindCtx {
    Let { mutable: bool, place: bool },
    Elem { mutable: bool },
}

impl FnCx<'_, '_> {
    pub fn pattern(&mut self, p: &ast::Pattern, ty: TyId, ctx: BindCtx) -> hir::Pat {
        if matches_payload(p) {
            if let Some(h) = self.nothing_pattern(p, ty, ctx) {
                return h;
            }
        }
        if let Some(inner) = self.cx.ty.opt_payload(ty).filter(|_| matches_payload(p)) {
            // A `T | null` value may be `null`, which JS can't destructure (a TypeError), so
            // tsc rejects it (TS2339 for `{ a }`, TS2488 for `[a]`). The payload's bindings are
            // still declared, so nothing else is reported for them.
            let tn = self.cx.display(ty);
            let code = match p.kind {
                ast::PatternKind::Array { .. } => "TS2488",
                _ => "TS2339",
            };
            self.cx.error(
                velt_common::Diagnostic::error(
                    format!(
                        "cannot destructure a value of type `{tn}`: it may be `null` (TypeScript's {code})"
                    ),
                    p.span,
                )
                .with_note("check for `null` first (`if (p !== null) { … }`), or give a value that can't be `null`"),
            );
            let sub = self.pattern(p, inner, ctx);
            return hir::Pat {
                kind: P::Some(Box::new(sub)),
                ty,
                span: p.span,
            };
        }
        let kind = self.pattern_kind(p, ty, ctx);
        hir::Pat {
            kind,
            ty,
            span: p.span,
        }
    }

    fn pattern_kind(&mut self, p: &ast::Pattern, ty: TyId, ctx: BindCtx) -> P {
        match &p.kind {
            ast::PatternKind::Wildcard => P::Wildcard,
            ast::PatternKind::Ident(name) => self.binding(name, ty, ctx),
            ast::PatternKind::Object { fields, rest } => {
                if let Some(r) = rest {
                    // Declarations and parameters take the rest (`object_rest.rs`).
                    self.cx.err(
                        "`...rest` in this object pattern is not supported yet (only in `const` and `let` declarations and parameters)",
                        r.span,
                    );
                }
                self.object_pattern(fields, ty, ctx)
            }
            ast::PatternKind::Array { elems, rest } => {
                self.array_pattern(elems, rest.as_ref(), ty, ctx, p.span)
            }
            // `const`/`let` declarations rewrite defaults first (`pattern_defaults`).
            ast::PatternKind::Default { pattern, .. } => {
                self.cx.err(
                    "defaults in a destructuring pattern are only supported in `const` and `let` declarations",
                    p.span,
                );
                self.pattern_kind(pattern, ty, ctx)
            }
        }
    }

    pub(super) fn binding(&mut self, name: &ast::Ident, ty: TyId, ctx: BindCtx) -> P {
        let copy = self.cx.is_copy(ty);
        let (mode, kind, mutable) = match ctx {
            BindCtx::Let { mutable, place } => (
                if place {
                    UseMode::Borrow
                } else {
                    UseMode::Move
                },
                LocalKind::Bind,
                mutable,
            ),
            BindCtx::Elem { mutable } => (UseMode::Borrow, LocalKind::Elem, mutable && copy),
        };
        let mode = if copy { UseMode::Copy } else { mode };
        let l = self.declare_local_mut(name, ty, kind, mutable);
        P::Binding(l, mode)
    }

    fn object_pattern(
        &mut self,
        fields: &[(ast::Ident, ast::Pattern)],
        ty: TyId,
        ctx: BindCtx,
    ) -> P {
        let err = self.cx.ty.error;
        // `const { x } = boom()`: no value comes to take apart, and each binding is `never`, as
        // in TypeScript.
        if ty == self.cx.ty.never {
            for (_, sub) in fields {
                self.pattern(sub, ty, ctx);
            }
            return P::Wildcard;
        }
        let mut out = vec![];
        for (name, sub) in fields {
            let found = self.field_of(ty, &name.name);
            if name.name == "message" && found.is_some() && self.message_is_property(ty) {
                // Read by `errorMessage` (`crate::error_message`), which a pattern can't call.
                let tn = self.cx.display(ty);
                self.cx.error(
                    velt_common::Diagnostic::error(
                        format!("`message` of a `{tn}` can't be taken apart here: a class extending `Error` declares `get message()`"),
                        name.span,
                    )
                    .with_note("read it as `e.message`, or destructure in a declaration (`const { message } = e`)"),
                );
            }
            let (idx, fty) = match found {
                Some(x) => {
                    self.note_field_read(name.span);
                    self.check_field_private(ty, x.0, name);
                    // A typed proxy's field is read through its `get` trap (#4396).
                    self.proxy_field_src(ty, false, name.span);
                    if let Some((d, _)) = self.adt_of(ty) {
                        self.cx
                            .rec_ref(name.span, crate::ide::record::Target::Field(d, x.0));
                        let weak = (self.cx.adt(d))
                            .and_then(|a| a.fields.get(x.0 as usize))
                            .is_some_and(|f| f.weak);
                        if weak {
                            self.cx.err(
                                format!(
                                    "destructuring a `weak` field is not implemented yet (#3119): read it, `const {0} = o.{0}`",
                                    name.name
                                ),
                                name.span,
                            );
                        }
                    }
                    x
                }
                None => {
                    if !self.cx.ty.is_bottom(ty)
                        && name.name != velt_syntax::REPORTED_KEY
                        && !crate::collect::exports::member_maybe_dropped(self.cx, ty, &name.name)
                    {
                        let tn = self.cx.display(ty);
                        let msg = match name.name.starts_with('[') && !name.name.starts_with("[Symbol.") {
                            // `{ [k]: v }` with a `k` that is not a constant naming a field.
                            true => format!(
                                "a computed key in a destructuring pattern must name a field of `{tn}` through a constant (`[KEY]`); a key known only at run time is not supported yet: read it with `o{}`",
                                name.name
                            ),
                            false => format!("no field `{}` on type `{tn}`", name.name),
                        };
                        self.cx.err(msg, name.span);
                    }
                    (0, err)
                }
            };
            let sp = self.pattern(sub, fty, ctx);
            out.push((idx, sp));
        }
        P::Adt { fields: out }
    }

    fn array_pattern(
        &mut self,
        elems: &[ast::Pattern],
        rest: Option<&ast::Ident>,
        ty: TyId,
        ctx: BindCtx,
        span: Span,
    ) -> P {
        let err = self.cx.ty.error;
        match self.cx.ty.kind(ty).clone() {
            TyKind::Tuple(ts) => {
                // Fewer elements than the tuple has leave the rest unbound (`[k]` of a
                // `[string, number]`), as in TS.
                if ts.len() < elems.len() || rest.is_some() {
                    let tn = self.cx.display(ty);
                    self.cx.err(
                        format!("pattern does not match the tuple type `{tn}`"),
                        span,
                    );
                }
                let mut pats: Vec<hir::Pat> = elems
                    .iter()
                    .enumerate()
                    .map(|(i, e)| self.pattern(e, ts.get(i).copied().unwrap_or(err), ctx))
                    .collect();
                for &t in ts.iter().skip(pats.len()) {
                    pats.push(hir::Pat {
                        kind: P::Wildcard,
                        ty: t,
                        span,
                    });
                }
                self.note_pair_names(ty, &pats);
                P::Tuple(pats)
            }
            TyKind::Array(e) => {
                let mut pats: Vec<hir::Pat> =
                    elems.iter().map(|p| self.pattern(p, e, ctx)).collect();
                // Trailing holes (`[c, , ]`) bind nothing and read nothing, as in JavaScript,
                // also past the end of a shorter array.
                while rest.is_none() && pats.last().is_some_and(|p| matches!(p.kind, P::Wildcard)) {
                    pats.pop();
                }
                let rest = rest.map(|r| {
                    if !self.cx.is_copy(e) && !self.cx.is_shared_value(e) {
                        self.cx.err(
                            "`...rest` needs an array of Copy or shared elements (not promises)",
                            r.span,
                        );
                    }
                    // A new array, which the code may change, also from a read-only one (#3061).
                    let rest_ty = self.cx.ty.mutable_twin(ty);
                    self.declare_local(r, rest_ty, LocalKind::Bind)
                });
                P::Array { elems: pats, rest }
            }
            // `const [a, ...r] = boom()`: each binding is `never`, as in TypeScript.
            TyKind::Error | TyKind::Never => {
                for p in elems {
                    self.pattern(p, ty, ctx);
                }
                if let Some(r) = rest.filter(|_| ty != err) {
                    self.declare_local(r, ty, LocalKind::Bind);
                }
                P::Wildcard
            }
            // Its bindings are errors, as for a value that is one (no second report at a use).
            _ if self.refuse_tuple_rest(ty, "destructuring with `[...]`", span) => {
                for p in elems {
                    self.pattern(p, err, ctx);
                }
                if let Some(r) = rest {
                    self.declare_local(r, err, LocalKind::Bind);
                }
                P::Wildcard
            }
            // Its bindings are errors too, as above.
            _ if self.cx.array_rests_union(ty) => {
                let advice = "read its elements by index (`c[1]`) and its length (`c.length`)";
                self.cx
                    .array_rests_union_error("destructuring", ty, advice, span);
                for p in elems {
                    self.pattern(p, err, ctx);
                }
                if let Some(r) = rest {
                    self.declare_local(r, err, LocalKind::Bind);
                }
                P::Wildcard
            }
            _ => {
                let tn = self.cx.display(ty);
                self.cx.err(
                    format!("cannot destructure a value of type `{tn}` with `[...]`"),
                    span,
                );
                P::Wildcard
            }
        }
    }

    /// A literal pattern of type `ty` (negative ints as two's complement bits).
    pub(crate) fn pat_lit(&mut self, l: &ast::SignedLit, ty: TyId, span: Span) -> Option<hir::Lit> {
        let t = &self.cx.ty;
        let bottom = t.is_bottom(ty);
        let lit = match (&l.lit, t.kind(ty)) {
            (ast::Lit::Int { value, .. }, TyKind::Int(it)) => {
                let it = *it;
                if value.get() > int_max(it, l.negative)
                    || (l.negative && !it.is_signed() && value.get() != 0)
                {
                    self.cx
                        .err(format!("literal out of range for `{}`", int_name(it)), span);
                    return None;
                }
                let bits = it.bits();
                let mask = if bits == 128 {
                    u128::MAX
                } else {
                    (1u128 << bits) - 1
                };
                let v = if l.negative {
                    value.get().wrapping_neg() & mask
                } else {
                    value.get()
                };
                hir::Lit::Int(velt_common::U128::new(v))
            }
            (ast::Lit::Float { value, .. }, TyKind::Float(_)) => {
                hir::Lit::Float(if l.negative { -value } else { *value })
            }
            (ast::Lit::Int { value, .. }, TyKind::Float(_)) if !l.negative || value.get() > 0 => {
                let v = value.get() as f64;
                hir::Lit::Float(if l.negative { -v } else { v })
            }
            (ast::Lit::Str(s), TyKind::Str) if !l.negative => hir::Lit::Str(s.clone()),
            (ast::Lit::Bool(b), TyKind::Bool) if !l.negative => hir::Lit::Bool(*b),
            _ if bottom => return None,
            _ => {
                let tn = self.cx.display(ty);
                self.cx.err(
                    format!(
                        "mismatched types: this literal can never equal a value of type `{tn}`"
                    ),
                    span,
                );
                return None;
            }
        };
        Some(lit)
    }
}

/// A destructuring pattern (on `T | null` it destructures the payload).
fn matches_payload(p: &ast::Pattern) -> bool {
    matches!(
        p.kind,
        ast::PatternKind::Object { .. } | ast::PatternKind::Array { .. }
    )
}
