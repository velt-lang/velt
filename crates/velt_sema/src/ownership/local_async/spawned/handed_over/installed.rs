//! Changes made after `installOnWorkers` gave each worker a copy of a value ([`super`]):
//!
//! ```text
//! const inst = installOnWorkers((n: number) => n + c.n);
//! c.n = 7;
//! await inst.spawnOn(0, async (f) => f(1)); // the old `c.n`
//! ```
//!
//! What counts is what a function among the installed values captured: a field written, an array that
//! grew, or the variable given another value, where the function is certain to read that part, never
//! sets it, and the install is certain to be used after the change. A change once the install has done
//! its work is none, as in Node. Module variables are [`super::super::super::worker_late`]'s.

use super::super::super::callbacks::assigned_captures;
use super::super::body::InitOf;
use super::*;

/// Functions called through `const`s, one from another, that are followed.
const MAX_THROUGH: usize = 4;

/// Who goes on with a copy.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum By {
    Task,
    Workers,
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
        self.functions(x, 0, &mut fns);
        for k in fns {
            let mut given = self.captured_by(k);
            given.extend(self.through(k, false));
            self.missed(given, at, By::Workers);
        }
    }

    /// The closures of this body that `x` is or holds: written there, or in a `const` it names.
    fn functions(&self, x: &Expr, depth: usize, out: &mut Vec<DefId>) {
        match &unshared(x).kind {
            E::Closure(k) if !out.contains(k) => out.push(*k),
            E::Local(l, _) if depth < MAX_THROUGH && !self.flow.reassigned(*l) => {
                let mut init = None;
                walk::block(&self.f.body.block, &mut InitOf(*l, &mut init));
                if let Some(e) = init {
                    self.functions(&e, depth + 1, out);
                }
            }
            // What it returns may be anything.
            E::Call { .. } => {}
            _ => walk::children(unshared(x), &mut |p| self.functions(p, depth, out)),
        }
    }

    /// The variables closure `k` captured, each with the capture.
    fn captured_by(&self, k: DefId) -> Vec<(LocalId, Into)> {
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
                let list = self.changes(v).into_iter().filter(|c| !c.same);
                for c in list {
                    if let Some(rest) = self.rest(ty, &[], &c) {
                        parts.push((rest, c));
                    }
                }
            }
            let miss = parts.into_iter().find(|(rest, c)| {
                let whole = rest.is_empty();
                (whole || self.flow.follows(v, at, c, &all))
                    && match by {
                        By::Task => self.flow.at_once(at, c),
                        By::Workers => self.flow.used_after(at, c),
                    }
                    && self.reads_only(into, rest)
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

    /// Is the function certain to read `fields` of what it captured as `into`, and never to set it?
    fn reads_only(&mut self, into: Into, fields: &[String]) -> bool {
        let t = self.touched.of(self.cx, into, fields);
        t.reads && !t.writes
    }

    /// Does a closure of this body assign variable `l`, whenever it runs?
    fn assigned_by_closure(&self, l: LocalId) -> bool {
        struct Closures<'a>(&'a mut Vec<DefId>);
        impl Visit for Closures<'_> {
            fn expr(&mut self, e: &Expr) {
                if let E::Closure(k) = e.kind {
                    self.0.push(k);
                }
            }
        }
        let mut fns = vec![];
        walk::block(&self.f.body.block, &mut Closures(&mut fns));
        fns.into_iter().any(|k| {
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
            By::Workers => (
                format!("`{name}` is changed after the install that gave each worker a copy of it: the workers go on with {old}"),
                "installed on the workers here",
                "the install",
            ),
        };
        let d = Diagnostic::error(msg, c.span).with_label(at, label);
        self.say(
            c.span,
            d.with_note(format!("change it before {before}, or {fix}")),
        );
    }
}
