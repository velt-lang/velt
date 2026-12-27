//! What may put another function into an object that was made with one (`app.run = other`,
//! `swap(app)`), for [`super::super::handed_over`].

use velt_common::Span;

use crate::hir::LocalId;

use super::super::touched::Into;
use super::super::Whose;
use super::{Access, Flow, Node};

/// Functions that are given an object, or capture it, each with the fields from there on.
pub(in super::super) type GivenTo = Vec<(Into, Vec<String>)>;

impl Flow {
    /// The node of the call at `at`.
    pub fn call_at(&self, at: Span) -> Option<Node> {
        self.calls.get(&at).map(|c| c.at)
    }

    /// The calls of the function at `fields` of parameter `l` that are certain to be made.
    pub fn member_calls(&self, l: LocalId, fields: &[String]) -> Vec<Node> {
        if self.reassigned(l) {
            return vec![];
        }
        (self.called.iter())
            .filter(|x| x.0 == l && x.1 == fields && self.runs(x.2))
            .map(|x| x.2)
            .collect()
    }

    /// The functions that get what holds `fields` of `v` before node `to` (without one: ever) and may
    /// set them. `None` where the body may set them itself, or gives what holds them to something that
    /// isn't followed. The reads at `own` give it to nothing.
    pub fn may_set(
        &self,
        v: Whose,
        fields: &[String],
        to: Option<Node>,
        own: &[Span],
    ) -> Option<GivenTo> {
        // Nothing holds them but `v` itself.
        if fields.is_empty() {
            return Some(vec![]);
        }
        // `v` declared again is another object.
        let made: Vec<Node> = (self.writes.get(&v).into_iter().flatten())
            .filter(|(w, declared)| *declared && w.fields.is_empty())
            .map(|(w, _)| w.at)
            .collect();
        let before = |n: Node| to.is_none_or(|t| self.reached(n, &made)[t]);
        let holds = |w: Whose, a: &Access| {
            let f = self.from(v, w, &a.fields)?;
            (f.len() < fields.len() && fields.starts_with(&f)).then_some(f.len())
        };
        let sets = |w: Whose, a: &Access| {
            let f = self.from(v, w, &a.fields);
            f.is_some_and(|f| fields.starts_with(&f))
        };
        if (self.stores.iter()).any(|(w, a, _)| sets(*w, a) && before(a.at)) {
            return None;
        }
        let kept = self.kept.iter().map(|(w, a)| (*w, a));
        let unknown = (self.unknown.iter()).flat_map(|(w, l)| l.iter().map(|a| (*w, a)));
        if (kept.chain(unknown)).any(|(w, a)| holds(w, a).is_some() && before(a.at)) {
            return None;
        }
        let mut out = vec![];
        for (w, list) in &self.reads {
            for a in list.iter().filter(|a| !own.contains(&a.span)) {
                let Some(n) = holds(*w, a).filter(|_| before(a.at)) else {
                    continue;
                };
                out.push((a.into?, fields[n..].to_vec()));
            }
        }
        Some(out)
    }

    /// The fields from `outer`, which a closure captures, to `fields` of `v`, where it is, or is a name
    /// of, what holds them.
    pub fn captured_part(
        &self,
        v: Whose,
        outer: LocalId,
        fields: &[String],
    ) -> Option<Vec<String>> {
        let f = self.from(v, Whose::Local(outer), &[])?;
        let rest = fields.strip_prefix(f.as_slice())?;
        (!rest.is_empty()).then(|| rest.to_vec())
    }
}
