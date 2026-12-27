//! Whether the function that a value was made with is still in it when it is installed, or when a task
//! calls it ([`super::installed`]): `app.run = other`, `swap(app)`, or a task's `o.run = other`.

use super::super::flow::GivenTo;
use super::*;

/// Functions asked about for one object. Of more, any may put another function in.
const MAX_ASKED: usize = 32;

/// A `const` on the way from what is installed to a function in it: how many of the function's fields
/// lead to the `const`, and where it is named.
#[derive(Clone)]
pub(super) struct Named {
    pub local: LocalId,
    pub before: usize,
    pub at: [Span; 2],
}

impl Body<'_, '_> {
    /// May another function be at `fields` of what the call at `at` installs than the one its `const`s
    /// `names` are made with?
    pub(super) fn replaced_before(&mut self, names: &[Named], fields: &[String], at: Span) -> bool {
        names.iter().any(|x| {
            let v = Whose::Local(x.local);
            let part = &fields[x.before..];
            let to = self.flow.call_at(at);
            let own = [x.at[0], x.at[1], at];
            let Some(mut asked) = self.flow.may_set(v, part, to, &own) else {
                return true;
            };
            // A closure may run whenever something calls it.
            let block = &self.f.body.block;
            asked.extend(captures(self.cx, block, &self.flow, v, part));
            self.any_sets(asked)
        })
    }

    /// Is the task `k` certain to call the function at `fields` of what was installed, the one it was
    /// installed with?
    pub(super) fn calls_installed(&mut self, k: DefId, fields: &[String]) -> bool {
        let Some((param, flow)) = param(self.cx, k).zip(self.touched.flow(self.cx, k)) else {
            return false;
        };
        let v = Whose::Local(param);
        flow.member_calls(param, fields).into_iter().any(|n| {
            let Some(mut asked) = flow.may_set(v, fields, Some(n), &[]) else {
                return false;
            };
            if let Some(Def::Fn(f)) = &self.cx.defs[k.0 as usize] {
                asked.extend(captures(self.cx, &f.body.block, &flow, v, fields));
            }
            !self.any_sets(asked)
        })
    }

    /// May the task `k` put another function at `fields` of what was installed, where the next task
    /// finds it?
    pub(super) fn task_sets(&mut self, k: DefId, fields: &[String]) -> bool {
        param(self.cx, k).is_none_or(|p| self.any_sets(vec![((k, p), fields.to_vec())]))
    }

    /// May one of the functions `asked` set the fields it is given with, itself or by another one?
    fn any_sets(&mut self, asked: GivenTo) -> bool {
        let mut todo = asked;
        let mut seen: GivenTo = vec![];
        while let Some(x) = todo.pop() {
            if seen.contains(&x) {
                continue;
            }
            if seen.len() == MAX_ASKED {
                return true;
            }
            let ((d, l), fields) = &x;
            let v = Whose::Local(*l);
            // The body asked about has no graph here: it calls itself.
            let Some(flow) = self.touched.flow(self.cx, *d) else {
                return true;
            };
            let Some(more) = flow.may_set(v, fields, None, &[]) else {
                return true;
            };
            todo.extend(more);
            if let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] {
                todo.extend(captures(self.cx, &f.body.block, &flow, v, fields));
            }
            seen.push(x);
        }
        false
    }
}

/// The parameter of a task's closure that gets what was installed.
fn param(cx: &Ctx, k: DefId) -> Option<LocalId> {
    match &cx.defs[k.0 as usize] {
        Some(Def::Fn(f)) => f.params.get(f.captures.len()).map(|p| p.local),
        _ => None,
    }
}

/// The closures of `b`, whose graph is `flow`, that capture what holds `fields` of `v`.
fn captures(cx: &Ctx, b: &Block, flow: &Flow, v: Whose, fields: &[String]) -> GivenTo {
    let mut out = vec![];
    for k in closures(b) {
        if let Some(Def::Fn(f)) = &cx.defs[k.0 as usize] {
            for c in &f.captures {
                let part = flow.captured_part(v, c.outer, fields);
                out.extend(part.map(|rest| ((k, c.inner), rest)));
            }
        }
    }
    out
}

/// The closures made in `b`.
pub(super) fn closures(b: &Block) -> Vec<DefId> {
    struct Closures(Vec<DefId>);
    impl Visit for Closures {
        fn expr(&mut self, e: &Expr) {
            if let E::Closure(k) = e.kind {
                self.0.push(k);
            }
        }
    }
    let mut c = Closures(vec![]);
    walk::block(b, &mut c);
    c.0
}
