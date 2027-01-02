//! The classes of the objects that the functions in module constants captured (`function wrap(f) { const
//! box = new Box(f); return () => box.run(); }`, `const g = wrap(h)`): held by a constant like those its
//! type names, so they may last too (lasting_class.rs), and the function with them (lasting.rs).
//!
//! What a function captured is in no type, so the code that makes the constant is read: its initializer and
//! the functions that calls, and those they call. A function written there that captures an object may be
//! the one the constant holds. Not read: std's code, what runs only when a function is called later
//! (the body of one that is given away), and a method chosen at run time. An object made there doesn't last,
//! and the constant keeps its lock.

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, Callee, DefId, ExprKind as E, PassMode, TyId, TyKind};

use super::fixed::unshared;
use super::{walk_block_all, walk_expr_all};
use crate::lower::whole::Whole;
use crate::lower::{record, Cx};

/// How deep a constant's type is looked into for a function, as lasting.rs looks.
const DEPTH: u32 = 4;

impl Cx<'_> {
    /// The types of the objects that functions in the module constants nothing assigns may have captured.
    pub(super) fn captured_by_constants(&mut self, assigned: &FxHashSet<DefId>) -> Vec<TyId> {
        let hir = self.hir;
        let slots = hir.module_state().map_or(&[][..], |m| &m.slots[..]);
        let mut made = vec![];
        for &d in slots {
            let g = record::table(|_| match hir.def(d) {
                hir::Def::Global(g) if !g.weak && !assigned.contains(&d) => Some(g),
                _ => None,
            });
            // A function written there has what it needs in the module; one that is called made it.
            let Some(g) = g.filter(|g| !matches!(unshared(&g.init).kind, E::Closure(_))) else {
                continue;
            };
            if self.holds_function(g.ty, 0) {
                made.push(&g.init);
            }
        }
        if made.is_empty() {
            return vec![];
        }
        let closures = record::table(|_| closures_made(hir, made));
        let mut held = vec![];
        for types in closures {
            // One that captured anything else never lasts, whatever its objects do.
            let all = types.iter().all(|&t| self.may_be_captured(t));
            held.extend(types.into_iter().filter(|_| all));
        }
        held
    }

    /// May a value of type `t` hold a function, where a constant could be read without the lock?
    fn holds_function(&mut self, t: TyId, depth: u32) -> bool {
        match *self.raw_kind(t) {
            TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
            _ if depth == DEPTH => false,
            TyKind::Option(x, _) => self.holds_function(x, depth),
            TyKind::Adt(d, _) if self.is_class(t) => {
                let hir::Def::Adt(a) = self.hir.def(d) else {
                    return false;
                };
                let fields: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
                self.may_be_captured(t)
                    && (fields.into_iter()).any(|f| self.holds_function(f, depth + 1))
            }
            _ => (self.value_parts(t).into_iter().flatten())
                .any(|p| self.holds_function(p, depth + 1)),
        }
    }

    /// Could a function that captured a value of type `t` last?
    fn may_be_captured(&mut self, t: TyId) -> bool {
        match self.value_parts(t) {
            Some(parts) => parts.into_iter().all(|p| self.stays_as_written(p)),
            None => self.stays_as_written(t),
        }
    }
}

/// The types of what each function captured that is made by the code of `inits` and of what it calls:
/// those alone that captured only values which stay as they are.
fn closures_made(hir: Whole<'_>, inits: Vec<&hir::Expr>) -> Vec<Vec<TyId>> {
    let mut out = vec![];
    let mut seen = FxHashSet::default();
    let mut todo: Vec<DefId> = vec![];
    let mut read = |e: &hir::Expr, todo: &mut Vec<DefId>| match &e.kind {
        E::Closure(c) => out.extend(captured(hir, *c)),
        E::Call { callee, .. } => match callee {
            Callee::Def(f, _) => todo.push(*f),
            Callee::Indirect(f) => {
                if let E::Closure(c) = unshared(f).kind {
                    todo.push(c);
                }
            }
            _ => {}
        },
        E::New { def, .. } => {
            if let hir::Def::Adt(a) = hir.def(*def) {
                todo.extend(a.ctor);
            }
        }
        _ => {}
    };
    for init in inits {
        walk_expr_all(init, &mut |e| read(e, &mut todo));
    }
    while let Some(d) = todo.pop() {
        if !seen.insert(d) {
            continue;
        }
        if let hir::Def::Fn(f) = hir.def(d) {
            if !velt_common::std_modules::is_std(&f.name) {
                walk_block_all(&f.body.block, &mut |e| read(e, &mut todo));
            }
        }
    }
    out
}

/// The types of what closure `c` captured, if all of it stays as it was when the function was made.
fn captured(hir: Whole<'_>, c: DefId) -> Option<Vec<TyId>> {
    let hir::Def::Fn(f) = hir.def(c) else {
        return None;
    };
    if f.captures.is_empty() {
        return None;
    }
    (f.captures.iter())
        .map(|c| {
            let l = &f.body.locals[c.inner.0 as usize];
            let stays = !l.boxed && !l.weak && !l.mutable;
            (stays && matches!(c.mode, PassMode::Copy | PassMode::Owned)).then_some(l.ty)
        })
        .collect()
}
