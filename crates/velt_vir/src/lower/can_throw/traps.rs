//! Does the program have a proxy whose handler has a trap? With an empty handler alone no read of a
//! proxy throws, though std's own code that runs the traps of any handler may.

use velt_sema::hir::{Def, TyId, TyKind};

use super::solve::{is_std, Solver};
use super::types::{alike, fill, Binds};
use super::Made;
use crate::lower::any_proxy::PRELUDE_PROXY;

impl Solver<'_, '_> {
    /// May a handler of the program have a trap: does it make a function of the type of one, or a
    /// proxy of a handler that is an `any`? (std's own functions of those types run them.) `named`: one
    /// of these alone, any where empty.
    pub(super) fn has_trap(&mut self, named: &[&str]) -> bool {
        if self.any_handler {
            return true;
        }
        let p = self.p;
        let fields = |t: TyId| match p.types.kind(t) {
            TyKind::Adt(d, args) => match p.def(*d) {
                Def::Adt(a) => Some((&a.fields, args)),
                _ => None,
            },
            _ => None,
        };
        let proxy = p.defs.iter().find_map(|d| match d {
            Def::Adt(a) if !a.absent && a.name == PRELUDE_PROXY => Some(a),
            _ => None,
        });
        let handler = proxy.and_then(|a| a.fields.iter().find(|f| f.name == "#handler"));
        let Some((traps, args)) = handler.and_then(|f| fields(f.ty)) else {
            return true;
        };
        let binds: Binds = args.iter().map(|&t| Some(t)).collect();
        let named = |n: &str| named.is_empty() || named.contains(&n);
        for f in traps.iter().filter(|f| named(&f.name)) {
            let mut t = fill(self.types, f.ty, &binds);
            while let TyKind::Option(x, _) = *self.types.kind(t) {
                t = x;
            }
            let own = |m: &Made| matches!(p.def(m.of), Def::Fn(f) if !is_std(&f.name));
            let types = &*self.types;
            if (self.out.made.iter()).any(|m| own(m) && alike(p, types, m.ty, t, &mut vec![])) {
                return true;
            }
        }
        false
    }
}
