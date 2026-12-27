//! Which drops may run code of the program's: a `[Symbol.dispose]`, or a `finally` of a generator
//! that a drop closes. Such code may read or change the container the value is dropped from
//! (`array/clear.rs`).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, TyId, TyKind};

use super::Cx;
use crate::lower::record::Overview;

impl Cx<'_> {
    /// Does a drop of a value of `t` run no code of the program's: no class (a `[Symbol.dispose]`
    /// may be anywhere below one), function value, interface or dynamic value, only strings,
    /// numbers and the tuples, arrays, options and plain object types of them (a tuple view's
    /// object, which its drop releases, runs none either)?
    pub(super) fn drop_runs_no_code(&mut self, t: TyId) -> bool {
        self.drop_runs_no_code_in(t, &mut vec![])
    }

    /// May a drop of a value of `t` run a `[Symbol.dispose]` of the program's, or one of the
    /// standard library's that calls a function it holds (a `DisposableStack`'s), or a `finally` of
    /// a generator of the program's? Such code may read or change the container the value is
    /// dropped from.
    pub(super) fn drop_may_dispose(&mut self, t: TyId) -> bool {
        super::record::answer("drop_may_dispose", t, |o| self.find_drop_may_dispose(t, o))
    }

    fn find_drop_may_dispose(&mut self, t: TyId, o: Overview<'_>) -> bool {
        if !self.needs_drop(t) {
            return false;
        }
        if !self.program_has_ends(o) || self.drop_runs_no_code(t) {
            return false;
        }
        // In code shared by several types, one answer has to do for all of them.
        if self.mentions_ph(t) {
            return true;
        }
        if let Some(&r) = self.reaches_dispose_memo.get(&t) {
            return r;
        }
        let r = self.reaches_dispose(t);
        self.reaches_dispose_memo.insert(t, r);
        r
    }

    /// Does a value of `t` hold one with a dispose that counts, at any depth? A function, an
    /// interface value, an `any` and a promise may hold anything, and so may a class that a
    /// generic class extends. A type argument counts as held: std keeps some values in memory no
    /// field's type tells of.
    fn reaches_dispose(&mut self, t: TyId) -> bool {
        let (mut seen, mut todo) = (FxHashSet::default(), vec![t]);
        while let Some(t) = todo.pop() {
            if !self.needs_drop(t) || !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::Dyn(..)
                | TyKind::Closure(_)
                | TyKind::FnPtr { .. }
                | TyKind::Promise(..) => return true,
                TyKind::Array(e) | TyKind::Shared(e) => todo.push(e),
                TyKind::Map(k, v) => todo.extend([k, v]),
                TyKind::Adt(d, args) => {
                    if self.is_generator_obj(t) || self.disposes(d) {
                        return true;
                    }
                    let parts = match self.is_class(t) {
                        true => self.class_family_fields(t),
                        false => Some(self.part_types(t)),
                    };
                    let Some(parts) = parts else { return true };
                    todo.extend(parts);
                    todo.extend(args);
                }
                _ => {
                    let parts = self.part_types(t);
                    todo.extend(parts);
                }
            }
        }
        false
    }

    /// Has definition `d` a dispose that may look at a container: one of the program's, or a
    /// `DisposableStack`'s?
    fn disposes(&self, d: hir::DefId) -> bool {
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return false;
        };
        let Some(m) = a.dispose.filter(|_| !a.absent) else {
            return false;
        };
        let std = match self.hir.def(m) {
            hir::Def::Fn(f) => self.in_std(f),
            _ => false,
        };
        !std || a.name.ends_with("DisposableStack")
    }

    pub(super) fn in_std(&self, f: &hir::FnDef) -> bool {
        (self.locs.as_ref()).is_some_and(|l| l.is_std(f.span))
    }

    /// [`program_has_dispose`](Self::program_has_dispose), asked once.
    pub(super) fn program_has_ends(&mut self, o: Overview<'_>) -> bool {
        match self.program_disposes {
            Some(any) => any,
            None => {
                let any = self.program_has_dispose(o);
                self.program_disposes = Some(any);
                any
            }
        }
    }

    /// Has the program a class or struct whose drop runs such code, or a generator?
    fn program_has_dispose(&self, o: Overview<'_>) -> bool {
        (self.hir.all_defs(o).iter().enumerate()).any(|(i, d)| match d {
            hir::Def::Adt(_) => self.disposes(hir::DefId(i as u32)),
            hir::Def::Fn(f) => f.is_generator && !self.in_std(f),
            _ => false,
        })
    }

    fn drop_runs_no_code_in(&mut self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        let t = self.ph_rep(t);
        if !self.needs_drop(t) || seen.contains(&t) {
            return true;
        }
        seen.push(t);
        match self.kind(t) {
            TyKind::Str => true,
            TyKind::Array(e) if !self.array_view(t) => self.drop_runs_no_code_in(e, seen),
            TyKind::Tuple(_) | TyKind::Option(..) | TyKind::Result(..) => {
                let parts = self.part_types(t);
                parts
                    .into_iter()
                    .all(|p| self.drop_runs_no_code_in(p, seen))
            }
            TyKind::Adt(d, _) if !self.is_class(t) && self.dispose_of(d).is_none() => {
                let parts = self.part_types(t);
                parts
                    .into_iter()
                    .all(|p| self.drop_runs_no_code_in(p, seen))
            }
            _ => false,
        }
    }
}
