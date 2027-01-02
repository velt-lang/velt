//! What the program gives a function that hands it to a task: by a call, as the callback of an array's method
//! (`jobs.map((j) => spawn(run(j)))`), or by its name (`jobs.map(start)`).

use crate::hir::{Expr, ExprKind as E};

use super::super::change_messages::text;
use super::super::reach::reaches;
use super::body::Handing;
use super::flow::{self, unshared};
use super::touched::{as_warned, container, element, is_added, object};
use super::{Lost, Search, Use, Whose};

impl Search<'_, '_, '_> {
    /// A call of a function that hands the parameters `of` to a task.
    pub(super) fn handed_on(&mut self, call: &Handing, of: &[(usize, Use)], results: bool) {
        let before = self.found.len();
        for (p, u) in of {
            let given: Vec<&Expr> = match call {
                Handing::Args(args) => args.get(*p).into_iter().collect(),
                // An array's method gives its callback what the array holds.
                Handing::Callback(args) => (args.iter().take(1))
                    .filter(|a| container(self.cx, a.ty))
                    .collect(),
                // (By the function's name: a warning.)
                Handing::Named(args) if self.touched.warned => (args.iter().take(1))
                    .filter(|a| container(self.cx, a.ty))
                    .collect(),
                Handing::Named(_) => {
                    self.touched.left = true;
                    vec![]
                }
                Handing::Own => vec![],
            };
            let parts = matches!(call, Handing::Callback(_) | Handing::Named(_));
            for a in given {
                match u {
                    Use::Runs => match self.literal(a) {
                        Some(c) if self.is_async(c) => self.closure(c),
                        Some(_) => {}
                        None => {
                            if let E::Local(l, _) = unshared(a).kind {
                                self.runs.push(l);
                            }
                        }
                    },
                    Use::Changes(rest, via, changed, early) => {
                        self.changes_given(a, parts, (rest, via), (changed, *early));
                    }
                }
            }
        }
        for x in &mut self.found[before..] {
            x.results = results && x.each;
        }
    }

    /// Of the changes `parts` of `a`, a new object, leaves those of the objects it is made with (`{ out: "", sub }`).
    pub(super) fn keep_given(&self, parts: &mut Vec<Vec<String>>, a: &Expr) {
        let E::AdtLit { fields, .. } = &unshared(a).kind else {
            return;
        };
        let given = |p: &Vec<String>| {
            let first = &p[usize::from(is_added(p))..];
            let named = (0..fields.len())
                .find(|i| first.first() == Some(&flow::member(self.cx, unshared(a).ty, *i as u32)));
            named.is_some_and(|i| object(self.cx, fields[i].ty) && first.len() > 1)
        };
        parts.retain(given);
    }

    fn changes_given(
        &mut self,
        a: &Expr,
        parts: bool,
        (rest, via): (&str, &str),
        (changed, early): (&[Vec<String>], bool),
    ) {
        let held = flow::holder(self.cx, a).filter(|_| parts);
        if let Some((root, fields)) = held {
            // The elements of an array in a field, or of a `Map`: a warning.
            match self.touched.warned {
                true => self.found.push(Lost {
                    root,
                    place: format!("…{rest}"),
                    via: via.to_string(),
                    at: a.span,
                    given: Some((root, fields)),
                    ty: element(self.cx, a.ty).unwrap_or(a.ty),
                    parts: changed.iter().cloned().map(as_warned).collect(),
                    early,
                    each: true,
                    results: false,
                }),
                false => self.touched.left = true,
            }
        }
        let Some((r, direct)) = reaches(self.cx, a, &self.taint, self.memo) else {
            return;
        };
        // Of a new value holding it (`start({ c })`), what is changed is not told apart.
        if !direct && !parts {
            return;
        }
        let base = match parts {
            true => "…".to_string(),
            false => text(self.cx, &self.names(), unshared(a)),
        };
        self.found.push(Lost {
            root: Whose::Local(r.local),
            place: format!("{base}{rest}"),
            via: via.to_string(),
            at: a.span,
            given: flow::place(self.cx, a).filter(|_| !parts),
            ty: match parts {
                true => element(self.cx, a.ty).unwrap_or(a.ty),
                false => unshared(a).ty,
            },
            parts: changed.to_vec(),
            early,
            each: parts,
            results: false,
        });
    }
}
