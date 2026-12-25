//! Has the copy a cast of a record makes what was written to the record? It has where each write
//! is over before the cast, or goes to another record: two literals make two records, whichever
//! variables, functions and module constants they go through. A write of a kind not known here
//! counts as one after the cast.

use velt_common::Span;

use super::{variable, Cast, Casts};
use crate::any_iface_sites::std_def;
use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, StmtKind as S, TyId, TyKind,
};

/// The function the constants' initializers are taken to be in: no program's.
pub(super) const CONSTANTS: DefId = DefId(u32::MAX);
/// The one the fields' defaults are, which run for each object.
pub(super) const FIELDS: DefId = DefId(u32::MAX - 1);

/// Where a record comes from.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Source {
    Var(Var),
    /// What a call of this function returns.
    Call(DefId),
    /// A literal, there.
    New(Span),
    Other,
}

/// A variable of a function, or of a module.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Var {
    Local(DefId, LocalId),
    Global(DefId),
}

/// A call that is given a record first, as a write to one is.
pub(super) struct RecordCall {
    pub(super) at: Span,
    pub(super) f: DefId,
    pub(super) of: Source,
}

impl Casts<'_, '_> {
    /// Where the record `e` comes from.
    pub(super) fn source(&self, e: &Expr) -> Source {
        if made_there(e) || self.shaped_literal(e) {
            return Source::New(e.span);
        }
        match (variable(e), global(e), &e.kind) {
            (Some(l), ..) => Source::Var(Var::Local(self.f, l)),
            (_, Some(d), _) => Source::Var(Var::Global(d)),
            (
                ..,
                E::Call {
                    callee: Callee::Def(d, _),
                    ..
                },
            ) if !std_def(self.cx, *d) => Source::Call(*d),
            _ => Source::Other,
        }
    }

    /// Is `e` a literal with a static shape (`body/expr/record_shaped.rs`), which std makes?
    fn shaped_literal(&self, e: &Expr) -> bool {
        let E::Call {
            callee: Callee::Def(d, _),
            ..
        } = &e.kind
        else {
            return false;
        };
        let made = velt_common::std_hook!(record_shaped_new);
        matches!(self.cx.std_def(made), Some(Item::Def(m)) if m == *d)
    }

    pub(super) fn var(&self, v: Var) -> Var {
        match v {
            Var::Local(f, l) => {
                let (f, l) = self.declared((f, l));
                Var::Local(f, l)
            }
            v => v,
        }
    }

    /// The literal that makes each record of `s`: the variable it is given to, or itself. Two of
    /// them make two records. `None`: not known.
    pub(super) fn literal(&self, s: Source, hops: u32) -> Option<Source> {
        match s {
            Source::New(_) => Some(s),
            Source::Var(v) => {
                let v = self.var(v);
                let (_, from) = *self.given.get(&v)?;
                if self.assigned.iter().any(|a| self.var(*a) == v) {
                    return None;
                }
                match from {
                    Source::New(_) => Some(Source::Var(v)),
                    from => self.literal(from, hops.checked_sub(1)?),
                }
            }
            Source::Call(d) => {
                let hops = hops.checked_sub(1)?;
                let mut all = self
                    .returned
                    .get(&d)?
                    .iter()
                    .map(|s| self.literal(*s, hops));
                let first = all.next()??;
                all.all(|s| s == Some(first)).then_some(first)
            }
            Source::Other => None,
        }
    }

    /// Is the write `w` over before anything but its function's reads and writes of entries has
    /// the record, a new one there?
    pub(super) fn before_shared(&self, w: &RecordCall) -> bool {
        let Source::Var(v) = w.of else {
            return false;
        };
        let v = self.var(v);
        let (Var::Local(f, _), Some(Source::Var(own))) = (v, self.literal(w.of, 0)) else {
            return false;
        };
        let Some((made, _)) = self.given.get(&v).filter(|_| own == v && f == w.f) else {
            return false;
        };
        let holds = |l: Span, s: Span| l.lo <= s.lo && s.hi <= l.hi;
        self.shared.iter().filter(|u| self.var(u.0) == v).all(|u| {
            let again = self
                .loops
                .iter()
                .any(|&(lf, l)| lf == f && holds(l, w.at) && holds(l, u.2) && !holds(l, *made));
            u.1 == f && u.2.file == w.at.file && w.at.hi <= u.2.lo && !again
        })
    }

    /// Has the copy `c` makes what the write to a record at `at` wrote, or is that write to
    /// another record? It has where the write is over before the record is shared, or before the
    /// cast in each run of the statements they are in.
    pub(super) fn over_before(&self, cx: &Ctx, at: Span, c: &Cast) -> bool {
        let Some(w) = self.calls.iter().find(|w| w.at == at) else {
            return false;
        };
        if self.defines {
            return false;
        }
        if self.before_shared(w) {
            return true;
        }
        let literal = |s| self.literal(s, 8);
        if let (Some(a), Some(b)) = (literal(w.of), literal(c.of)) {
            if a != b {
                return true;
            }
        }
        // The program's or a module's top-level statements (`velt_syntax::is_script_main`), and
        // the initializers of its constants.
        let once = |f: DefId| {
            f == CONSTANTS
                || matches!(cx.info.get(f.0 as usize), Some(DefInfo::Fn(i)) if {
                    let name = i.name.rsplit("::").next().unwrap_or("");
                    let made = i.name_span.lo == i.name_span.hi;
                    made && ["main", velt_syntax::SCRIPT_MAIN].contains(&name)
                })
        };
        if w.f != c.f && !(once(w.f) && once(c.f)) {
            return self.read_undisturbed(c);
        }
        let within = |l: &(DefId, Span), s: Span| l.0 == w.f && l.1.lo <= s.lo && s.hi <= l.1.hi;
        let own = w.of == c.of && matches!(literal(w.of), Some(Source::Var(_)));
        w.at.file == c.at.file
            && w.at.hi <= c.at.lo
            && !(self.loops.iter()).any(|l| within(l, w.at) && within(l, c.at))
            && (once(c.f) || own)
    }

    /// Are the fields of `c`'s result all that is read of it, in a function during which no other
    /// code of the program runs? Then no other function writes to the record meanwhile.
    pub(super) fn read_undisturbed(&self, c: &Cast) -> bool {
        let kept = |(at, (held, _)): (&(DefId, LocalId), &(Cast, Option<TyId>))| {
            (held.at == c.at).then(|| !self.whole.contains(at))
        };
        let read = self.once.contains(&c.at) || self.locals.iter().find_map(kept) == Some(true);
        read && !self.busy.contains(&c.f)
    }

    /// Notes the uses of a variable's record (`shared`, `receivers`).
    pub(super) fn note_shared(&mut self, e: &Expr) {
        let var = match &e.kind {
            E::Call { args, .. } => {
                // The record whose entry is read or written.
                let of = args.first().filter(|a| self.cx.view_record(a.ty).is_some());
                if let Some(a) = of.filter(|_| self.entry_method(e)) {
                    self.receivers.insert((self.f, a.span));
                }
                return;
            }
            E::Closure(c) => {
                if let Some(Def::Fn(f)) = &self.cx.defs[c.0 as usize] {
                    let outer = f.captures.iter().map(|k| Var::Local(self.f, k.outer));
                    self.shared.extend(outer.map(|v| (v, self.f, e.span)));
                }
                return;
            }
            E::Local(l, _) => Var::Local(self.f, *l),
            E::Global(d) => Var::Global(*d),
            _ => return,
        };
        let record = self.cx.view_record(e.ty).is_some();
        if record && !self.receivers.contains(&(self.f, e.span)) {
            self.shared.push((var, self.f, e.span));
        }
    }

    /// The method of `Record` `e` calls.
    fn record_method<'e>(&'e self, e: &Expr) -> Option<&'e str> {
        let E::Call {
            callee: Callee::Def(d, _),
            ..
        } = &e.kind
        else {
            return None;
        };
        let Some(DefInfo::Fn(i)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        let (class, method) = i.name.rsplit_once('.')?;
        (std_def(self.cx, *d) && class.ends_with("::Record")).then_some(method)
    }

    /// Is `e` a read, a write or a delete of an entry of a record? What another function of std's is
    /// given may hold it.
    fn entry_method(&self, e: &Expr) -> bool {
        self.record_method(e).is_some_and(|m| {
            [
                velt_common::std_key!(record_get),
                velt_common::std_key!(record_at),
                velt_common::std_key!(record_set),
                velt_common::std_key!(record_delete),
            ]
            .contains(&m)
        })
    }

    /// Notes a call that defines a property on a record: its reads and writes may run code of the
    /// program then (`defines`).
    pub(super) fn note_defined(&mut self, e: &Expr) {
        self.defines |= self
            .record_method(e)
            .is_some_and(|m| m.contains("recordDefine"));
    }

    /// May code of the program run in the call `callee(args)`: any but of std's functions on
    /// primitives and records?
    pub(super) fn runs_program(&self, callee: &Callee, args: &[Expr]) -> bool {
        let plain = |a: &Expr| {
            let t = self.cx.ty.opt_payload(a.ty).unwrap_or(a.ty);
            let primitive = matches!(
                self.cx.ty.kind(t),
                TyKind::Str | TyKind::Bool | TyKind::Float(_) | TyKind::Int(_) | TyKind::Literal(_)
            );
            primitive || self.cx.view_record(t).is_some()
        };
        match callee {
            Callee::Intrinsic(Intrinsic::AnyTo | Intrinsic::Share) => false,
            Callee::Def(d, _) => !std_def(self.cx, *d) || !args.iter().all(plain),
            _ => true,
        }
    }
}

/// The module variable `e` reads.
pub(super) fn global(e: &Expr) -> Option<DefId> {
    match &e.kind {
        E::Global(d) => Some(*d),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => global(args.first()?),
        _ => None,
    }
}

/// Is `e` an object made there: `new`, or a literal's block, whose value is the variable it gives
/// the new object to?
pub(super) fn made_there(e: &Expr) -> bool {
    match &e.kind {
        E::New { .. } => true,
        E::Block(b) => {
            let l = b.value.as_ref().and_then(|v| variable(v));
            b.stmts.iter().any(|s| match &s.kind {
                S::Let {
                    local,
                    init: Some(init),
                } => Some(*local) == l && matches!(init.kind, E::New { .. }),
                _ => false,
            })
        }
        _ => false,
    }
}
