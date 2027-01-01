//! The capture modes of a closure, and what it changes through its captures (`closure.rs`).

use velt_common::Span;

use crate::body::{FnCx, Frame, LocalKind};
use crate::hir::{self, Def, ExprKind as H, LocalId, PassMode};

impl FnCx<'_, '_> {
    /// Final capture modes; the enclosing function must allow what the closure does.
    pub(super) fn capture_modes(&mut self, frame: &Frame, span: Span) -> Vec<hir::Capture> {
        let escaping = frame.escaping;
        let mut out = vec![];
        for c in &frame.captures {
            let ty = frame.locals[c.inner.0 as usize].ty;
            let copy = self.cx.is_copy(ty);
            // A `const` captured while its initializer runs, and its flag: the cell itself,
            // which closures created inside this one share too (`late_consts`).
            let late = frame.late.caps.contains_key(&c.inner)
                || frame.late.caps.values().any(|r| *r == Some(c.inner));
            let escaping = escaping || late && !c.mutated;
            let mode = match (escaping, c.mutated, copy) {
                (false, true, _) => PassMode::BorrowMut,
                (false, false, true) => PassMode::Copy,
                (false, false, false) => PassMode::Borrow,
                (true, false, true) => PassMode::Copy,
                (true, _, _) => PassMode::Owned,
            };
            if mode == PassMode::BorrowMut {
                let place = self.mk(H::Local(c.outer, hir::UseMode::BorrowMut), ty, span);
                self.require_capture_mut(&place, c.outer, c.replaced);
            }
            out.push(hir::Capture {
                outer: c.outer,
                inner: c.inner,
                mode,
                share: false,
                counted: false,
                late: late || self.value_may_come_late(c.outer),
            });
        }
        out
    }

    /// May variable `l` of this frame be given a value after its declaration? Of a capture, the variable
    /// it is of.
    fn value_may_come_late(&self, mut l: LocalId) -> bool {
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        for f in frames {
            let of = f.captures.iter().find(|c| c.inner == l);
            let Some(c) = of else {
                return f.locals[l.0 as usize].mutable;
            };
            if f.late.caps.contains_key(&l) {
                return true;
            }
            l = c.outer;
        }
        true
    }

    /// A non-escaping closure mutates enclosing variable `outer`; `replaced`: gives the variable
    /// itself a value.
    fn require_capture_mut(&mut self, place: &hir::Expr, outer: LocalId, replaced: bool) {
        // A write to an element of a tuple changes what a `const` holds, not the `const`.
        if !replaced && !self.cx.declared_struct(place.ty) {
            self.mark_mutated(outer, place.span);
            return;
        }
        if self.local_kind(outer) == LocalKind::Const && self.cx.is_copy(place.ty) {
            let name = self.f.locals[outer.0 as usize].name.clone();
            self.cx
                .err(format!("cannot assign twice to const `{name}`"), place.span);
            return;
        }
        self.require_mutable(place, "mutate");
    }

    /// Closures nested in this one refer to its locals in their `Capture::outer`.
    pub(super) fn remap_nested_captures(&mut self, block: &mut hir::Block, map: &[LocalId]) {
        let mut nested = vec![];
        crate::visit::exprs_mut(block, &mut |e: &mut hir::Expr| {
            if let H::Closure(d) = e.kind {
                nested.push(d);
            }
        });
        for d in nested {
            if let Some(Def::Fn(f)) = &mut self.cx.defs[d.0 as usize] {
                for c in &mut f.captures {
                    c.outer = map[c.outer.0 as usize];
                }
            }
        }
    }
}

impl FnCx<'_, '_> {
    /// What a closure with this frame changes through the closures it captured: a call of one of
    /// those changes the same variable, wherever this one runs.
    pub(super) fn mutated_through(&self, frame: &Frame) -> Vec<(String, Span)> {
        let mut out = vec![];
        for c in &frame.captures {
            if let Some(inner) = frame.closure_consts.get(&c.inner) {
                let f = self.cx.fn_info(*inner);
                out.extend(f.mutated_captures.iter().cloned());
                out.extend(f.mutated_through.iter().cloned());
            }
        }
        out
    }
}

/// The captured variables a closure's body modifies, with the first place each is
/// modified. They are only allowed when the closure stays on its task
/// (`crate::ownership::local_async`).
pub(super) fn mutated_captures(frame: &Frame) -> Vec<(String, Span)> {
    frame
        .captures
        .iter()
        .filter_map(|c| {
            let at = c.mutated_at?;
            Some((frame.locals[c.inner.0 as usize].name.clone(), at))
        })
        .collect()
}
