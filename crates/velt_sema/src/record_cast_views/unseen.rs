//! May the program look at a record after a cast of it? A copy a cast makes can be told from the
//! record only then. It can't where the record is made in the cast itself (`{ ...env }`,
//! `Object.fromEntries(..)`, `JSON.parse(..)`, a call of a function that gives a new one), nor
//! where it is a variable's that is used for nothing but to fill it, before the cast.

use velt_common::Span;

use super::order::{Source, Var};
use super::{variable, Cast, Casts};
use crate::any_iface_sites::std_def;
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, StmtKind as S};

/// How many variables or conversions a new record is followed through in one expression.
pub(super) const STEPS: u32 = 8;

impl Casts<'_, '_> {
    /// Can nothing look at the record cast at `c` after the cast?
    pub(super) fn unseen(&self, c: &Cast) -> bool {
        // An accessor on a record may keep it.
        !self.defines
            && match c.of {
                Source::New(_) => true,
                Source::Call(_) | Source::Arrow(_) => self.is_new(c.of),
                Source::Var(v) => self.only_filled(self.var(v), c),
                Source::Other => false,
            }
    }

    /// Does `e` make a record that nothing else has: a literal, or a function of std's that gives a
    /// new one?
    pub(super) fn new_record(&self, e: &Expr, steps: u32) -> bool {
        let Some(steps) = steps.checked_sub(1) else {
            return false;
        };
        match &e.kind {
            E::New { .. } => true,
            // `{ let t = new Record(); t.a = ..; t }`
            E::Block(b) => {
                let l = b.value.as_ref().and_then(|v| variable(v));
                l.is_some()
                    && b.stmts.iter().any(|s| match &s.kind {
                        S::Let {
                            local,
                            init: Some(init),
                        } => Some(*local) == l && self.new_record(init, steps),
                        _ => false,
                    })
            }
            E::ToDyn { expr: x, .. } | E::WrapSome(x) | E::UnwrapSome(x, _) => {
                self.new_record(x, steps)
            }
            // What `JSON.parse` gives, as the record type it is given to.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args,
            } => matches!(args.as_slice(), [x] if self.new_record(x, steps)),
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } => self.gives_new(*d),
            _ => false,
        }
    }

    /// Is `d` a function of std's whose result is new at each call?
    fn gives_new(&self, d: DefId) -> bool {
        const NEW: [&str; 2] = ["::Object.fromEntries", "::JSON.parse"];
        let made = [
            velt_common::std_hook!(json_parse_from_context),
            velt_common::std_hook!(record_shaped_new),
            velt_common::std_hook!(record_from_spread),
            velt_common::std_hook!(record_from_spread_defined),
        ];
        if !std_def(self.cx, d) {
            return false;
        }
        let hook = |h: &str| matches!(self.cx.std_def(h), Some(Item::Def(m)) if m == d);
        let name = match self.cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(i)) => i.name.as_str(),
            _ => "",
        };
        made.into_iter().any(hook) || NEW.iter().any(|n| name.ends_with(n))
    }

    /// Is `s` such a record, or what a function gives that returns one?
    fn is_new(&self, s: Source) -> bool {
        match s {
            Source::New(_) => true,
            Source::Call(d) => self.returns_new(d),
            Source::Arrow(v) => self.arrow(v).is_some_and(|d| self.returns_new(d)),
            _ => false,
        }
    }

    /// Does each `return` of `d` give a record that nothing else has: one made there, or its
    /// variable's, which it uses for nothing but to fill it?
    fn returns_new(&self, d: DefId) -> bool {
        let asked = self.by.returns_new.borrow().get(&d).copied();
        if let Some(known) = asked {
            // A function that returns what it gives itself: not known.
            return known.unwrap_or(false);
        }
        self.by.returns_new.borrow_mut().insert(d, None);
        let all = self.returned.get(&d).map_or(&[][..], Vec::as_slice);
        let new = !all.is_empty()
            && all.iter().all(|&(s, _)| match s {
                Source::Var(v) => {
                    let v = self.var(v);
                    let returned = |u: &(DefId, Span)| {
                        u.0 == d && all.iter().any(|r| r.0 == s && holds(r.1, u.1))
                    };
                    self.own_record(v, d).is_some() && self.uses(v).iter().all(returned)
                }
                s => self.is_new(s),
            });
        self.by.returns_new.borrow_mut().insert(d, Some(new));
        new
    }

    /// Where the variable `v` of the function `f` is given the record it holds for good, a new one.
    fn own_record(&self, v: Var, f: DefId) -> Option<Span> {
        let own = matches!(v, Var::Local(g, _) if g == f) && !self.by.assigned.contains(&v);
        let (at, from) = *self.given.get(&v).filter(|_| own)?;
        self.is_new(from).then_some(at)
    }

    fn uses(&self, v: Var) -> &[(DefId, Span)] {
        self.by.shared.get(&v).map_or(&[], Vec::as_slice)
    }

    /// Is the cast `c` of `v`'s record the only use of the record itself, a new one of that
    /// function's, and are its entries read and written before it in each run?
    fn only_filled(&self, v: Var, c: &Cast) -> bool {
        let Some(made) = self.own_record(v, c.f) else {
            return false;
        };
        let before = |&(f, at): &(DefId, Span)| {
            f == c.f && at.file == c.at.file && at.hi <= c.at.lo || holds(c.at, at)
        };
        let entries = self.by.entries.get(&v).map_or(&[][..], Vec::as_slice);
        let loops = self.by.loops.get(&c.f).map_or(&[][..], Vec::as_slice);
        self.uses(v).iter().all(|u| u.0 == c.f && holds(c.at, u.1))
            && entries.iter().all(before)
            && !loops.iter().any(|&l| holds(l, c.at) && !holds(l, made))
    }
}

/// Is `part` within `whole`?
pub(super) fn holds(whole: Span, part: Span) -> bool {
    whole.file == part.file && whole.lo <= part.lo && part.hi <= whole.hi
}
