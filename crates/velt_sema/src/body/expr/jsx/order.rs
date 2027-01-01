//! The order the parts of a precompiled element run in: as they are written, as `tsc`'s `jsx()` calls run
//! them. `jsxTemplate(strings, slots)` evaluates every string before the slots, so a slot that a later
//! string must not run before is bound to a temporary, with the strings before it.
//!
//! A string that only reads what nothing writes (a literal, a parameter, a `const` or another variable never
//! assigned, of a primitive type, through the provider's escape) may run at any time: it binds nothing
//! and is not bound, so that a component beside `{title}` costs what it did.

use velt_common::Span;

use super::precompile::Template;
use super::provider::Precompile;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, LocalId, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Temporaries that keep the source order of template `t`: each slot that is no literal and is before
    /// a string that could tell is bound, with such strings before it, in source order; the strings after
    /// the last of them stay in place.
    pub(super) fn source_order(
        &mut self,
        pc: Precompile,
        t: &mut Template,
        span: Span,
    ) -> Vec<hir::Stmt> {
        let mut lets = vec![];
        let tells: Vec<bool> = (t.strings.iter()).map(|s| !self.is_steady(pc, s)).collect();
        // Slot `j` comes before string `j + 1`.
        let Some(last) = tells.iter().rposition(|&x| x) else {
            return lets;
        };
        let mut bound = 0;
        for j in 0..t.slots.len().min(last) {
            if t.literal_slots[j] {
                continue;
            }
            for i in (bound..=j).filter(|&i| tells[i]) {
                let s = std::mem::replace(&mut t.strings[i], self.str_lit("", span));
                t.strings[i] = self.temp("part", s, &mut lets);
            }
            bound = j + 1;
            let h = std::mem::replace(&mut t.slots[j], self.str_lit("", span));
            t.slots[j] = self.temp("slot", h, &mut lets);
        }
        lets
    }

    /// Is `h`, a string of a template or a part of one, the same whenever it runs, and does nothing else?
    fn is_steady(&self, pc: Precompile, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Lit(_) => true,
            H::Local(l, _) => self.is_primitive_text(h.ty) && self.is_never_written(*l),
            H::Cast(e) | H::WrapSome(e) => self.is_steady(pc, e),
            H::Variant { args, .. } => args.iter().all(|a| self.is_steady(pc, a)),
            H::Call { callee, args } => {
                let text = match callee {
                    Callee::Intrinsic(i) => matches!(
                        i,
                        Intrinsic::StrConcat | Intrinsic::ToString | Intrinsic::Share
                    ),
                    // The provider's, which make the text of a value (docs/internals/contracts/jsx.md).
                    Callee::Def(d, _) => {
                        *d == pc.escape || *d == pc.attr || Some(*d) == pc.escape_string
                    }
                    _ => false,
                };
                text && args.iter().all(|a| self.is_steady(pc, a))
            }
            _ => false,
        }
    }

    /// Is `t` a primitive type, whose text runs none of the program's code?
    fn is_primitive_text(&self, t: TyId) -> bool {
        matches!(
            self.cx.ty.kind(t),
            TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Literal(_)
        )
    }

    /// Does nothing write the variable `l`, or the one it captures, after its declaration?
    fn is_never_written(&self, l: LocalId) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            if let Some(c) = f.captures.iter().find(|c| c.inner == l) {
                l = c.outer;
                continue;
            }
            let i = l.0 as usize;
            let name = &f.locals[i].name;
            // A name a pattern or a loop gives, too: its value is what it was then.
            return match f.kinds[i] {
                LocalKind::Const => true,
                LocalKind::Let | LocalKind::Param | LocalKind::Bind | LocalKind::Elem => {
                    !f.closure_assigned.contains_key(name) && !f.assign_ends.contains_key(name)
                }
                _ => false,
            };
        }
        false
    }
}
