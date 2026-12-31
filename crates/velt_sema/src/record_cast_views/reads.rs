//! The uses of a record that leave nothing holding it: its entries read and written, its keys
//! listed (`in`, `for…in`, `Object.keys`), its text, a copy of it, and `Object.assign(r, …)` as a
//! statement. Once they are over, they are as if the record had not been looked at.

use velt_common::Span;

use super::order::{Source, Var};
use super::Casts;
use crate::any_iface_sites::std_def;
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalId, TyId, TyKind};

/// `k in r`.
const IN: [&str; 2] = [
    velt_common::std_hook!(record_in),
    velt_common::std_hook!(record_in_maybe_null_proto),
];

impl Casts<'_, '_> {
    /// The records the call `e` only reads, or writes entries of: what it calls keeps none of them
    /// and gives none back. Another function of std's may hold what it is given.
    pub(super) fn read_records<'e>(&self, e: &'e Expr) -> Vec<&'e Expr> {
        let E::Call { callee, args } = &e.kind else {
            return vec![];
        };
        let read = match callee {
            Callee::Intrinsic(Intrinsic::Print | Intrinsic::PrintErr) => args.len(),
            // Is the record a view of an object? `k in r` asks where one may be.
            Callee::Intrinsic(Intrinsic::RecordViewIs) => 1,
            Callee::Def(d, _) if std_def(self.cx, *d) => match self.record_method(*d) {
                // A method that gives a record may give that one.
                Some(_) if self.may_be_record(e.ty) => usize::from(self.reads_entry(*d)),
                Some(
                    velt_common::std_key!(record_extend) | velt_common::std_key!(record_assign),
                ) => 2,
                Some(_) => 1,
                // `k in r`: the record comes second.
                None if self.is_hook(*d, &IN) => 2,
                None => usize::from(self.copies_or_writes(*d, args)),
            },
            _ => 0,
        };
        (args.iter().take(read))
            .filter(|a| self.cx.view_record(a.ty).is_some())
            .collect()
    }

    /// The variable the record `a` is read of, and where.
    pub(super) fn read_variable(&self, a: &Expr) -> Option<(Span, Var)> {
        let Source::Var(v) = self.source(a) else {
            return None;
        };
        let mut at = a;
        while let E::Call { args, .. } = &at.kind {
            at = args.first()?;
        }
        Some((at.span, v))
    }

    /// `let t = r` of a variable `r` that holds a record: `t` is another name of it, and what is done
    /// with `t` is done with `r` (`Casts::root`). The compiler makes one for `k in r`, a rest
    /// pattern and `Object.assign(r, x)`.
    pub(super) fn note_name(&mut self, t: LocalId, init: &Expr) {
        let record = self.cx.view_record(init.ty).is_some();
        if let Some((at, v)) = self.read_variable(init).filter(|_| record) {
            self.receivers.insert((self.f, at));
            self.names.insert(Var::Local(self.f, t), (v, at));
        }
    }

    /// The statement `e`, whose value nothing uses: `Object.assign(r, x)` gives `r`.
    pub(super) fn note_unused(&mut self, e: &Expr) {
        let mut value = e;
        while let E::Block(b) = &value.kind {
            let Some(v) = b.value.as_deref() else {
                return;
            };
            value = v;
        }
        if self.cx.view_record(value.ty).is_some() {
            if let Some((at, _)) = self.read_variable(value) {
                self.receivers.insert((self.f, at));
            }
        }
    }

    /// The variable the record of `v` was given to first.
    pub(super) fn root(&self, v: Var) -> Var {
        let (mut v, mut hops) = (self.var(v), 0);
        while let (Some((of, _)), true) = (self.names.get(&v), hops < 64) {
            (v, hops) = (self.var(*of), hops + 1);
        }
        v
    }

    /// Where what a `return` gives comes from: not known where it is no record (a promise an `async`
    /// function passes on).
    pub(super) fn returned_source(&self, e: &Expr) -> Source {
        match self.cx.view_record(e.ty) {
            Some(_) => self.source(e),
            None => Source::Other,
        }
    }

    /// The method of `Record` that `d`, a function of std's, is.
    pub(super) fn record_method(&self, d: DefId) -> Option<&str> {
        let (class, method) = self.std_name(d)?.rsplit_once('.')?;
        let (_, class) = class.rsplit_once("::")?;
        (class == "Record" || class.starts_with("Record<")).then_some(method)
    }

    fn std_name(&self, d: DefId) -> Option<&str> {
        match self.cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(i)) if std_def(self.cx, d) => Some(&i.name),
            _ => None,
        }
    }

    /// Is `d` the read of an entry, whose value may be a record of its own?
    fn reads_entry(&self, d: DefId) -> bool {
        let read = [
            velt_common::std_key!(record_get),
            velt_common::std_key!(record_at),
        ];
        self.record_method(d).is_some_and(|m| read.contains(&m))
    }

    /// Does `d` copy the record it is given first (`{ ...r }`), or write its text? A replacer of
    /// `JSON.stringify` gets the record itself.
    fn copies_or_writes(&self, d: DefId, args: &[Expr]) -> bool {
        let copies = [
            velt_common::std_hook!(record_from_spread),
            velt_common::std_hook!(record_from_spread_defined),
        ];
        self.is_hook(d, &copies)
            || args.len() == 1
                && self
                    .std_name(d)
                    .is_some_and(|n| n.ends_with("::JSON.stringify"))
    }

    /// Is `d` one of std's functions `hooks`?
    pub(super) fn is_hook(&self, d: DefId, hooks: &[&str]) -> bool {
        let is = |h: &&str| matches!(self.cx.std_def(h), Some(Item::Def(m)) if m == d);
        hooks.iter().any(is)
    }

    /// May a value of type `t` be a record, or anything?
    fn may_be_record(&self, t: TyId) -> bool {
        let t = self.cx.present(t);
        self.cx.view_record(t).is_some()
            || self.cx.dynamic(t).is_some()
            || matches!(self.cx.ty.kind(t), TyKind::Param(_))
    }
}
