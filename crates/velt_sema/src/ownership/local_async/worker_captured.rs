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
use crate::hir::{Def, DefId, FnDef, LocalId};

use super::changes::{changes, Memo, Root, Roots};
use super::fed::Field;
use super::labels::share_fix;
use super::settled::{any_change, asking};
use super::targets::Literals;
use super::types;
use super::worker_holders::{Holder, Holders};
use super::worker_late::{innermost, Before, Why};
use super::worker_places::start_after;
use super::worker_roots::app_fn;
use super::worker_uses::{Code, Uses};
use super::worker_writes::Site;

/// One variable's changes after the install: its name, its place, and each change with why it may
/// be made then.
struct Late {
    local: LocalId,
    sites: Vec<(Site, Option<Why>)>,
}

/// Reports the changes (module docs) of what `holders` found, in the app's bodies. `installs`: those
/// of the program, with the code that makes each.
pub(super) fn check_captured(
    cx: &mut Ctx,
    holders: &mut Holders,
    (lits, uses, fed): (&Rc<Literals>, &Rc<Uses>, Rc<Option<FxHashSet<Field>>>),
    entry: Option<DefId>,
    (installs, first): (&[(Code, Span)], Span),
) {
    let leads: Vec<_> = (installs.iter()).map(|&i| holders.leads(uses, i)).collect();
    let mut bodies = holders.by_body();
    bodies.reverse();
    let mut seen: FxHashSet<(DefId, LocalId)> = (bodies.iter())
        .flat_map(|(d, l)| l.iter().map(|h| (*d, h.local)))
        .collect();
    while let Some((d, list)) = bodies.pop() {
        if !app_fn(cx, d) {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let f = f.clone();
        let through: Vec<usize> = (0..installs.len())
            .filter(|&i| leads[i].contains_key(&Code::Fn(d)))
            .collect();
        let spans: Vec<Span> = (through.iter())
            .flat_map(|&i| leads[i][&Code::Fn(d)].iter().copied())
            .collect();
        // The variables by where their part after the install starts.
        let mut parts: BTreeMap<u32, Vec<Holder>> = BTreeMap::new();
        for h in list {
            let l = &f.body.locals[h.local.0 as usize];
            if types::fn_like(cx, l.ty) || l.name.starts_with('#') {
                continue;
            }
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
            let sites = found(cx, &f, &roots, lits, &fed);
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
                            Some(line) => cuts.extend(line),
                            None => {
                                cuts.clear();
                                break;
                            }
                        }
                    }
                    cuts.insert(Code::Fn(d), cut);
                    b.set_cuts(cuts);
                    b
                }
            };
            let mut late: Vec<Late> = vec![];
            for (local, site) in sites {
                // The call that leads to the install: what it changes, before or after, is said by
                // the body it runs. A function it is given changes what it captured on the workers.
                if spans.contains(&site.span) {
                    for (k, h) in holders.given_on(cx, &f, site.span, local) {
                        if seen.insert((k, h.local)) {
                            bodies.push((k, vec![h]));
                        }
                    }
                    continue;
                }
                let within = innermost(cx, Code::Fn(d), &f, site.span);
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

/// The changes body `f` makes to what the variables of `roots` hold.
fn found(
    cx: &mut Ctx,
    f: &FnDef,
    roots: &Roots,
    lits: &Rc<Literals>,
    fed: &Rc<Option<FxHashSet<Field>>>,
) -> Vec<(LocalId, Site)> {
    let mut ask = asking(lits);
    ask.fed = fed.clone();
    if !any_change(cx, f, roots, &mut ask) {
        return vec![];
    }
    let mut memo = Memo {
        lits: lits.clone(),
        held: true,
        every: true,
        fed: fed.clone(),
        ..Memo::default()
    };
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
    cx.error(
        d.with_label(at, "a handler is installed on the workers here")
            .with_note("Node keeps one copy for the whole process: the code on the workers would see the change")
            .with_note(format!("help: change it before the install, or {fix}")),
    );
}
