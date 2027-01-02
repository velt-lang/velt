//! The order a body runs in, for the check of spawned calls ([`super`]): a graph of what it reads,
//! assigns and calls, made once per body. A change a task makes is lost where the program reads
//! the value *after* the `spawn`, and that is asked of the paths through the body: a read in the
//! other branch of an `if`, or after an early `return`, is none, and neither is one of a variable
//! given another value in between.
//!
//! Only what is certain counts ([`Flow::always`]): a change the task makes, and a read of the same
//! part that follows the `spawn`, on every way through the body. A loop is taken to run.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalId, TyId};

use super::super::change_messages::field_name;
use super::touched::{is_element, Into, Touch, ELEMENT};
use super::Whose;

mod build;
mod found;
mod later;
mod maybe;
mod renewed;
mod replaced;
mod same;

pub(super) use build::handles::{holder, Made};
pub(super) use later::Later;
pub(super) use replaced::GivenTo;
pub(super) use same::{own_values, sets_field_of, starts_differ};

use build::build;
pub(super) use renewed::holds_nothing;
use renewed::New;

type Node = usize;

/// The end of the body: a `return`, a `throw` nothing catches.
const END: Node = 0;
const START: Node = 1;

/// How many of a value's reads are asked about, at most.
const MAX_READS: usize = 24;

/// A read or an assignment of a part of a value: where, and the fields from the value on, as far as
/// they are known (none: the value itself).
struct Access {
    at: Node,
    fields: Vec<String>,
    /// What reads it is a function it is given to, or a closure that captures it.
    into: Option<Into>,
    /// `into` is a method called on it; of a change, a library's method makes it.
    method: bool,
    /// The assignment, the call, or what reads it.
    span: Span,
}

/// A place read, or a call made ([`Flow::places`]).
pub(super) struct Place {
    pub at: Node,
    pub expr: Expr,
    /// The fields read of it.
    pub fields: Vec<String>,
    pub into: Option<Into>,
}

/// A change a body makes to a part of a value.
#[derive(Clone)]
pub(super) struct Part {
    pub fields: Vec<String>,
    /// It is on every way through the body, or [`each`](Self::each).
    pub sure: bool,
    /// It only adds to what is there.
    pub adds: bool,
    /// It may give it the value it has.
    pub same: bool,
    /// It gives it that (`r.n = r.n`).
    itself: bool,
    /// It is made to each element of an array by a callback, or in a loop over a copy: where there is one. Or
    /// not on every way through the body ([`Flow::maybe`]).
    pub each: bool,
    /// It is one of [`found::Found`]: a warning, as `each` is.
    pub added: bool,
    /// How many steps into the value it is made: to one of its own fields or elements, one.
    levels: usize,
    /// It is made in what a new value holds (`xs = [...xs]; xs[0].n = 1`), which may be the old one's.
    held: bool,
}

/// The call that starts a task, and the change the task makes.
#[derive(Clone, Copy)]
pub(super) struct Spawned<'a> {
    pub at: Span,
    pub fields: &'a [String],
    /// The task was given the value itself, not an element of it, of which the next turn of a loop
    /// may give another (`spawn(run(jobs[i]))`).
    pub whole: bool,
    /// The change is made before the call returns; else by the time the task was awaited.
    pub early: bool,
    /// What is only warned about counts too: handles awaited by other names, and in a loop.
    pub loose: bool,
    /// What a task gave is no read of what it was given.
    pub precise: bool,
    /// What the call gives holds nothing of the value.
    pub results: bool,
    /// Of a change that is [`Part::added`]: the fields as they are written, with the numbers of elements.
    pub written: Option<&'a [String]>,
}

/// Asks what a function does with fields of a value it is given.
pub(super) type Ask<'a> = &'a mut dyn FnMut(Into, &[String]) -> Touch;

struct Loop {
    /// Its first node, which each turn starts at, and the one after its last.
    from: Node,
    to: Node,
    /// The edges into the body and out of the loop, where its condition is tested.
    body: (Node, Node),
    exit: Option<(Node, Node)>,
}

#[derive(Clone)]
struct Call {
    /// The node before its operands, and its own.
    before: Node,
    at: Node,
    /// The `await`s it is inside of, by their place in `Flow::awaits`.
    within: Vec<usize>,
    /// The locals that are given what it returns (`const t = spawn(…)`, `ts.push(spawn(…))`).
    given: Vec<LocalId>,
}

/// What reads the value of a local after a call ([`Flow::after`]).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Read {
    Later,
    /// The call's own arguments, in the next turn of a loop.
    Again,
}

#[derive(Default)]
pub(super) struct Flow {
    next: Vec<Vec<Node>>,
    /// The first call at each span.
    calls: FxHashMap<Span, Call>,
    /// The `await`s, and the locals each reads.
    awaits: Vec<(Node, Vec<LocalId>)>,
    reads: FxHashMap<Whose, Vec<Access>>,
    /// The locals whose values others are made of or taken from, where those are promises or an
    /// element of a loop ([`Flow::waits_for`]).
    taken_from: FxHashMap<LocalId, Vec<LocalId>>,
    /// Where a handle that may be missing was waited for (`await hs[0]`), and the locals it is read from.
    waited: Vec<(Node, Vec<LocalId>)>,
    /// What each local is given or has put into it: the locals awaited for it, and those it is read from.
    holds: FxHashMap<LocalId, Vec<Made>>,
    /// What the closures a body gives back read of what they captured.
    given_back: Vec<(Whose, Access)>,
    /// The values given to each as a whole, or to fields of it; `true` where it is declared.
    writes: FxHashMap<Whose, Vec<(Access, bool)>>,
    /// The calls each is given to of which it isn't known what they do.
    unknown: FxHashMap<Whose, Vec<Access>>,
    /// What an array or a `Map` was given (`all.push(app)`).
    kept: Vec<(Whose, Access)>,
    /// The changes made to parts of a value: assignments of a field or an element, and calls of a
    /// library's method that changes it.
    /// `true` for one that only adds to what is there (`c.n += 1`, `xs.push(x)`).
    stores: Vec<(Whose, Access, bool)>,
    /// The assignments of these that may give a field the value it has ([`build`]'s `same`).
    same: FxHashSet<Span>,
    /// The calls that change how many elements an array has.
    lengths: FxHashSet<Span>,
    /// The calls that don't name the function they run (an object literal's own method, one of an
    /// interface).
    unnamed: FxHashSet<Span>,
    /// The expressions that are statements: nothing takes their value.
    dropped: FxHashSet<Span>,
    /// The `const`s that are a part of another value (`const x = c.inner`, `for (const j of jobs)`).
    parts: FxHashMap<LocalId, (Whose, Vec<String>)>,
    /// Which of those may be new values by then.
    renewed: renewed::Renewed,
    /// What this check alone follows.
    found: found::Found,
    /// The places asked whether there is something ([`maybe`]).
    tested: Vec<maybe::Test>,
    /// The closures `const`s and variables are declared with.
    closures: FxHashMap<LocalId, DefId>,
    /// The calls of functions in locals (`f()`) or in fields of them (`app.run()`): which, and where.
    called: Vec<(LocalId, Vec<String>, Node)>,
    /// The tasks started with what is installed on the workers (`inst.spawnOn(0, async (f) => …)`): the
    /// install's local, the task's closure, with the local that has it, and where.
    on_workers: Vec<(LocalId, (DefId, Option<LocalId>), Node)>,
    /// Does it wait for something, so that what it changes may change after the call returned?
    pub late: bool,
    loops: Vec<Loop>,
}

/// A step of a search: from where, and what it doesn't go through.
struct Walk<'a> {
    from: &'a [Node],
    stop: &'a [Node],
    /// Edges not taken.
    cut: &'a [(Node, Node)],
}

impl Flow {
    pub fn new(cx: &Ctx, body: &Block) -> Flow {
        build(cx, body, None).0
    }

    /// The places `body` reads and the calls it makes, by themselves, at the nodes
    /// [`new`](Self::new) gives them.
    pub fn places(cx: &Ctx, body: &Block) -> Vec<Place> {
        build(cx, body, Some(vec![])).1.unwrap_or_default()
    }

    /// Whether, and how, `v` is certain to be read after the change `s`, at the fields changed or
    /// at what holds or is held by them.
    pub fn after(&self, v: Whose, s: Spawned, ask: Ask) -> Option<Read> {
        let c = self.calls.get(&s.at)?;
        let fields = s.fields;
        let mut reads = vec![];
        let also = self.found.reads_for(v, s.written.is_some());
        let all = self.reads.get(&v).into_iter().flatten().chain(also);
        let back = self.given_back.iter().filter(|x| s.loose && x.0 == v);
        for r in all.chain(back.map(|x| &x.1)).filter(|r| r.meets(fields)) {
            if (s.written).is_some_and(|w| self.found.is_other(r, w) || self.makes_copy(r)) {
                continue;
            }
            if r.touch(fields, ask).reads {
                reads.push(r.at);
            }
        }
        for (r, path) in s.written.iter().flat_map(|_| self.reads_of_copies(v)) {
            let other = s.written.is_some_and(|w| found::are_apart(&path, w));
            if r.meets(fields) && !other && r.touch(fields, ask).reads {
                reads.push(r.at);
            }
        }
        let mut written = self.written(v, fields, ask);
        if s.written.is_some() {
            written.extend(self.found.sets(v, fields));
        }
        let r = self.first_certain(c, &reads, |_| written.clone(), s)?;
        Some(match c.before < r && r < c.at {
            true => Read::Again,
            false => Read::Later,
        })
    }

    /// Every change the body may make to a part of its parameter or capture `l`; `ask`: those of a
    /// function it gives the value to.
    pub fn changes(&self, l: LocalId, ask: &mut dyn FnMut(Into) -> Vec<Part>) -> Vec<Part> {
        let v = Whose::Local(l);
        let mut found: Vec<Part> = vec![];
        let stores = self.stores.iter().map(|x| (x, false));
        for ((w, a, adds), also) in stores.chain(self.found.stores.iter().map(|x| (x, true))) {
            let levels = a.fields.len() + usize::from(a.method);
            let Some((fields, added)) = self.fields_from(v, (*w, a), also, levels) else {
                continue;
            };
            let of = self.newness(*w, a.at, levels);
            let itself = self.found.itself.contains(&a.span);
            let maybe = !self.runs(a.at) && self.maybe(v, a, a.span);
            found.push(Part {
                fields,
                sure: (maybe || self.runs(a.at)) && of != New::Itself && !(added && itself),
                adds: *adds,
                same: self.same.contains(&a.span),
                itself,
                each: maybe || added && self.may_miss(*w, a.span),
                added,
                levels,
                held: of == New::Holder,
            });
        }
        let reads = self.reads.iter().map(|x| (x, false));
        for ((w, list), also) in reads.chain(self.found.reads.iter().map(|x| (x, true))) {
            for a in list {
                let Some(into) = a.into else { continue };
                let p = self.fields_from(v, (*w, a), also, a.fields.len() + 1);
                let Some((p, added)) = p else { continue };
                // Of a function that isn't a method, only that it may.
                let each = self.found.each.contains(&a.at) && self.named_once(*w);
                let maybe = !self.runs(a.at) && self.maybe(v, a, a.span);
                let sure = (a.method || each) && (maybe || self.runs(a.at));
                let unnamed = self.unnamed.contains(&a.span);
                for x in ask(into) {
                    let levels = a.fields.len() + x.levels;
                    let of = self.newness(*w, a.at, levels);
                    let held = x.held || of == New::Holder;
                    let changes = x.sure && !(x.itself && (each || added));
                    // What a new value holds may be new too: a program that runs such a method by an
                    // unnamed call isn't refused for what may be right.
                    let sure = sure && changes && of != New::Itself && !(unnamed && x.held);
                    found.push(Part {
                        fields: p.iter().cloned().chain(x.fields).collect(),
                        sure,
                        adds: x.adds,
                        same: x.same,
                        itself: x.itself,
                        each: x.each || each || maybe || added && self.may_miss(*w, a.span),
                        added: x.added || added,
                        levels,
                        held,
                    });
                }
            }
        }
        found
    }

    /// The fields from `v` on to `fields` of `w`, where `w` is `v` or the name of a part of it.
    fn from(&self, v: Whose, mut w: Whose, fields: &[String]) -> Option<Vec<String>> {
        let mut out = fields.to_vec();
        for _ in 0..8 {
            if w == v {
                return Some(out);
            }
            let Whose::Local(x) = w else { return None };
            let (of, before) = self.parts.get(&x)?;
            out.splice(0..0, before.iter().cloned());
            w = *of;
        }
        None
    }

    /// `fields` of local `name`, which is declared as `of` or a part of it, as fields of that.
    pub fn named_by(&self, name: Whose, of: Whose, fields: &[String]) -> Option<Vec<String>> {
        let Whose::Local(l) = name else { return None };
        Some(self.part_of(l, of)?.iter().chain(fields).cloned().collect())
    }

    /// The fields of `of` that local `l` is declared as.
    pub fn part_of(&self, l: LocalId, of: Whose) -> Option<&[String]> {
        let part = self.parts.get(&l).filter(|(v, _)| *v == of);
        part.map(|(_, fields)| fields.as_slice())
    }

    /// Is the function in local `l` called on every way through the body (`f()`)?
    pub fn calls(&self, l: LocalId) -> bool {
        let of = |(f, fields, _): &&(LocalId, Vec<String>, Node)| *f == l && fields.is_empty();
        self.called.iter().filter(of).any(|x| self.runs(x.2))
    }

    /// May `fields` of `v` be set again after the call at `at`?
    pub fn set_after(&self, v: Whose, at: Span, fields: &[String], ask: Ask) -> bool {
        let Some(c) = self.calls.get(&at) else {
            return false;
        };
        let seen = self.walk(Walk {
            from: &self.next[c.at],
            stop: &[c.at],
            cut: &[],
        });
        self.written(v, fields, ask).into_iter().any(|n| seen[n])
    }

    /// Is what holds `fields` of `v` given another value among the operands of the call at `at`
    /// (`spawn(both(v, (v = new C())))`)? The call may have the value of before.
    pub fn replaced_within(&self, v: Whose, at: Span, fields: &[String]) -> bool {
        let writes = self.writes.get(&v).into_iter().flatten();
        self.calls.get(&at).is_some_and(|c| {
            let mut holds = writes.filter(|(w, _)| w.fields.len() < fields.len());
            holds
                .any(|(w, declared)| !declared && w.meets(fields) && c.before < w.at && w.at < c.at)
        })
    }

    /// Is a part of `v` that `fields` is in, or is, set somewhere?
    pub fn is_set(&self, v: Whose, fields: &[String]) -> bool {
        let sets = |(w, a, adds): &(Whose, Access, bool)| *w == v && !adds && a.sets(fields);
        self.stores.iter().any(sets)
    }

    /// Is any part of `v` set somewhere, not only added to?
    pub fn sets_part(&self, v: Whose) -> bool {
        self.stores.iter().any(|(w, _, adds)| *w == v && !adds)
    }

    /// Where `fields` of `v` may be set.
    fn written(&self, v: Whose, fields: &[String], ask: Ask) -> Vec<Node> {
        let mut out: Vec<Node> = (self.writes.get(&v).into_iter().flatten())
            .filter(|(w, _)| w.sets(fields))
            .map(|(w, _)| w.at)
            .collect();
        let stores = self.stores.iter();
        out.extend(
            (stores.filter(|(w, a, adds)| *w == v && !adds && a.sets(fields))).map(|x| x.1.at),
        );
        let unknown = self.unknown.get(&v).into_iter().flatten();
        out.extend(unknown.filter(|u| u.meets(fields)).map(|u| u.at));
        for r in self.reads.get(&v).into_iter().flatten() {
            if r.into.is_some() && r.meets(fields) && r.touch(fields, ask).writes {
                out.push(r.at);
            }
        }
        out
    }

    /// Is node `n` on every way through the body?
    fn runs(&self, n: Node) -> bool {
        self.always(&[START], &[], n, &[])
    }

    /// Is node `r` on every way on from `from`, up to `stop`? The loops around it alone are taken to
    /// run.
    fn always(&self, from: &[Node], stop: &[Node], r: Node, cut: &[(Node, Node)]) -> bool {
        let mut stop = stop.to_vec();
        stop.push(r);
        let seen = self.walk(Walk {
            from,
            stop: &stop,
            cut: &self.running(from[0], r, cut),
        });
        seen[r] && !seen[END]
    }

    /// `cut`, and the ways out of the loops around `r` but not around `from` without a turn.
    fn running(&self, from: Node, r: Node, cut: &[(Node, Node)]) -> Vec<(Node, Node)> {
        let around = self.loops.iter().filter(|l| l.has(r) && !l.has(from));
        let mut out = cut.to_vec();
        out.extend(around.filter_map(|l| l.exit));
        out
    }

    /// What the body does with `fields` of its parameter or capture `l`: what it always reads, and
    /// what it may write.
    pub fn touches(&self, l: LocalId, fields: &[String], ask: Ask) -> Touch {
        let v = Whose::Local(l);
        let changes = |(w, a, _): &(Whose, Access, bool)| *w == v && a.meets(fields);
        let mut all = Touch {
            reads: false,
            writes: self.stores.iter().any(changes),
        };
        all.writes |= (self.unknown.get(&v).into_iter().flatten()).any(|u| u.meets(fields));
        for r in self.reads.get(&v).into_iter().flatten() {
            if r.meets(fields) {
                let t = r.touch(fields, ask);
                all.reads |= t.reads && self.runs(r.at);
                all.writes |= t.writes;
            }
        }
        all
    }

    /// Is one of `reads`, nodes of [`places`](Self::places) with the locals each is read through, certain
    /// to follow the change `s`?
    pub fn after_through(&self, s: Spawned, reads: &[(Node, Vec<LocalId>)]) -> bool {
        let Some(call) = self.calls.get(&s.at) else {
            return false;
        };
        let nodes: Vec<Node> = reads.iter().map(|r| r.0).collect();
        let written = |r: Node| {
            let by = reads.iter().find(|x| x.0 == r).map(|x| x.1.as_slice());
            (by.unwrap_or_default().iter())
                .filter_map(|l| self.writes.get(&Whose::Local(*l)))
                .flatten()
                .filter(|(w, declared)| !declared && w.fields.is_empty())
                .map(|(w, _)| w.at)
                .collect()
        };
        self.first_certain(call, &nodes, written, Spawned { whole: false, ..s })
            .is_some()
    }

    /// Is local `l` given another value somewhere?
    pub fn reassigned(&self, l: LocalId) -> bool {
        let writes = self.writes.get(&Whose::Local(l));
        (writes.into_iter().flatten()).any(|(w, declared)| !declared && w.fields.is_empty())
    }

    fn first_certain(
        &self,
        c: &Call,
        reads: &[Node],
        written: impl Fn(Node) -> Vec<Node>,
        s: Spawned,
    ) -> Option<Node> {
        let call = c.at;
        // Of an element the next turn may give another: no way into the next turn of a loop.
        let cut: Vec<(Node, Node)> = match s.whole {
            true => vec![],
            false => (self.loops.iter())
                .filter(|l| l.has(call))
                .map(|l| l.body)
                .collect(),
        };
        if reads.is_empty() {
            return None;
        }
        let seen = self.walk(Walk {
            from: &self.next[call],
            stop: &[call],
            cut: &cut,
        });
        // Read before the task is awaited, the value may not have changed yet, in Node either.
        let soon = match s.early {
            true => vec![],
            false => {
                let mut stop = self.settled(c, s.loose);
                let mut cut = cut.clone();
                if s.loose {
                    cut.extend(self.waited_out(call, &stop));
                }
                stop.push(call);
                self.walk(Walk {
                    from: &self.next[call],
                    stop: &stop,
                    cut: &cut,
                })
            }
        };
        (reads.iter().copied())
            .filter(|r| seen[*r] && !soon.get(*r).copied().unwrap_or(false))
            .take(MAX_READS)
            .find(|&r| self.certain(call, r, &written(r), &cut))
    }

    /// The `await`s after which the task call `c` started is done.
    fn settled(&self, c: &Call, loose: bool) -> Vec<Node> {
        let given = |l: &LocalId| c.given.contains(l) || loose && self.waits_for(*l, &c.given);
        let mut out: Vec<Node> = (self.awaits.iter().enumerate())
            .filter(|(i, (_, by))| c.within.contains(i) || by.iter().any(given))
            .map(|(_, (n, _))| *n)
            .collect();
        let waited = self.waited.iter().filter(|(_, by)| by.iter().any(given));
        out.extend(waited.filter(|_| loose).map(|(n, _)| *n));
        out
    }

    /// Is one of `awaited` a handle of a task that the call at `at` started?
    pub fn waits_at(&self, at: Span, awaited: &[LocalId]) -> bool {
        let call = self.calls.get(&at);
        call.is_some_and(|c| awaited.iter().any(|h| self.waits_for(*h, &c.given)))
    }

    /// May local `l` have what a task gave that the call at `at` started: `const r = await hs[0]`,
    /// `rs.push(await h)`, or what is made of those? `all`: anything made of what the call gives is.
    pub fn is_result(&self, at: Span, l: LocalId, all: bool) -> bool {
        let Some(c) = self.calls.get(&at) else {
            return false;
        };
        let (mut todo, mut seen) = (vec![l], vec![]);
        while let Some(l) = todo.pop() {
            if seen.contains(&l) {
                continue;
            }
            seen.push(l);
            if all && c.given.contains(&l) {
                return true;
            }
            for (awaited, of) in self.holds.get(&l).into_iter().flatten() {
                if awaited.iter().any(|h| self.waits_for(*h, &c.given)) {
                    return true;
                }
                todo.extend(of);
            }
            if let Some((Whose::Local(of), _)) = self.parts.get(&l) {
                todo.push(*of);
            }
            todo.extend(self.taken_from.get(&l).into_iter().flatten());
        }
        false
    }

    /// Does the body read `fields` of its parameter or capture `l` before it gives them another value? `ask`: does
    /// a function it gives the value to.
    pub fn reads_first(
        &self,
        l: LocalId,
        fields: &[String],
        ask: &mut dyn FnMut(Into, &[String]) -> bool,
    ) -> bool {
        let v = Whose::Local(l);
        let sets = self
            .stores
            .iter()
            .filter(|(w, a, _)| *w == v && a.sets(fields));
        let stop: Vec<Node> = sets.map(|x| x.1.at).collect();
        let seen = self.walk(Walk {
            from: &[START],
            stop: &stop,
            cut: &[],
        });
        let mut reads = self.reads.get(&v).into_iter().flatten();
        reads.any(|r| {
            let rest = &fields[r.fields.len().min(fields.len())..];
            seen[r.at] && r.meets(fields) && r.into.is_none_or(|i| ask(i, rest))
        })
    }

    /// Does the call at `s`, in the next turn of a loop, read `fields` of `v` as the turn before left them?
    pub fn reads_again(
        &self,
        v: Whose,
        s: Spawned,
        ask: &mut dyn FnMut(Into, &[String]) -> bool,
    ) -> bool {
        let Some(c) = self.calls.get(&s.at) else {
            return false;
        };
        let mut reads = self.reads.get(&v).into_iter().flatten();
        reads.any(|r| {
            let rest = &s.fields[r.fields.len().min(s.fields.len())..];
            let own = c.before < r.at && r.at < c.at && r.meets(s.fields);
            own && r.into.is_none_or(|i| ask(i, rest))
        })
    }

    /// Is local `l` one of the handles in `given`, or made of them (`const h = hs[0]`, `for (const h of hs)`)?
    fn waits_for(&self, l: LocalId, given: &[LocalId]) -> bool {
        let (mut todo, mut seen) = (vec![l], vec![]);
        while let Some(l) = todo.pop() {
            if given.contains(&l) {
                return true;
            }
            if seen.contains(&l) || seen.len() > 8 {
                continue;
            }
            seen.push(l);
            if let Some((Whose::Local(of), _)) = self.parts.get(&l) {
                todo.push(*of);
            }
            todo.extend(self.taken_from.get(&l).into_iter().flatten());
        }
        false
    }

    /// The ways out of the loops behind `call` each of whose turns waits at one of `settled`: the program runs them
    /// for what there is to wait for.
    fn waited_out(&self, call: Node, settled: &[Node]) -> Vec<(Node, Node)> {
        let waits = |l: &&Loop| {
            let in_it = settled.iter().filter(|n| l.has(**n));
            !l.has(call)
                && in_it
                    .into_iter()
                    .any(|n| self.always(&[l.body.1], &[l.from], *n, &[]))
        };
        self.loops
            .iter()
            .filter(waits)
            .filter_map(|l| l.exit)
            .collect()
    }

    /// Is the value the `spawn` at `call` gave a task read at `r`, wherever the two are run?
    fn certain(&self, call: Node, r: Node, written: &[Node], cut: &[(Node, Node)]) -> bool {
        let between = self.walk(Walk {
            from: &self.next[call],
            stop: &[call, r],
            cut,
        });
        // Another value may be there by then.
        let given: Vec<Node> = (written.iter().copied())
            .filter(|&w| w != r && w != call && between[w])
            .collect();
        if !given.is_empty() {
            let rest = self.walk(Walk {
                from: &given,
                stop: &[call],
                cut,
            });
            if rest[r] {
                return false;
            }
        }
        // The read always follows the spawn, a loop around both taking another turn.
        let around = (self.loops.iter())
            .filter(|l| l.has(call) && l.has(r))
            .min_by_key(|l| l.to - l.from);
        let cut = &self.running(call, r, cut)[..];
        let Some(l) = around else {
            return self.always(&self.next[call], &[call], r, cut);
        };
        let turn = self.walk(Walk {
            from: &self.next[call],
            stop: &[call, r, l.from],
            cut,
        });
        if turn[END] {
            return false;
        }
        if !turn[l.from] {
            return true;
        }
        if cut.contains(&l.body) {
            return false;
        }
        let another: Vec<(Node, Node)> = l.exit.into_iter().collect();
        let next = self.walk(Walk {
            from: &self.next[l.from],
            stop: &[call, r, l.from],
            cut: &[cut, &another].concat(),
        });
        !next[END] && !next[l.from] && !next[call]
    }

    /// The nodes a walk reaches, those it stops at too.
    fn walk(&self, w: Walk) -> Vec<bool> {
        let mut seen = vec![false; self.next.len()];
        let mut todo: Vec<Node> = w.from.to_vec();
        while let Some(n) = todo.pop() {
            if std::mem::replace(&mut seen[n], true) || w.stop.contains(&n) {
                continue;
            }
            let on = self.next[n].iter().copied();
            todo.extend(on.filter(|&m| !seen[m] && !w.cut.contains(&(n, m))));
        }
        seen
    }
}

impl Access {
    /// Is it of `fields`, or of what holds or is held by them?
    fn meets(&self, fields: &[String]) -> bool {
        meet(&self.fields, fields)
    }

    /// Does setting it set `fields`?
    fn sets(&self, fields: &[String]) -> bool {
        self.fields.len() <= fields.len() && self.meets(fields)
    }

    fn touch(&self, fields: &[String], ask: Ask) -> Touch {
        touch(&self.fields, self.into, fields, ask)
    }
}

/// Is one of the parts `a` and `b` of a value the other, or in it?
pub(super) fn meet(a: &[String], b: &[String]) -> bool {
    let same = |(x, y): (&String, &String)| x == y || is_element(x) && is_element(y);
    a.iter().zip(b).all(same)
}

/// `e` without the share made of it.
pub(super) fn unshared(e: &Expr) -> &Expr {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => unshared(&args[0]),
        E::Upcast(x) | E::WrapSome(x) | E::ToDyn { expr: x, .. } => unshared(x),
        _ => e,
    }
}

/// The value place `e` is, or is a part of, and the fields on the way, [`ELEMENT`] for an element.
pub(super) fn place(cx: &Ctx, e: &Expr) -> Option<(Whose, Vec<String>)> {
    match &unshared(e).kind {
        E::Local(l, _) => Some((Whose::Local(*l), vec![])),
        E::Global(g) => Some((Whose::Global(*g), vec![])),
        E::Field { base, index, .. } => {
            let (v, mut fields) = place(cx, base)?;
            fields.push(member(cx, base.ty, *index));
            Some((v, fields))
        }
        E::Index { base, .. } => {
            let (v, mut fields) = place(cx, base)?;
            fields.push(ELEMENT.to_string());
            Some((v, fields))
        }
        E::UnwrapSome(x, _) | E::Downcast(x) => place(cx, x),
        E::Call { .. } => {
            let (base, name) = super::own_method::field_read(cx, unshared(e))?;
            let (v, mut fields) = place(cx, base)?;
            fields.push(name);
            Some((v, fields))
        }
        _ => None,
    }
}

/// The name of field `index` of type `ty`; of a tuple, its number.
pub(super) fn member(cx: &Ctx, ty: TyId, index: u32) -> String {
    let name = field_name(cx, ty, index);
    match name.is_empty() {
        true => index.to_string(),
        false => name,
    }
}

/// What reading the part `of` a value does with its part `fields`, when that is given `into` a
/// function.
pub(super) fn touch(of: &[String], into: Option<Into>, fields: &[String], ask: Ask) -> Touch {
    match into {
        Some(i) => ask(i, &fields[of.len().min(fields.len())..]),
        None => Touch {
            reads: true,
            writes: false,
        },
    }
}

impl Loop {
    fn has(&self, n: Node) -> bool {
        self.from <= n && n < self.to
    }
}
