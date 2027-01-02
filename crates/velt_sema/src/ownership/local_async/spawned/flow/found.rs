//! What the check of spawned calls follows beyond the places that are written out: an element through a copy
//! of the array (`const rows = c.rows.slice()`), by a method that gives one (`c.rows.at(0)`) or by the
//! name of a part (`const r = c.rows[0]`). A change found so is a warning: another element may be the one that
//! is read. It is kept apart from the rest of [`Flow`], which judges the other changes without it.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::hir::LocalId;

use super::super::touched::{any_element, is_any, is_element};
use super::super::Whose;
use super::{meet, Access, Flow, Node};

#[derive(Default)]
pub(super) struct Found {
    /// The reads and the changes of such places, as [`Flow`]'s own.
    pub reads: FxHashMap<Whose, Vec<Access>>,
    pub stores: Vec<(Whose, Access, bool)>,
    /// The names of parts, and the `const`s that are a copy of an array, with the same elements.
    pub parts: FxHashMap<LocalId, (Whose, Vec<String>)>,
    pub copies: FxHashMap<LocalId, (Whose, Vec<String>)>,
    /// Where the elements of those copies begin in the array, if they are in their order.
    pub starts: FxHashMap<LocalId, u64>,
    /// The calls that are a part of a place that is read (`c.rows.slice(1)[0].v`): it says what they read.
    pub through: FxHashSet<Span>,
    /// The calls that ask which element a value is (`c.rows.includes(r)`), with how many fields lead to one.
    pub which: FxHashMap<Span, usize>,
    /// The calls that make one of `copies`: which.
    pub made_at: FxHashMap<Span, LocalId>,
    /// The names of elements read through a copy that has no name (`for (const r of c.rows.slice())`), and of
    /// what `find` gives.
    pub of_copies: FxHashSet<LocalId>,
    /// The names of elements in a loop over an array.
    pub looped: FxHashSet<LocalId>,
    /// The changes and calls of what `find` gives, which may be nothing.
    pub finds: FxHashSet<Span>,
    /// The fields of the place in an array that is read or changed at a span, with the numbers written there.
    pub paths: FxHashMap<Span, Vec<String>>,
    /// The assignments that give a field the value it has (`r.n = r.n`).
    pub itself: FxHashSet<Span>,
    /// Where each element of an array is given to a callback before the call returns.
    pub each: FxHashSet<Node>,
}

impl Found {
    /// The place that is read or changed at `span` is written as `fields`.
    pub fn writes_path(&mut self, span: Span, fields: Vec<String>) {
        let same = self.paths.entry(span).or_insert_with(|| fields.clone()) == &fields;
        if !same {
            // Of two at one span none is told.
            self.paths.insert(span, vec![]);
        }
    }

    /// The reads of `v`, where they are asked for.
    pub fn reads_for(&self, v: Whose, asked: bool) -> impl Iterator<Item = &Access> {
        let list = self.reads.get(&v).filter(|_| asked);
        list.into_iter().flatten()
    }

    /// Where `fields` of `v` may be set.
    pub fn sets<'a>(&'a self, v: Whose, fields: &'a [String]) -> impl Iterator<Item = Node> + 'a {
        let set = move |(w, a, adds): &&(Whose, Access, bool)| *w == v && !adds && a.sets(fields);
        self.stores.iter().filter(set).map(|x| x.1.at)
    }

    /// Does `r` read another element than the one `written` is in, by their numbers, or nothing that is in one?
    pub fn is_other(&self, r: &Access, written: &[String]) -> bool {
        if (self.which.get(&r.span)).is_some_and(|n| r.fields.len() < *n && *n < written.len()) {
            return true;
        }
        if self.through.contains(&r.span) && r.into.is_none() && !r.fields.iter().any(|f| is_any(f))
        {
            return true;
        }
        let path = self.paths.get(&r.span);
        path.is_some_and(|p| meet(p, &r.fields) && are_apart(p, written))
    }
}

/// Is `path` in another element than `written`?
pub(super) fn are_apart(path: &[String], written: &[String]) -> bool {
    let differ = path.iter().zip(written).find(|(a, b)| a != b);
    differ.is_some_and(|(a, b)| told_apart(a, b))
}

/// Are elements `a` and `b` two by their numbers? The last one is taken for another than the first; than
/// any other it may be the same.
fn told_apart(a: &str, b: &str) -> bool {
    let number = |f: &str| f.strip_prefix("[?")?.strip_suffix(']').map(str::to_string);
    let (Some(a), Some(b)) = (number(a), number(b)) else {
        return false;
    };
    match (a.parse::<i64>(), b.parse::<i64>()) {
        (Ok(x), Ok(y)) => x != y && ((x < 0) == (y < 0) || x.min(y) == -1 && x.max(y) == 0),
        (Ok(x), Err(_)) => is_before(x, &b),
        (Err(_), Ok(y)) => is_before(y, &a),
        _ => false,
    }
}

/// Element `f` of a copy whose elements begin at `start`, as one of the array it was made of.
fn moved(f: &str, start: Option<u64>) -> String {
    let number = f.strip_prefix("[?").and_then(|f| f.strip_suffix(']'));
    let n = number.and_then(|n| n.parse::<u64>().ok());
    match (n, start) {
        (Some(n), Some(s)) => any_element(n.checked_add(s).map(|n| n.to_string())),
        (None, Some(s)) if s > 0 => any_element(Some(format!("{s}+"))),
        _ => any_element(None),
    }
}

/// Is element `n` none of those `from` a number on (`1+`)?
fn is_before(n: i64, from: &str) -> bool {
    let from = from.strip_suffix('+').and_then(|x| x.parse::<i64>().ok());
    n >= 0 && from.is_some_and(|x| n < x)
}

impl Flow {
    /// The fields from `v` on to those of `a`, of `w`, and whether only [`Found`] tells. `also`: `a` is of it.
    pub(super) fn fields_from(
        &self,
        v: Whose,
        (w, a): (Whose, &Access),
        also: bool,
        levels: usize,
    ) -> Option<(Vec<String>, bool)> {
        let known = match also {
            true => None,
            false => self.from(v, w, &a.fields),
        };
        match known {
            Some(fields) => Some((fields, false)),
            None => self.by_found(v, (w, a), levels).map(|f| (f, true)),
        }
    }

    /// Is `r`, a read of an array, only the making of a copy whose own reads
    /// [`reads_of_copies`](Self::reads_of_copies) gives?
    pub(super) fn makes_copy(&self, r: &Access) -> bool {
        let copy = self.found.made_at.get(&r.span);
        r.into.is_none() && copy.is_some_and(|x| self.is_followed(*x))
    }

    /// Is all that is done with copy `x` a read of it, and nothing of it has another name?
    fn is_followed(&self, x: LocalId) -> bool {
        let names = self.parts.values().chain(self.found.parts.values());
        let mut names = names.chain(self.found.copies.values());
        !self.reassigned(x) && self.keeps_elements(x) && !names.any(|(w, _)| *w == Whose::Local(x))
    }

    /// What is read of `v` by a copy of it or of a part (`const rest = c.rows.slice(1); rest[0].v`), as places
    /// of `v`, with the numbers of the elements.
    pub(super) fn reads_of_copies(&self, v: Whose) -> Vec<(Access, Vec<String>)> {
        let mut out = vec![];
        for (x, (of, before)) in &self.found.copies {
            if *of != v || !self.is_followed(*x) {
                continue;
            }
            let start = self.found.starts.get(x).copied();
            let w = Whose::Local(*x);
            let all = [&self.reads, &self.found.reads];
            for a in all.iter().filter_map(|r| r.get(&w)).flatten() {
                let mut path = a.fields.clone();
                if let Some(p) = self
                    .found
                    .paths
                    .get(&a.span)
                    .filter(|p| p.len() <= path.len())
                {
                    path[..p.len()].clone_from_slice(p);
                }
                if let Some(f) = path.first_mut().filter(|f| is_element(f)) {
                    *f = moved(f, start);
                }
                let on = |fields: &[String]| before.iter().chain(fields).cloned().collect();
                let read = Access {
                    fields: on(&a.fields),
                    at: a.at,
                    into: a.into,
                    method: a.method,
                    span: a.span,
                };
                out.push((read, on(&path)));
            }
        }
        out
    }

    /// The part of a value that local `l` is a name for.
    pub(super) fn named_as(&self, l: LocalId) -> Option<&(Whose, Vec<String>)> {
        self.parts.get(&l).or_else(|| self.found.parts.get(&l))
    }

    /// [`named_as`](Self::named_as), or the array it is a copy of.
    fn origin(&self, l: LocalId) -> Option<&(Whose, Vec<String>)> {
        self.named_as(l).or_else(|| self.found.copies.get(&l))
    }

    /// [`from`](Flow::from), where a name on the way is one of [`Found`], and the change is made `levels` steps in:
    /// of a copy, what an element of it holds. Only where the copy has the elements it was made with,
    /// and no name on the way is given another value.
    fn by_found(
        &self,
        v: Whose,
        (mut w, a): (Whose, &Access),
        mut levels: usize,
    ) -> Option<Vec<String>> {
        let mut out = a.fields.clone();
        if matches!(w, Whose::Local(x) if self.found.starts.contains_key(&x)) {
            // With the numbers written there.
            let path = self.found.paths.get(&a.span);
            out = path
                .filter(|p| p.len() == out.len())
                .unwrap_or(&out)
                .clone();
        }
        for _ in 0..8 {
            if w == v {
                return Some(out);
            }
            let Whose::Local(x) = w else { return None };
            let (of, before) = self.origin(x).filter(|_| !self.reassigned(x))?;
            if self.found.copies.contains_key(&x) {
                if levels < 2 || !self.keeps_elements(x) {
                    return None;
                }
                let start = self.found.starts.get(&x);
                if let Some(f) = out.first_mut() {
                    *f = moved(f, start.copied());
                }
            }
            out.splice(0..0, before.iter().cloned());
            levels += before.len();
            w = *of;
        }
        None
    }

    /// Is no name on the way to `w` given another value?
    pub(super) fn named_once(&self, mut w: Whose) -> bool {
        for _ in 0..8 {
            let Whose::Local(x) = w else { break };
            if self.reassigned(x) {
                return false;
            }
            let Some((of, _)) = self.origin(x) else { break };
            w = *of;
        }
        true
    }

    /// May the change or call at `span`, of `w`, not be made, as there is no element: in a loop over a copy, or of
    /// what `find` gives?
    pub(super) fn may_miss(&self, mut w: Whose, span: Span) -> bool {
        let (mut looped, mut copied) = (false, false);
        for _ in 0..8 {
            let Whose::Local(x) = w else { break };
            looped |= self.found.looped.contains(&x);
            copied |= self.found.of_copies.contains(&x) || self.found.copies.contains_key(&x);
            let Some((of, _)) = self.origin(x) else { break };
            w = *of;
        }
        looped && copied || self.found.finds.contains(&span)
    }

    /// Does the array in local `l` have the elements it was made with: nothing puts others in, or has it
    /// by another name?
    fn keeps_elements(&self, l: LocalId) -> bool {
        let v = Whose::Local(l);
        let own = |fields: &[String], method: bool| fields.len() + usize::from(method) < 2;
        let stored = (self.stores.iter()).any(|(w, a, _)| *w == v && own(&a.fields, a.method));
        let mut reads = self.reads.get(&v).into_iter().flatten();
        let given = reads.any(|a| a.into.is_some() && a.fields.is_empty());
        let mut names = self.parts.values().chain(self.found.parts.values());
        let named = names.any(|(w, fields)| *w == v && fields.is_empty());
        let kept = self.kept.iter().any(|(w, _)| *w == v);
        !stored && !given && !named && !kept && !self.unknown.contains_key(&v)
    }
}
