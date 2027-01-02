//! The changes a body makes to a value after it handed a copy of it over, and the reads that miss
//! them, for [`super::super::handed_over`].

use velt_common::Span;

use crate::hir::{DefId, LocalId};

use super::super::keys::{Entries, Key};
use super::super::touched::{Into, ELEMENT, LENGTH};
use super::super::Whose;
use super::{meet, Access, Ask, At, Flow, Loop, Node, Walk, START};

/// A change of a part of a value.
pub(in super::super) struct Later {
    at: Node,
    pub fields: Vec<String>,
    /// By a library's method, which changes the array or `Map` at `fields` itself.
    pub method: bool,
    /// Of one by a method: it changes how many elements the array has.
    pub length: bool,
    /// Of one by a method: what it may do to a `Map` or a `Set`. Whether a copy differs isn't known.
    pub entries: Option<(Entries, Key)>,
    /// It only adds to what is there.
    adds: bool,
    /// It may give the part the value it has.
    pub same: bool,
    pub span: Span,
}

impl Flow {
    /// The changes of `v`; `ask`: the parts a method is certain to change.
    pub fn changes_of(
        &self,
        v: Whose,
        ask: &mut dyn FnMut(Into) -> Vec<(Vec<String>, bool)>,
    ) -> Vec<Later> {
        let mut out = vec![];
        for (w, a, adds) in &self.stores {
            if let Some(fields) = self.from(v, *w, &a.fields) {
                let (at, method, span) = (a.at, a.method, a.span);
                out.push(Later {
                    at,
                    fields,
                    method,
                    length: self.lengths.contains(&span),
                    entries: self.entries.get(&span).cloned(),
                    adds: *adds,
                    same: self.same.contains(&span),
                    span,
                });
            }
        }
        for (w, list) in &self.reads {
            for a in list.iter().filter(|a| a.method) {
                let (Some(into), Some(p)) = (a.into, self.from(v, *w, &a.fields)) else {
                    continue;
                };
                for (more, same) in ask(into) {
                    out.push(Later {
                        at: a.at,
                        fields: p.iter().cloned().chain(more).collect(),
                        method: false,
                        length: false,
                        entries: None,
                        adds: false,
                        same,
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
        let adds = |x: &Later| x.adds || matches!(x.entries, Some((Entries::Given, _)));
        let back = same().count() > 1 && same().any(|x| !adds(x));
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

    /// The one assignment of `v` itself that may come after the call at `at`, where it is certain to.
    pub fn assigned_after(&self, v: Whose, at: Span) -> Option<Later> {
        let call = self.calls.get(&at)?;
        let seen = self.reached(call.at, &[]);
        let writes = self.writes.get(&v).into_iter().flatten();
        let mut after = writes.filter(|(w, _)| w.fields.is_empty() && seen[w.at]);
        let (w, declared) = after.next()?;
        let one = !declared && after.next().is_none();
        (one && self.certain(call.at, w.at, &[], &[])).then(|| Later {
            at: w.at,
            fields: vec![],
            method: false,
            length: false,
            entries: None,
            adds: false,
            same: false,
            span: w.span,
        })
    }

    /// The closures of the tasks certain to be started after the change `c` with what the call at
    /// `at` installed.
    pub fn started_after(&self, at: Span, c: &Later) -> Vec<DefId> {
        let on = &self.next[c.at];
        let given = self.calls.get(&at).map(|x| x.given.as_slice());
        let given = given.unwrap_or_default();
        (self.on_workers.iter())
            .filter(|(l, (_, held), n)| {
                let other = self.reassigned(*l) || held.is_some_and(|x| self.reassigned(x));
                given.contains(l) && !other && !on.is_empty() && self.always(on, &[], *n, &[])
            })
            .map(|x| x.1 .0)
            .collect()
    }

    /// The closures of all tasks started with what the call at `at` installed.
    pub fn started_with(&self, at: Span) -> Vec<DefId> {
        let given = self.calls.get(&at).map(|x| x.given.as_slice());
        let given = given.unwrap_or_default();
        let on = self.on_workers.iter().filter(|x| given.contains(&x.0));
        on.map(|x| x.1 .0).collect()
    }

    /// The closure `l` holds: the one it is declared with, where it gets no other.
    pub fn held_closure(&self, l: LocalId) -> Option<DefId> {
        let k = self.closures.get(&l).copied()?;
        (!self.reassigned(l)).then_some(k)
    }

    /// Is the function in `l` certain to be called; `late`: once the body has waited for something?
    pub fn calls_held(&self, l: LocalId, late: bool) -> bool {
        let soon = match late {
            true => self.soon(),
            false => vec![],
        };
        let there = |n: Node| !soon.get(n).copied().unwrap_or(false) && self.runs(n);
        (self.called.iter()).any(|(x, fields, n)| *x == l && fields.is_empty() && there(*n))
    }

    /// Is `fields` of `v`, or what holds or is held by that, given another value somewhere?
    pub fn is_changed(&self, v: Whose, fields: &[String]) -> bool {
        let stored = (self.stores.iter()).any(|(w, a, _)| *w == v && a.meets(fields));
        let writes = self.writes.get(&v).into_iter().flatten();
        stored
            || writes
                .filter(|(_, declared)| !declared)
                .any(|(w, _)| w.meets(fields))
    }

    /// Is local `l`, a list or a `Map`, changed by something else than the calls at `spans`?
    pub fn changed_but_by(&self, l: LocalId, spans: &[Span]) -> bool {
        let v = Whose::Local(l);
        let stored = (self.stores.iter()).any(|(w, a, _)| *w == v && !spans.contains(&a.span));
        let given = self
            .reads
            .get(&v)
            .into_iter()
            .flatten()
            .any(|a| a.into.is_some_and(|i| i.1 != l) && a.method);
        stored || given
    }

    /// Is the function that parameter or capture `l` has at `place` certain to be called: here, or by a function
    /// `l` is given to (`ask`, with the rest of the way)? `whole`: what reads `l` takes it out; `any`: `l` is one.
    pub fn calls_in(
        &self,
        (l, place): (LocalId, &At),
        (late, whole, any): (bool, bool, bool),
        ask: &mut dyn FnMut(Into, &At) -> bool,
    ) -> bool {
        let soon = match late {
            true => self.soon(),
            false => vec![],
        };
        let there = |n: Node| !soon.get(n).copied().unwrap_or(false) && self.runs(n);
        let v = Whose::Local(l);
        let is = |fields: &[String]| place.path.as_ref().is_none_or(|p| p == fields);
        let mut called = self.called.iter();
        if called.any(|(x, fields, n)| *x == l && is(fields) && there(*n)) {
            return true;
        }
        let mut unknown = self.unknown.get(&v).into_iter().flatten();
        if any && unknown.any(|a| there(a.at)) {
            return true;
        }
        let reads = self.reads.get(&v).into_iter().flatten();
        let walked = self.walked.iter().filter(|x| x.0 == v).map(|x| &x.1);
        for a in reads.chain(walked).filter(|a| there(a.at)) {
            let path = match &place.path {
                Some(p) => match p.strip_prefix(&a.fields[..]) {
                    Some(rest) => Some(rest.to_vec()),
                    None => continue,
                },
                None => None,
            };
            let length = a.fields.last().is_some_and(|f| f == LENGTH);
            let other = |k: &Key| !place.key.as_ref().is_some_and(|of| of.is(k));
            let calls = match a.into {
                Some(i) => {
                    let key = place.key.clone();
                    ask(i, &At { path, key })
                }
                None => whole && !length && !self.asked.get(&a.span).is_some_and(other),
            };
            if calls {
                return true;
            }
        }
        false
    }

    /// The nodes reached before the body has waited for anything.
    fn soon(&self) -> Vec<bool> {
        let waits: Vec<Node> = self.awaits.iter().map(|a| a.0).collect();
        self.walk(Walk {
            from: &[START],
            stop: &waits,
            cut: &[],
        })
    }

    /// The nodes on the ways on from `n`, up to `stop`.
    pub(super) fn reached(&self, n: Node, stop: &[Node]) -> Vec<bool> {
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
        let soon = self.soon();
        self.reads_in(v, fields, ask, |f, r| !soon[r] && f.runs(r))
    }

    /// Is what the `Map` or `Set` at `path` of the parameter or capture `v` has certain to be read (`late`: once
    /// the body has waited for something), and never changed by the body: all of it, or the entry `of`? By
    /// another name of it too, which a `for...of` gives it. `ask`: by a function it is given to.
    pub fn reads_entries(
        &self,
        v: Whose,
        (path, of): (&[String], &Key),
        late: bool,
        ask: &mut dyn FnMut(Into, &[String]) -> bool,
    ) -> bool {
        let at = |w: Whose, a: &Access| self.from(v, w, &a.fields);
        let mut own = self.stores.iter();
        let changed = own.any(|(w, a, _)| {
            self.entries.contains_key(&a.span) && at(*w, a).is_some_and(|p| p == path)
        });
        let mut given = self.writes.get(&v).into_iter().flatten();
        if changed || given.any(|(w, declared)| !declared && w.sets(path)) {
            return false;
        }
        let soon = match late {
            true => self.soon(),
            false => vec![],
        };
        let there = |n: Node| !soon.get(n).copied().unwrap_or(false) && self.runs(n);
        let reads = (self.reads.iter()).flat_map(|(w, list)| list.iter().map(move |a| (*w, a)));
        let walked = self.walked.iter().map(|(w, a)| (*w, a));
        for (w, a) in reads.chain(walked) {
            let Some(p) = at(w, a).filter(|p| meet(p, path)) else {
                continue;
            };
            let read = match a.into {
                Some(i) => p.len() <= path.len() && ask(i, &path[p.len()..]),
                None => self.asked.get(&a.span).is_none_or(|k| of.is(k)),
            };
            if read && there(a.at) {
                return true;
            }
        }
        false
    }

    /// Is `fields` of `v` asked in the condition of a loop that waits in each turn
    /// (`while (!st.stop) { await …; }`), which nothing else ends, and never set by the body?
    pub fn polls(&self, v: Whose, fields: &[String], ask: Ask) -> bool {
        self.reads_in(v, fields, ask, |f, r| {
            f.loops.iter().any(|l| {
                let waits = f.awaits.iter().any(|a| l.has(a.0));
                let asked = |n: Node| l.from <= n && n <= l.body.0;
                waits && asked(r) && f.runs(r) && !f.ends_else(l, r, &asked)
            })
        })
    }

    /// May loop `l` end by something else than what its condition reads at `r`: a `break`, a
    /// `return`, or another part of the condition (`!st.stop && i < 3`)?
    fn ends_else(&self, l: &Loop, r: Node, asked: &dyn Fn(Node) -> bool) -> bool {
        let test = l.body.0;
        // The node behind the loop is among its own.
        let behind = |m: Node| l.exit.is_some_and(|x| x.1 == m);
        let out = |m: Node| !l.has(m) || behind(m);
        let left =
            (l.from..l.to).any(|n| n != test && !behind(n) && self.next[n].iter().any(|&m| out(m)));
        let reads = self.reads.values().flatten();
        let own = reads.clone().find(|a| a.at == r).map(|a| a.span);
        left || reads.map(|a| a.at).any(|n| n != r && asked(n))
            || (self.calls.iter()).any(|(s, c)| asked(c.at) && Some(*s) != own)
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

    /// Is `v`, which the body only changes and reads fields of, read nowhere after the changes `all`,
    /// and by no other name? A change whose own result the body goes on with is one it works with
    /// (`const last = q.pop()`).
    pub fn unread_after(&self, v: Whose, all: &[Later]) -> bool {
        if self.parts.values().any(|(w, _)| *w == v) || self.unknown.contains_key(&v) {
            return false;
        }
        if !all.iter().all(|c| self.dropped.contains(&c.span)) {
            return false;
        }
        (self.reads.get(&v).into_iter().flatten()).all(|r| {
            let own = |c: &Later| c.at == r.at || c.span == r.span;
            let given = r.fields.is_empty() && !r.method;
            all.iter().any(own) || !given && all.iter().all(|c| !self.reached(c.at, &[])[r.at])
        })
    }
}
