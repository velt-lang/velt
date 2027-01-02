//! What the check of spawned calls follows beyond the places that are written out: an element through a copy
//! of the array (`const rows = c.rows.slice()`), by a method that gives one (`c.rows.at(0)`) or by the
//! name of a part (`const r = c.rows[0]`). A change found so is a warning: another element may be the one that
//! is read. It is kept apart from the rest of [`Flow`], which judges the other changes without it.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::hir::LocalId;

use super::super::touched::{any_element, is_element, is_unnumbered};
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

    /// Does `r` read another element than the one `written` is in, by their numbers?
    pub fn is_other(&self, r: &Access, written: &[String]) -> bool {
        let Some(path) = self.paths.get(&r.span) else {
            return false;
        };
        let differ = path.iter().zip(written).find(|(a, b)| a != b);
        let told = |f: &String| is_element(f) && !is_unnumbered(f);
        meet(path, &r.fields) && differ.is_some_and(|(a, b)| told(a) && told(b))
    }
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
                if let Some(f) = out.first_mut() {
                    *f = any_element(None);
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
