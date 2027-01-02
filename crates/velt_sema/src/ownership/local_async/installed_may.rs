//! A change that may come after `installOnWorkers` gave each worker a copy of a value (#7376):
//!
//! ```text
//! const cfg = { v: 1 };
//! const inst = installOnWorkers(async (n: number) => n + cfg.v);
//! set(cfg); // changes `cfg.v`: the workers go on with the old one
//! ```
//!
//! In Node there is one object, and the handler sees the change. Where the change and its loss are certain that is
//! an error ([`super::spawned`]); here it is a warning, as what is found may be made: in a branch, or of a part no
//! handler reads. What is followed is what a handler's own changes are found by ([`super::changes`]): other names, calls
//! that are given the object, callbacks and methods. Only what stands after the install in the function that installs
//! counts, while what was installed is still used after it, below or as a loop comes round, not what a timer or a
//! function made before it does later.
//! What that function writes itself (`cfg.v = 2`) is judged by the other check alone, which knows when it is seen.
//! A program's module variables are [`super::worker_late`]'s.

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::{Diagnostic, Severity, Span};

use super::changes::{changes, unconverted, Found, Memo, Root, Roots};
use super::labels::share_fix;
use super::spawned::{installed_value, one_object};
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E, FnDef, LocalId, Stmt, StmtKind as S};
use crate::ownership::local_closures::walk::{self, Visit};

/// Warns of such changes in the functions `installing`, which call `installOnWorkers` (module docs).
pub(super) fn warn_changes_after_install(cx: &mut Ctx, installing: Vec<DefId>) {
    let fns: Vec<(DefId, Vec<Install>)> = (installing.iter())
        .filter_map(|&d| match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => Some((d, installs(cx, f))),
            _ => None,
        })
        .filter(|(_, sites)| !sites.is_empty())
        .collect();
    if fns.is_empty() {
        return;
    }
    let lits = super::WholeProgram::literals(cx);
    let keyed = super::keyed::keyed_fields(cx, &lits, &installing);
    let fed = Rc::new(super::WholeProgram::fed(cx, keyed.keys().copied()));
    let sites_of = Rc::new(keyed);
    for (d, installs) in fns {
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut body = Seen::default();
        walk::block(&f.body.block, &mut body);
        for Install { locals, at, held } in installs {
            for l in locals {
                let name = &f.body.locals[l.0 as usize].name;
                let ty = f.body.locals[l.0 as usize].ty;
                let roots = Roots::from_iter([(l, (Root { local: l, ty }, true))]);
                let mut memo = Memo {
                    lits: lits.clone(),
                    fed: fed.clone(),
                    fed_sites: sites_of.clone(),
                    every: true,
                    ..Memo::default()
                };
                let mut found = vec![];
                let none = FxHashMap::default();
                changes(cx, &f, &roots, &none, 0, &mut memo, &mut found);
                let missed = |(_, span, place, via, _): &Found| {
                    let written_here = via.is_none()
                        && (place.strip_prefix(name.as_str()))
                            .is_some_and(|x| x.starts_with(['.', '[']))
                        && !body.closures.iter().any(|c| within(*span, *c));
                    let used_below = held.is_none_or(|h| {
                        let mut uses = body.reads.iter().filter(|(l, _)| *l == h);
                        uses.any(|(_, s)| s.lo >= span.hi || body.again(*s, *span, at))
                    });
                    span.file == at.file && span.lo >= at.hi && !written_here && used_below
                };
                let after = found.into_iter().filter(missed);
                if let Some((_, span, place, via, _)) = after.min_by_key(|x| x.1.lo) {
                    warn(cx, name, (span, &place, via), at, ty);
                }
            }
        }
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
    }
}

fn warn(
    cx: &mut Ctx,
    name: &str,
    (span, place, via): (Span, &str, Option<String>),
    at: Span,
    ty: crate::hir::TyId,
) {
    // One that is certain is an error already, at the same place or within it.
    let said = |s: Span| s.file == span.file && s.lo < span.hi && span.lo < s.hi;
    if (cx.diags.iter()).any(|d| d.labels.first().is_some_and(|l| said(l.span))) {
        return;
    }
    let by = match via.filter(|call| !call.contains(" = ")) {
        Some(call) => format!(": `{call}` may change `{place}`"),
        None => String::new(),
    };
    let mut d = Diagnostic::error(
        format!("`{name}` may be changed after the install that gave each worker a copy of it{by}: the workers go on with the value as it was"),
        span,
    )
    .with_label(at, "installed on the workers here")
    .with_note("Node keeps one object for the whole process: a handler sees the change there")
    .with_note(format!(
        "change it before the install, or {}",
        share_fix(cx, name, ty)
    ));
    d.severity = Severity::Warning;
    cx.diags.push(d);
}

fn within(a: Span, b: Span) -> bool {
    a.file == b.file && b.lo <= a.lo && a.hi <= b.hi
}

/// A call of `installOnWorkers`.
struct Install {
    /// The objects of the function's own that the functions installed captured.
    locals: Vec<LocalId>,
    at: Span,
    /// The variable that has what it returns; `None`: it goes elsewhere.
    held: Option<LocalId>,
}

/// Where a body reads each variable, its closures and its loops.
#[derive(Default)]
struct Seen {
    reads: Vec<(LocalId, Span)>,
    closures: Vec<Span>,
    loops: Vec<Span>,
}

impl Seen {
    /// Does a loop come by `used` again after `change`, with what was installed at `at`, before it?
    fn again(&self, used: Span, change: Span, at: Span) -> bool {
        let both = |l: &Span| within(used, *l) && within(change, *l) && !within(at, *l);
        self.loops.iter().any(both)
    }
}

impl Visit for Seen {
    fn stmt(&mut self, s: &Stmt) {
        if matches!(s.kind, S::While { .. } | S::ForOf { .. }) {
            self.loops.push(s.span);
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(l, _) => self.reads.push((*l, e.span)),
            E::Closure(_) => self.closures.push(e.span),
            _ => {}
        }
    }
}

fn installs(cx: &Ctx, f: &FnDef) -> Vec<Install> {
    let mut calls = Calls {
        cx,
        values: vec![],
        consts: FxHashMap::default(),
        held: FxHashMap::default(),
    };
    walk::block(&f.body.block, &mut calls);
    let Calls {
        values,
        consts,
        held,
        ..
    } = calls;
    let captured = |(x, at): (Expr, Span)| {
        let mut locals = vec![];
        let mut todo = vec![x];
        let mut seen = vec![];
        while let Some(x) = todo.pop() {
            match &unconverted(&x).kind {
                E::Closure(k) => {
                    let Some(Def::Fn(g)) = &cx.defs[k.0 as usize] else {
                        continue;
                    };
                    locals.extend(g.captures.iter().map(|c| c.outer));
                }
                E::Local(l, _) if !seen.contains(l) => {
                    seen.push(*l);
                    todo.extend(consts.get(l).cloned());
                }
                E::AdtLit { fields, .. } => todo.extend(fields.iter().cloned()),
                _ => {}
            }
        }
        locals.sort_unstable();
        locals.dedup();
        locals.retain(|l| {
            let l = &f.body.locals[l.0 as usize];
            !l.name.starts_with(['#', '<']) && one_object(cx, l.ty)
        });
        Install {
            locals,
            at,
            held: held.get(&at).copied(),
        }
    };
    let all = values.into_iter().map(captured);
    all.filter(|i| !i.locals.is_empty()).collect()
}

/// The values installed in a body, what its variables are made with, and which has what an install returns.
struct Calls<'a, 'c> {
    cx: &'a Ctx<'c>,
    values: Vec<(Expr, Span)>,
    consts: FxHashMap<LocalId, Expr>,
    held: FxHashMap<Span, LocalId>,
}

impl Visit for Calls<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        else {
            return;
        };
        if matches!(unconverted(e).kind, E::Closure(_) | E::AdtLit { .. }) {
            self.consts.insert(*local, e.clone());
        }
        if installed_value(self.cx, e).is_some() {
            self.held.insert(e.span, *local);
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let Some(x) = installed_value(self.cx, e) {
            self.values.push((x.clone(), e.span));
        }
    }
}
