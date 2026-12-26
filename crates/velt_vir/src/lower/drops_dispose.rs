//! Whether dropping a value may run a `dispose` (`Cx::drops_dispose`).

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::Cx;

impl Cx<'_> {
    pub(super) fn find_drops_dispose(&mut self, t: TyId) -> bool {
        if let Some(&d) = self.dispose_types.get(&t) {
            return d;
        }
        // A type shared by several instances answers for all of them, through its representative.
        let rep = self.ph_rep(t);
        let d = self.mentions_ph(rep) || self.drops_dispose_in(rep, false, &mut Vec::new());
        self.dispose_types.insert(t, d);
        d
    }

    /// `in_adt`: a type parameter in `t` is one of a definition whose type arguments are asked
    /// themselves. `seen`: what was asked already, and how.
    fn drops_dispose_in(&mut self, t: TyId, in_adt: bool, seen: &mut Vec<(TyId, bool)>) -> bool {
        if seen.contains(&(t, in_adt)) {
            return false;
        }
        seen.push((t, in_adt));
        match self.raw_kind(t).clone() {
            TyKind::Param(_) => !in_adt,
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => {
                self.drops_dispose_in(x, in_adt, seen)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) => {
                self.drops_dispose_in(a, in_adt, seen) || self.drops_dispose_in(b, in_adt, seen)
            }
            TyKind::Tuple(xs) => xs.iter().any(|&x| self.drops_dispose_in(x, in_adt, seen)),
            TyKind::Adt(d, args) => {
                args.iter().any(|&x| self.drops_dispose_in(x, in_adt, seen))
                    || self.def_drops_dispose(d, seen)
            }
            TyKind::Dyn(..)
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_)
            | TyKind::Promise(..)
            | TyKind::Op(..) => true,
            _ => false,
        }
    }

    /// [`drops_dispose_in`](Self::drops_dispose_in) for what definition `d` holds.
    fn def_drops_dispose(&mut self, d: DefId, seen: &mut Vec<(TyId, bool)>) -> bool {
        if self.no_cause(d) {
            return false;
        }
        let hir = self.hir;
        match hir.def(d) {
            hir::Def::Adt(_) => {
                // A value of the class may be one of any class below it, whose own fields and hook
                // it then has. What the type parameters of one below stand for, the type asked
                // doesn't say: anything.
                let below = self.subclasses(d);
                std::iter::once(d).chain(below).any(|c| {
                    let a = self.adt_def(c);
                    a.dispose.is_some()
                        || (a.fields.iter()).any(|f| self.drops_dispose_in(f.ty, c == d, seen))
                })
            }
            hir::Def::Enum(e) => (e.variants.iter())
                .flat_map(|v| v.payload.iter())
                .any(|&p| self.drops_dispose_in(p, true, seen)),
            _ => true,
        }
    }
}
