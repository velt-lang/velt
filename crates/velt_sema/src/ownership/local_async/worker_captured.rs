//! E2 (#5224) for what an installed function captured (#7376). Each worker copies that at the
//! install, as it copies module state (`super::worker_late`), so a change made later to the
//! program's own, through any name it has, is never seen on the workers:
//!
//! ```text
//! const cfg = { v: 1 };
//! await serve({ port }, async () => new Response("" + cfg.v));
//! const same = cfg;
//! same.v = 2;
//! ```
//!
//! What the workers have of the program's variables is followed back ([`Holders`]): the variables
//! the installed functions captured and those an installed value is made from, what each of them was
//! made from or got put in it, the arguments of the calls that gave a parameter, and what each was
//! put in. Of a module variable found so, `super::worker_late` reports the changes. In the body that
//! has one of the others, every change of it ([`changes`]) must be shown to be made before the
//! install, with the same rules as for a module variable.
//!
//! A variable of a body is a new one for each call, so only the install that call leads to counts:
//! the part of the body from the first statement that may lead to one, or, in a loop that declares
//! the variable too, from there to the end of its turn.

use std::collections::BTreeMap;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnDef, LocalId, TyId, TyKind};

use super::changes::{changes, Root, Roots};
use super::labels::share_fix;
use super::settled::Asking;
use super::targets::Literals;
use super::types;
use super::worker_held::run_by_program;
use super::worker_holders::{Holder, Holders};
use super::worker_late::{innermost, Before, Installed, Why};
use super::worker_places::{new_each_turn, start_after};
use super::worker_roots::app_fn;
use super::worker_uses::{Code, Uses};
use super::worker_writes::Site;

/// One variable's changes after the install: its name, its place, and each change with why it may
/// be made then.
struct Late {
    local: LocalId,
    sites: Vec<(Site, Option<Why>)>,
}

/// The app's bodies that have some of `holders`, each with its own.
pub(super) fn app_holders(cx: &Ctx, holders: &Holders) -> Vec<(DefId, Vec<Holder>)> {
    let mut bodies = holders.by_body();
    bodies.retain_mut(|(d, list)| {
        list.retain(|h| data(cx, *d, h.local));
        app_fn(cx, *d) && !list.is_empty()
    });
    bodies
}

/// Reports the changes (module docs) of what `holders` found, in the app's bodies. `installs`: those
/// of the program, with the code that makes each.
pub(super) fn check_captured(
    cx: &mut Ctx,
    (holders, mut bodies): (&mut Holders, Vec<(DefId, Vec<Holder>)>),
    installed: Installed,
    (lits, uses, ask): (&Rc<Literals>, &Rc<Uses>, &mut Asking),
    entry: Option<DefId>,
    (installs, first): (&[(Code, Span)], Span),
) {
    // A function only the workers run: its variables are the workers' own.
    let Installed { isolate, roots, .. } = installed;
    let own;
    let app = match installed.app {
        Some(app) => app,
        None => {
            own = run_by_program(cx, isolate, roots, (lits, uses));
            &own
        }
    };
    let workers: FxHashSet<DefId> = (isolate.fns.iter().copied())
        .filter(|d| !app.contains(d))
        .collect();
    let none = FxHashSet::default();
    let all: Vec<_> = (installs.iter())
        .map(|&i| holders.leads(uses, i, &none))
        .collect();
    bodies.reverse();
    let mut seen: FxHashSet<(DefId, LocalId)> = (bodies.iter())
        .flat_map(|(d, l)| l.iter().map(|h| (*d, h.local)))
        .collect();
    while let Some((d, list)) = bodies.pop() {
        if !app_fn(cx, d) || workers.contains(&d) {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let f = f.clone();
        // What a function that has none of these variables installs is none of theirs: another call
        // of this one, too, has variables of its own. A module variable may hold them for it.
        let mut apart: FxHashSet<DefId> = FxHashSet::default();
        let held: Vec<TyId> = (list.iter())
            .map(|h| f.body.locals[h.local.0 as usize].ty)
            .collect();
        let mut memo = ask.memo(false);
        let slots: Vec<TyId> = (holders.slots.iter())
            .filter_map(|&g| cx.global(g).map(|g| g.ty))
            .collect();
        let may_hold = |cx: &mut Ctx, t: TyId, memo: &mut super::changes::Memo| {
            (slots.iter()).any(|&s| super::passed::handed(cx, t, s, memo).is_some())
        };
        if !held.iter().any(|&t| may_hold(cx, t, &mut memo)) {
            for code in all.iter().flat_map(|l| l.keys()).chain([&Code::Fn(d)]) {
                if let Code::Fn(k) = *code {
                    if !apart.contains(&k)
                        && held.iter().all(|&t| super::passed::apart(cx, lits, k, t))
                    {
                        apart.insert(k);
                    }
                }
            }
        }
        let leads: Vec<_> = match apart.is_empty() {
            true => all.clone(),
            false => (installs.iter())
                .map(|&i| holders.leads(uses, i, &apart))
                .collect(),
        };
        let through: Vec<usize> = (0..installs.len())
            .filter(|&i| leads[i].contains_key(&Code::Fn(d)))
            .collect();
        let spans: Vec<Span> = (through.iter())
            .flat_map(|&i| leads[i][&Code::Fn(d)].iter().copied())
            .collect();
        if spans.is_empty() && apart.contains(&d) && nothing(cx, f.ret) {
            // Nothing gets out of it.
            continue;
        }
        // The variables by where their part after the install starts.
        let mut parts: BTreeMap<u32, Vec<Holder>> = BTreeMap::new();
        for h in list {
            let l = &f.body.locals[h.local.0 as usize];
            let given = f.params.iter().any(|p| p.local == h.local);
            let declared = (!given).then_some(l.span);
            let cut = (spans.iter())
                .filter_map(|&s| start_after(&f, s, declared))
                .min();
            match (cut, spans.is_empty()) {
                (Some(cut), _) => parts.entry(cut).or_default().push(h),
                // Its caller installs what this returned or kept: after its own part, unless it
                // goes on later.
                (None, true) => parts.entry(u32::MAX).or_default().push(h),
                // No install after its declaration has it.
                (None, false) => {}
            }
        }
        let goes_on = spans.is_empty() && (f.is_async || f.is_generator);
        for (cut, list) in parts {
            let roots: Roots = (list.iter())
                .map(|h| {
                    let ty = f.body.locals[h.local.0 as usize].ty;
                    let root = Root { local: h.local, ty };
                    (h.local, (root, h.itself))
                })
                .collect();
            let sites = found(cx, &f, &roots, ask);
            if sites.is_empty() {
                continue;
            }
            let mut before = match goes_on {
                true => {
                    let mut cuts: FxHashMap<Code, u32> = FxHashMap::default();
                    for (code, s) in leads.iter().flatten() {
                        let at = Before::first_of(cx, *code, s);
                        let cut = cuts.entry(*code).or_insert(at);
                        *cut = at.min(*cut);
                    }
                    Before::with(lits, uses, entry, cuts)
                }
                false => {
                    let mut b = Before::with(lits, uses, Some(d), FxHashMap::default());
                    let mut cuts = FxHashMap::default();
                    for &i in &through {
                        match b.climb(cx, d, &installs[i..=i]) {
                            Some(line) => cuts.extend(super::worker_line::cuts(line)),
                            None => {
                                cuts.clear();
                                break;
                            }
                        }
                    }
                    cuts.insert(Code::Fn(d), cut);
                    b.set_cuts(cuts);
                    if let Some(&call) = spans.iter().min_by_key(|s| s.lo) {
                        let new = |h: &Holder| {
                            let l = &f.body.locals[h.local.0 as usize];
                            let given = f.params.iter().any(|p| p.local == h.local);
                            !given && new_each_turn(&f, call, l.span)
                        };
                        b.first_call(cx, d, call, list.iter().all(new));
                    }
                    b
                }
            };
            let mut late: Vec<Late> = vec![];
            for (local, site) in sites {
                // The call that leads to the install: what it changes, before or after, is said by
                // the body it runs. A function it is given changes what it captured on the workers.
                if spans.contains(&site.span) {
                    for (k, h) in holders.given_on(cx, &f, site.span, local) {
                        if data(cx, k, h.local) && seen.insert((k, h.local)) {
                            bodies.push((k, vec![h]));
                        }
                    }
                    continue;
                }
                let within = innermost(cx, Code::Fn(d), &f, site.span);
                // What an installed function itself changes of what it captured is told of it
                // (`super::changes::check_crossing_changes`), whoever runs it.
                let parents = &installed.confined.parents;
                let mut k = match within {
                    Code::Fn(k) => Some(k),
                    _ => None,
                };
                while let Some(c) = k.filter(|c| *c != d && !installed.told.contains(c)) {
                    k = parents.get(&c).copied();
                }
                if k.is_some_and(|c| c != d) {
                    continue;
                }
                let ty = f.body.locals[local.0 as usize].ty;
                let why = match before.late(cx, within, (site.span, ty)) {
                    None if site.view => None,
                    None => continue,
                    Some(why) => why,
                };
                match late.iter_mut().find(|x| x.local == local) {
                    Some(x) => x.sites.push((site, why)),
                    None => late.push(Late {
                        local,
                        sites: vec![(site, why)],
                    }),
                }
            }
            let at = through.first().map_or(first, |&i| installs[i].1);
            for x in late {
                report(cx, &f, x, at);
            }
        }
    }
}

/// Does a function that returns a `t` give its caller nothing?
fn nothing(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(super::confined::settled(cx, t)), TyKind::Unit)
}

/// Is variable `l` of function `d` one that is written in the program and holds data?
fn data(cx: &Ctx, d: DefId, l: LocalId) -> bool {
    match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => {
            let l = &f.body.locals[l.0 as usize];
            !types::fn_like(cx, l.ty) && !l.name.starts_with('#')
        }
        _ => false,
    }
}

/// The changes body `f` makes to what the variables of `roots` hold.
fn found(cx: &mut Ctx, f: &FnDef, roots: &Roots, ask: &mut Asking) -> Vec<(LocalId, Site)> {
    if !ask.changes(cx, f, roots, (&FxHashSet::default(), &FxHashMap::default())) {
        return vec![];
    }
    let mut memo = ask.memo(true);
    let mut out = vec![];
    changes(cx, f, roots, &FxHashMap::default(), 0, &mut memo, &mut out);
    let site = |(local, span, place, via, _): super::changes::Found| {
        let name = &f.body.locals[local.0 as usize].name;
        (local, Site::of(name, span, &place, via.as_deref()))
    };
    out.into_iter().map(site).collect()
}

/// The error for the changes `x` of a variable of `f` made after the install `at`.
fn report(cx: &mut Ctx, f: &FnDef, x: Late, at: Span) {
    let l = &f.body.locals[x.local.0 as usize];
    let new =
        |s: &(Site, Option<Why>)| !cx.reported_mutations.contains(&(l.name.clone(), s.0.span));
    let sites: Vec<_> = x.sites.into_iter().filter(new).collect();
    let Some(first) = sites.first() else { return };
    let name = &l.name;
    let mut d = Diagnostic::error(
        format!("`{name}` changes after the handler that uses it is installed on the workers, but each worker copied it at the install"),
        first.0.span,
    )
    .with_label(l.span, format!("`{name}` is declared here"));
    let mut named: Vec<Span> = vec![];
    for (s, why) in &sites {
        d = d.with_label(s.span, format!("{}, after the install", s.text));
        if let Some(w) = why.as_ref().filter(|w| !named.contains(&w.span)) {
            named.push(w.span);
            d = d.with_label(w.span, w.text.clone());
        }
        cx.reported_mutations.push((name.clone(), s.span));
    }
    let fix = share_fix(cx, name, l.ty);
    let kept = sites.iter().any(|s| s.1.as_ref().is_some_and(Why::kept));
    // Its calls may all be made before the install, but nothing shows it.
    let help = match kept {
        true => format!("help: make the change itself before the install, not in a function that is kept and called from there, or {fix}"),
        false => format!("help: change it before the install, or {fix}"),
    };
    cx.error(
        d.with_label(at, "a handler is installed on the workers here")
            .with_note("Node keeps one copy for the whole process: the code on the workers would see the change")
            .with_note(help),
    );
}
