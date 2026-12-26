//! What std's or lowering's own code runs for whoever asks (`run_by_std`): getters, what writes a
//! text, and a proxy's traps. Does the program have a proxy whose handler has a trap? With an empty handler alone no read of a
//! proxy throws, though std's own code that runs the traps of any handler may.

use velt_common::std_hooks::{hook_index, HOOKS};
use velt_sema::hir::{self, Def, DefId, TyId, TyKind};

use super::solve::{is_std, Node, Solver};
use super::types::{alike, fill, Binds};
use super::{may_throw, Made};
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

    /// The members std or lowering's own code runs for whoever asks: the getters an `any` can hold
    /// (any_threw.rs `getter_catches`) and what writes an object's text (hooks.rs). With an error
    /// type of its own for each function, what one throws ends the program.
    pub(super) fn run_by_std(&mut self) {
        if self.p.types.one_error.is_none() {
            return;
        }
        // (std's views of the program's objects are proxies too, with their accessors for traps.)
        self.trapped = self.proxies && (!self.views.is_empty() || self.has_trap(&[]));
        self.out.trapped = self.trapped;
        for (d, ms) in self.p.dyn_members.iter().flatten() {
            // A proxy's methods run its traps.
            let proxy = matches!(self.p.def(*d), Def::Adt(a) if a.name == PRELUDE_PROXY);
            for m in ms {
                use hir::DynMemberKind::{Getter, Setter};
                if proxy && self.trapped || matches!(m.kind, Getter | Setter) {
                    self.runs(m.def, Node::Getter);
                }
            }
        }
        let any_text =
            [hook_index::any_string, hook_index::any_concat_text].map(|h| HOOKS[h].qualified());
        for (i, def) in self.p.defs.iter().enumerate() {
            let texts = |f: &hir::FnDef| {
                let name = f.name.rsplit('.').next().unwrap_or_default();
                name == "toString" || name == "valueOf" || name.contains("toPrimitive")
            };
            if matches!(def, Def::Fn(f) if f.self_ty.is_some() && texts(f)) {
                self.runs(DefId(i as u32), Node::Text);
            }
            // An object in a list, or one with a `toPrimitive`, is written as an `any` holding it.
            if matches!(def, Def::Fn(f) if any_text.contains(&f.name)) {
                self.runs(DefId(i as u32), Node::Text);
            }
        }
    }

    /// `n` runs `d`, at whatever type arguments.
    fn runs(&mut self, d: DefId, n: Node) {
        self.edge(Node::Fn(d), n);
        for t in self.by.get(&Node::Fn(d)).cloned().unwrap_or_default() {
            let t = fill(self.types, t, &vec![]);
            if may_throw(self.types, t) {
                self.value(t, 0);
                self.edge(Node::Value(t), n);
            }
        }
    }
}
