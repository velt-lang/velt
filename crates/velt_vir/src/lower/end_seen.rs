//! Whether a program may see when a value ends (`Cx::end_is_seen`): a `[Symbol.dispose]` runs then, or
//! a `finally` of a generator. A `spawn` lets go of no such variable before its block ends (drops.rs
//! `let_go_now`).

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::record::{self, Overview};
use super::Cx;

impl Cx<'_> {
    /// What an interface value or an `any` holds, its type doesn't say: one counts in a program with a
    /// `[Symbol.dispose]` or a generator of its own. A function does where a closure of the program
    /// captures such a value: nearly every value asked for holds a function. A promise ends no task.
    pub(super) fn end_is_seen(&mut self, t: TyId) -> bool {
        record::answer("end_is_seen", t, |o| self.find_end_is_seen(t, o))
    }

    /// May the program see the end of an object of the classes `roots` or the object types `objects`, or of
    /// what one holds? A generic class says it of no type argument: one counts as an `any` does.
    pub(super) fn end_of_any_is_seen(&mut self, roots: &[DefId], objects: &[TyId]) -> bool {
        objects.iter().any(|&t| self.end_is_seen(t))
            || record::answer("end_of_any_is_seen", (), |o| {
                roots.iter().any(|&d| match self.adt_def(d).generics {
                    0 => self.def_ends(d, o, &mut vec![]),
                    _ => self.program_has_ends(o),
                })
            })
    }

    fn find_end_is_seen(&mut self, t: TyId, o: Overview<'_>) -> bool {
        let rep = self.ph_rep(t);
        let hidden = self.program_has_ends(o);
        hidden && self.mentions_ph(rep) || self.ends_in(rep, false, o, &mut Vec::new())
    }

    /// `in_adt`: a type parameter in `t` is one of a definition whose type arguments are asked
    /// themselves. `seen`: what was asked already, and how.
    fn ends_in(
        &mut self,
        t: TyId,
        in_adt: bool,
        o: Overview<'_>,
        seen: &mut Vec<(TyId, bool)>,
    ) -> bool {
        if seen.contains(&(t, in_adt)) {
            return false;
        }
        seen.push((t, in_adt));
        match self.raw_kind(t).clone() {
            TyKind::Param(_) => !in_adt && self.program_has_ends(o),
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => {
                self.ends_in(x, in_adt, o, seen)
            }
            // With one error type for all, that a promise may be rejected with an `Error` says nothing
            // of it: the class has subclasses that hold an `any` (`SuppressedError`). What the program's
            // own hold is asked.
            TyKind::Promise(a, e) if self.hir.types().one_error == Some(e) => {
                self.ends_in(a, in_adt, o, seen) || self.own_errors_end(e, o, seen)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                self.ends_in(a, in_adt, o, seen) || self.ends_in(b, in_adt, o, seen)
            }
            TyKind::Tuple(xs) => xs.iter().any(|&x| self.ends_in(x, in_adt, o, seen)),
            TyKind::Adt(d, args) => {
                self.is_generator_obj(t)
                    || args.iter().any(|&x| self.ends_in(x, in_adt, o, seen))
                    || self.def_ends(d, o, seen)
            }
            TyKind::Dyn(..) | TyKind::Op(..) => self.program_has_ends(o),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => self.captured_ends(o),
            _ => false,
        }
    }

    /// Does an error class of the program, below `error`, have an end that is seen, or hold a value of one?
    fn own_errors_end(
        &mut self,
        error: TyId,
        o: Overview<'_>,
        seen: &mut Vec<(TyId, bool)>,
    ) -> bool {
        let TyKind::Adt(error, _) = *self.raw_kind(error) else {
            return false;
        };
        self.subclasses(error).into_iter().any(|c| {
            let a = self.adt_def(c);
            !a.name.starts_with("std/")
                && (a.dispose.is_some()
                    || (a.fields.iter()).any(|f| self.ends_in(f.ty, false, o, seen)))
        })
    }

    /// [`ends_in`](Self::ends_in) for what definition `d` holds: for a class, also those below it.
    fn def_ends(&mut self, d: DefId, o: Overview<'_>, seen: &mut Vec<(TyId, bool)>) -> bool {
        if self.no_cause(d) {
            return false;
        }
        let hir = self.hir;
        match hir.def(d) {
            hir::Def::Adt(_) => {
                let below = self.subclasses(d);
                std::iter::once(d).chain(below).any(|c| {
                    let a = self.adt_def(c);
                    !self.never_thrown(a)
                        && (a.dispose.is_some()
                            || (a.fields.iter()).any(|f| self.ends_in(f.ty, c == d, o, seen)))
                })
            }
            hir::Def::Enum(e) => (e.variants.iter())
                .flat_map(|v| v.payload.iter())
                .any(|&p| self.ends_in(p, true, o, seen)),
            _ => self.program_has_ends(o),
        }
    }

    /// Does a closure of the program capture a value whose end is seen? (One in a function captured
    /// is another closure's.)
    fn captured_ends(&mut self, o: Overview<'_>) -> bool {
        if let Some(known) = self.captured_ends {
            return known;
        }
        // Asked again on the way, of a function: that closure is asked itself.
        self.captured_ends = Some(false);
        let hir = self.hir;
        let any = hir.all_defs(o).iter().any(|d| match d {
            hir::Def::Fn(f) if !f.captures.is_empty() && !self.in_std(f) => f
                .captures
                .iter()
                .any(|c| self.ends_in(f.body.locals[c.inner.0 as usize].ty, false, o, &mut vec![])),
            _ => false,
        });
        self.captured_ends = Some(any);
        any
    }
}
