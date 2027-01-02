//! Changes made after `installOnWorkers` gave each worker a copy of a value ([`super`]):
//!
//! ```text
//! const inst = installOnWorkers((n: number) => n + c.n);
//! c.n = 7;
//! await inst.spawnOn(0, async (f) => f(1)); // the old `c.n`
//! ```
//!
//! What counts is what a function among the installed values captured: a field written, an array that
//! grew, or the variable given another value, where the function is certain to read that part and never
//! sets it, and a task certain to be started after the change is certain to call that function: of an
//! installed object the very one (`app.run(1)`), unless another may have been put in its place
//! ([`super::replaced`]). A change once the install has done its work is none, as
//! in Node. Module variables are [`super::super::super::worker_late`]'s.

use super::super::super::callbacks::assigned_captures;
use super::super::body::InitOf;
use super::super::flow::member;
use super::replaced::{closures, Named};
use super::*;

/// Functions called through `const`s, one from another, that are followed.
const MAX_THROUGH: usize = 4;

/// A function in what is installed: the fields up to it, and the `const`s on the way.
struct Held {
    closure: DefId,
    fields: Vec<String>,
    names: Vec<Named>,
}

/// Who goes on with a copy.
#[derive(Clone, Copy)]
pub(super) enum By<'a> {
    Task,
    /// A function that a task has in something ([`super::carried`]).
    Carried,
    /// Those of a task that calls the function at these fields of what was installed.
    Workers(&'a [String]),
}

/// The value `e`, a call of `installOnWorkers`, installs.
pub(super) fn value<'e>(cx: &Ctx, e: &'e Expr) -> Option<&'e Expr> {
    let E::Call {
        callee: Callee::Def(d, _),
        args,
    } = &e.kind
    else {
        return None;
    };
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    let std = cx.try_fn(*d).is_some_and(|i| cx.modules[i.module].is_std);
    let install = std && f.self_ty.is_none() && f.name.ends_with("::installOnWorkers");
    args.first().filter(|_| install)
}

impl Body<'_, '_> {
    pub(super) fn installed(&mut self, x: &Expr, at: Span) {
        let mut fns = vec![];
        self.functions(x, &[], &[], &mut fns);
        for h in fns {
            if self.replaced_before(&h.names, &h.fields, at) {
                continue;
            }
            let mut given = self.captured_by(h.closure);
            given.extend(self.through(h.closure, false));
            self.missed(given, at, By::Workers(&h.fields));
        }
    }

    /// The closures of this body that `x`, at `fields` of the value, is or holds: written there, or in
    /// a `const` it names, after those of `names`.
    fn functions(&self, x: &Expr, names: &[Named], fields: &[String], out: &mut Vec<Held>) {
        match &unshared(x).kind {
            E::Closure(k) => out.push(Held {
                closure: *k,
                fields: fields.to_vec(),
                names: names.to_vec(),
            }),
            E::Local(l, _) if names.len() < MAX_THROUGH && !self.flow.reassigned(*l) => {
                let mut init = None;
                walk::block(&self.f.body.block, &mut InitOf(*l, &mut init));
                if let Some(e) = init {
                    let mut names = names.to_vec();
                    names.push(Named {
                        local: *l,
                        before: fields.len(),
                        at: [x.span, unshared(x).span],
                    });
                    self.functions(&e, &names, fields, out);
                }
            }
            E::AdtLit { fields: parts, .. } => {
                for (i, p) in parts.iter().enumerate() {
                    let mut to = fields.to_vec();
                    to.push(member(self.cx, unshared(x).ty, i as u32));
                    self.functions(p, names, &to, out);
                }
            }
            // An element may be another one, and what a call returns anything.
            _ => {}
        }
    }

    /// The variables closure `k` captured, each with the capture.
    pub(super) fn captured_by(&self, k: DefId) -> Vec<(LocalId, Into)> {
        match &self.cx.defs[k.0 as usize] {
            Some(Def::Fn(f)) => (f.captures.iter())
                .map(|c| (c.outer, (k, c.inner)))
                .collect(),
            _ => vec![],
        }
    }

    /// The variables captured by the closures in `const`s of this body that `k` captured and is
    /// certain to call; `late`: only once it has waited for something.
    pub(super) fn through(&mut self, k: DefId, late: bool) -> Vec<(LocalId, Into)> {
        let mut out = vec![];
        let mut todo = vec![(k, late)];
        let mut seen = vec![k];
        while let Some((k, late)) = todo.pop() {
            let Some(flow) = self.touched.flow(self.cx, k) else {
                continue;
            };
            for (l, (_, inner)) in self.captured_by(k) {
                let Some(held) = self.flow.held_closure(l) else {
                    continue;
                };
                if flow.calls_held(inner, late) && seen.len() < MAX_THROUGH && !seen.contains(&held)
                {
                    seen.push(held);
                    out.extend(self.captured_by(held));
                    todo.push((held, false));
                }
            }
        }
        out
    }

    /// Reports the first change of each variable of `given` that comes after the call at `at` and is
    /// missed by the function whose capture it is.
    pub(super) fn missed(&mut self, given: Vec<(LocalId, Into)>, at: Span, by: By) {
        for (l, into) in given {
            let v = Whose::Local(l);
            let local = &self.f.body.locals[l.0 as usize];
            let (name, ty) = (local.name.clone(), local.ty);
            let own = name.starts_with(['#', '<']);
            if own || shares(self.cx, ty) && object(self.cx, ty) || self.assigned_by_closure(l) {
                continue;
            }
            let mut all = vec![];
            let mut parts = vec![];
            if let Some(c) = self.flow.assigned_after(v, at) {
                parts.push((vec![], c));
            } else if object(self.cx, ty) && !self.flow.reassigned(l) {
                all = self.changes(v);
                // (Of a `Map` or a `Set` that was installed, `installed_may` warns.)
                let task = !matches!(by, By::Workers(_));
                let list = (self.changes(v).into_iter())
                    .filter(|c| !c.same && (task || c.entries.is_none()));
                let (may, sure): (Vec<Later>, Vec<Later>) = list.partition(|c| c.entries.is_some());
                for c in sure.into_iter().chain(may) {
                    if let Some(rest) = self.rest(ty, &[], &c) {
                        parts.push((rest, c));
                    }
                }
            }
            let miss = parts.into_iter().find(|(rest, c)| {
                let whole = rest.is_empty();
                (whole || self.flow.follows(v, at, c, &all))
                    && match by {
                        By::Task | By::Carried => self.flow.at_once(at, c),
                        By::Workers(fields) => self.called_after(at, c, fields),
                    }
                    && match (&c.entries, rest.split_last()) {
                        (Some((_, key)), Some((_, path))) => {
                            let of = key.within(self.cx, into.0, &self.flow);
                            self.touched.reads_entries(self.cx, into, path, &of)
                        }
                        _ => self.reads_only(into, rest),
                    }
            });
            // (The write of a field is refused already where an async closure captured it: `crate::moves`.)
            // It names the field, `c` the whole assignment.
            let known = |c: &Later| {
                let first = self.cx.diags.iter().filter_map(|d| d.labels.first());
                first
                    .map(|l| l.span)
                    .any(|s| (s.file, s.lo) == (c.span.file, c.span.lo))
            };
            if let Some((rest, c)) = miss.filter(|(_, c)| !known(c)) {
                self.say_missed((&name, ty), &rest, &c, (at, by));
            }
        }
    }

    /// Is a task certain to be started after the change `c` with what was installed at `at`, and to
    /// call the function at `fields` of that?
    fn called_after(&mut self, at: Span, c: &Later, fields: &[String]) -> bool {
        let all = self.flow.started_with(at);
        self.flow.started_after(at, c).into_iter().any(|k| {
            self.calls_installed(k, fields)
                && !all.iter().any(|&x| x != k && self.task_sets(x, fields))
        })
    }

    /// Is the function certain to read `fields` of what it captured as `into`, and never to set it?
    fn reads_only(&mut self, into: Into, fields: &[String]) -> bool {
        let t = self.touched.of(self.cx, into, fields);
        t.reads && !t.writes
    }

    /// Does a closure of this body assign variable `l`, whenever it runs?
    fn assigned_by_closure(&self, l: LocalId) -> bool {
        closures(&self.f.body.block).into_iter().any(|k| {
            let Some(Def::Fn(f)) = &self.cx.defs[k.0 as usize] else {
                return false;
            };
            let mut mine = f.captures.iter().filter(|c| c.outer == l);
            mine.any(|c| {
                let all = assigned_captures(self.cx, f, false);
                all.iter().any(|(x, _)| *x == c.inner)
            })
        })
    }

    fn say_missed(
        &mut self,
        (name, ty): (&str, TyId),
        rest: &[String],
        c: &Later,
        (at, by): (Span, By),
    ) {
        let field = rest.iter().rev().find(|f| *f != ELEMENT && !c.method);
        let old = match (field, rest.is_empty()) {
            (Some(x), _) => format!("the old `{x}`"),
            (None, true) => format!("the old `{name}`"),
            (None, false) => "the value as it was".to_string(),
        };
        let fix = share_fix(self.cx, name, ty);
        let (msg, label, before) = match by {
            By::Task => (
                format!("`{name}` is changed after the `spawn` that gave a task a copy of it: the task goes on with {old}"),
                "spawned here",
                "the `spawn`",
            ),
            By::Carried => (
                format!("`{name}` is changed after the `spawn`, and a function that the task was given goes on with {old}: it has a copy of `{name}`"),
                "spawned here",
                "the `spawn`",
            ),
            By::Workers(_) => (
                format!("`{name}` is changed after the install that gave each worker a copy of it: the workers go on with {old}"),
                "installed on the workers here",
                "the install",
            ),
        };
        let d = match by {
            By::Carried => Diagnostic::warning(msg, c.span),
            _ => said(c, msg),
        };
        let d = d.with_label(at, label);
        self.say(
            c.span,
            d.with_note(format!("change it before {before}, or {fix}")),
        );
    }
}
