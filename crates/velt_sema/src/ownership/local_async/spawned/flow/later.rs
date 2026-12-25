//! The changes a body makes to a value after it handed a copy of it over, and the reads that miss
//! them, for [`super::super::handed_over`].

use velt_common::Span;

use crate::hir::LocalId;

use super::super::touched::{Into, ELEMENT};
use super::super::Whose;
use super::{meet, Access, Ask, Flow, Node, Walk, START};

/// A change of a part of a value.
pub(in super::super) struct Later {
    at: Node,
    pub fields: Vec<String>,
    /// By a library's method, which changes the array or `Map` at `fields` itself.
    pub method: bool,
    /// It only adds to what is there.
    adds: bool,
    pub span: Span,
}

impl Flow {
    /// The changes of `v`; `ask`: the parts a method is certain to change.
    pub fn changes_of(
        &self,
        v: Whose,
        ask: &mut dyn FnMut(Into) -> Vec<Vec<String>>,
    ) -> Vec<Later> {
        let mut out = vec![];
        for (w, a, adds) in &self.stores {
            if let Some(fields) = self.from(v, *w, &a.fields) {
                let (at, method, span) = (a.at, a.method, a.span);
                out.push(Later {
                    at,
                    fields,
                    method,
                    adds: *adds,
                    span,
                });
            }
        }
        for (w, list) in &self.reads {
            for a in list.iter().filter(|a| a.method) {
                let (Some(into), Some(p)) = (a.into, self.from(v, *w, &a.fields)) else {
                    continue;
                };
                for more in ask(into) {
                    out.push(Later {
                        at: a.at,
                        fields: p.iter().cloned().chain(more).collect(),
                        method: false,
                        adds: false,
                        span: a.span,
                    });
                }
            }
        }
        out.sort_by_key(|x| x.at);
        out
    }

    /// Is the change `c` of `v`, one of `all`, certain to follow the call at `at`, of the same value,
    /// and not to be taken back by another?
    pub fn follows(&self, v: Whose, at: Span, c: &Later, all: &[Later]) -> bool {
        let Some(call) = self.calls.get(&at) else {
            return false;
        };
        // An array a method changes may be another one too.
        let above = |w: &Access| {
            let holds = w.fields.len() < c.fields.len() + usize::from(c.method);
            holds && w.meets(&c.fields)
        };
        let written: Vec<Node> = (self.writes.get(&v).into_iter().flatten())
            .filter(|(w, _)| above(w))
            .map(|(w, _)| w.at)
            .collect();
        let seen = self.reached(call.at, &[]);
        let same = || (all.iter()).filter(|x| seen[x.at] && meet(&x.fields, &c.fields));
        let back = same().count() > 1 && same().any(|x| !x.adds);
        seen[c.at] && !back && self.certain(call.at, c.at, &written, &[])
    }

    /// May the change `c` come before the body waits for anything after the call at `at`?
    pub fn at_once(&self, at: Span, c: &Later) -> bool {
        let waits: Vec<Node> = self.awaits.iter().map(|a| a.0).collect();
        let call = self.calls.get(&at);
        call.is_some_and(|x| self.reached(x.at, &waits)[c.at])
    }

    /// Does the change `c` come only while the task the call at `at` started runs: the body awaits it
    /// somewhere, and `c` is before that?
    pub fn before_it_ends(&self, at: Span, c: &Later) -> bool {
        self.calls.get(&at).is_some_and(|x| {
            let done = self.settled(x);
            let after = self.walk(Walk {
                from: &done,
                stop: &[x.at],
                cut: &[],
            });
            !done.is_empty() && self.reached(x.at, &done)[c.at] && !after[c.at]
        })
    }

    /// The nodes on the ways on from `n`, up to `stop`.
    fn reached(&self, n: Node, stop: &[Node]) -> Vec<bool> {
        let stop: Vec<Node> = stop.iter().copied().chain([n]).collect();
        self.walk(Walk {
            from: &self.next[n],
            stop: &stop,
            cut: &[],
        })
    }

    /// Is `fields` of the parameter or capture `v` certain to be read once the body has waited for
    /// something, and never set by it?
    pub fn reads_late(&self, v: Whose, fields: &[String], ask: Ask) -> bool {
        let waits: Vec<Node> = self.awaits.iter().map(|a| a.0).collect();
        let soon = self.walk(Walk {
            from: &[START],
            stop: &waits,
            cut: &[],
        });
        self.reads_in(v, fields, ask, |f, r| !soon[r] && f.runs(r))
    }

    /// Is `fields` of `v` asked in the condition of a loop that waits in each turn
    /// (`while (!st.stop) { await …; }`), and never set by the body?
    pub fn polls(&self, v: Whose, fields: &[String], ask: Ask) -> bool {
        self.reads_in(v, fields, ask, |f, r| {
            f.loops.iter().any(|l| {
                let waits = f.awaits.iter().any(|a| l.has(a.0));
                waits && l.from <= r && r <= l.body.0 && f.runs(r)
            })
        })
    }

    fn reads_in(
        &self,
        v: Whose,
        fields: &[String],
        ask: Ask,
        there: impl Fn(&Flow, Node) -> bool,
    ) -> bool {
        if !self.written(v, fields, ask).is_empty() {
            return false;
        }
        (self.reads.get(&v).into_iter().flatten()).any(|r| {
            let named = r.meets(fields) && !r.fields.iter().any(|f| f == ELEMENT);
            named && there(self, r.at) && r.touch(fields, ask).reads
        })
    }

    /// Is a part of what `v` had at `fields` certain to be read after the change `c`?
    pub fn used_after(&self, v: Whose, fields: &[String], c: &Later, ask: Ask) -> bool {
        let seen = self.reached(c.at, &[]);
        let written: Vec<Node> = (self.writes.get(&v).into_iter().flatten())
            .filter(|(w, _)| w.sets(fields))
            .map(|(w, _)| w.at)
            .collect();
        (self.reads.get(&v).into_iter().flatten()).any(|r| {
            r.meets(fields)
                && seen[r.at]
                && r.touch(&[], ask).reads
                && self.certain(c.at, r.at, &written, &[])
        })
    }

    /// May one of the calls at `at`, or a call it isn't known what it does with `v`, come after the
    /// change `c`, in a later turn of a loop too?
    pub fn may_call_after(&self, v: Whose, c: &Later, at: &[Span]) -> bool {
        let seen = self.reached(c.at, &[]);
        let calls = at.iter().filter_map(|s| self.calls.get(s));
        let unknown = self.unknown.get(&v).into_iter().flatten();
        calls
            .map(|x| x.at)
            .chain(unknown.map(|u| u.at))
            .any(|n| seen[n])
    }

    /// Is `l` the name of a part of another value?
    pub fn is_part(&self, l: LocalId) -> bool {
        self.parts.contains_key(&l)
    }

    /// Does the body read `fields` of `v`, itself or by what it gives it to?
    pub fn reads_part(&self, v: Whose, fields: &[String], ask: Ask) -> bool {
        (self.reads.get(&v).into_iter().flatten())
            .any(|r| r.meets(fields) && r.touch(fields, ask).reads)
    }

    /// Is `v`, which the body only changes and reads fields of, read nowhere after the changes `all`,
    /// and by no other name?
    pub fn unread_after(&self, v: Whose, all: &[Later]) -> bool {
        if self.parts.values().any(|(w, _)| *w == v) || self.unknown.contains_key(&v) {
            return false;
        }
        (self.reads.get(&v).into_iter().flatten()).all(|r| {
            let own = |c: &Later| c.at == r.at || c.span == r.span;
            let given = r.fields.is_empty() && !r.method;
            all.iter().any(own) || !given && all.iter().all(|c| !self.reached(c.at, &[])[r.at])
        })
    }
}
