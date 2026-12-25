//! E2 (#5224): the app's module state changes after a value is installed on the workers. Each
//! worker copies the program's module state at the install (velt/task `installOnWorkers`), so a
//! change made later, by `main` or by anything it starts, is never seen by the code that runs on
//! the workers: Node, with one copy for the process, would see it. Such a change to a variable
//! that code installed on the workers reads is an error, with E1's ways out
//! (`super::worker_writes`).
//!
//! The check starts from each change to such a variable and goes up through every place that may
//! run the code making it (`super::worker_uses`). Each must be shown to run, and to end, before
//! the install; a place in any other form is the error, which names it. Shown to run before it:
//!
//! - the straight line that leads to the install: the entry's statements before the one that
//!   reaches it, through a chain of functions each called once, from a statement of its caller,
//!   and used in no other way;
//! - the top-level statements of imported modules and the initializers of their variables, which
//!   run before the entry, and those of the root module's variables written before the install;
//! - a function that only such code calls, or gives to a std call that runs it before it returns
//!   (`forEach`, `new Promise`) or before the promise it settles does (`then`).
//!
//! What an async function does is done only when something awaits its promise before the install
//! (`super::worker_awaits`: the shapes shown to). Anything else may run after it: a function
//! taken as a value other than by a `const` only ever called (a timer, a callback, a function the program gives to its own), the body of a
//! generator (run by what iterates it), and a method that std or the language calls by itself
//! (`toJSON`, `[Symbol.dispose]()`, `super::worker_implicit`). When the line to the install is not
//! known (installs in two functions, a function on it called twice or taken as a value), so may
//! all of the program's code, but what the entry does before its first statement that may lead to
//! one (`super::worker_nested::first_use`).
//!
//! A change made through a call that is given the variable's value (`fill(cache)`) is made by the
//! functions that call runs (`fill` of `p.then(fill)` too), so those that change what they are given are followed up to it the
//! same way. A variable E1 reports is not reported again.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::{Ctx, Item};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, TyId};
use crate::ownership::local_closures::walk::{self, Visit};

use super::changes::Memo;
use super::fed::Field;
use super::module_installs::initializer;
use super::reach::constructor;
use super::settled::asking;
use super::targets::{held_adts, Literals};
use super::worker_awaits::{call_at, held_calls, Call, Held, HeldCalls, Mode};
use super::worker_callbacks::{named_fn, only_stores};
use super::worker_captured::check_captured;
use super::worker_caught::{holds_promise, Caught};
use super::worker_held::parents;
use super::worker_holders::Holders;
use super::worker_implicit::{as_function, called_by_std, initializers, method_key};
use super::worker_nested::{first_use, nested_installs};
use super::worker_places::{in_loop, place, statement_start};
use super::worker_roots::{app_fn, app_props, app_slot, call_targets, Returns};
use super::worker_unready::{check_unready, entry_reads};
use super::worker_uses::{callback_way, program_classes, shared, Code, Use, Uses, Way};
use super::worker_writes::{
    changed, declared, help_notes, isolate_code, slot_changes, slot_name, Isolate, Site,
};
use super::ValueInstall;

/// Functions above this many in a chain from the entry to the install are not followed.
const MAX_CHAIN: usize = 16;

/// What the program installs.
#[derive(Clone, Copy)]
pub(super) struct Installed<'a> {
    pub(super) isolate: &'a Isolate,
    /// The functions the program runs itself.
    pub(super) app: &'a FxHashSet<DefId>,
    pub(super) values: &'a [ValueInstall],
    /// The installs of the values.
    pub(super) spans: &'a [Span],
}

/// Report E2 for the variables the installed code reads (module docs), and for those it has a copy
/// of (`super::worker_captured`). `e1`: the variables E1 reported, not reported again.
pub(super) fn check_late_writes(
    cx: &mut Ctx,
    installed: Installed,
    (lits, uses, fed): (&Rc<Literals>, Rc<Uses>, Rc<Option<FxHashSet<Field>>>),
    rets: &mut Returns,
    e1: &FxHashSet<DefId>,
) {
    let Installed { isolate, spans, .. } = installed;
    let mut read = reads(cx, isolate);
    let workers: FxHashSet<DefId> = (isolate.fns.iter().copied())
        .filter(|d| !installed.app.contains(d))
        .collect();
    let parents = parents(cx);
    let holders = Holders::find(
        cx,
        (lits, &uses),
        (&isolate.fns, &workers),
        &parents,
        (installed.values, spans),
    );
    read.extend(&holders.slots);
    read.retain(|s| !e1.contains(s));
    let entry_reads = entry_reads(cx, isolate);
    let bodies = holders.by_body();
    if read.is_empty() && entry_reads.is_empty() && bodies.is_empty() {
        return;
    }
    let entry = entry(cx);
    let mut before = Before::with(lits, &uses, entry, FxHashMap::default());
    // An install that only the workers' code makes is of their copy, which `main` changes no more.
    let nested = nested_installs(cx, isolate, &before.uses, spans);
    let outer: Vec<Span> = (spans.iter().copied())
        .filter(|s| !nested.contains(s))
        .collect();
    let spans = if outer.is_empty() { spans } else { &outer };
    if !bodies.is_empty() {
        let installs = installs(cx, spans);
        let walks = (lits, &uses, fed.clone());
        check_captured(cx, &holders, walks, entry, &installs);
    }
    if read.is_empty() && entry_reads.is_empty() {
        return;
    }
    let at = spans[0];
    let unready = check_unready(cx, entry_reads, &before, spans);
    read.retain(|s| !unready.contains(s));
    if read.is_empty() {
        return;
    }
    before.cuts = before.line(cx, spans);
    let in_isolate: FxHashSet<DefId> = (isolate.fns.iter().chain(&isolate.classes))
        .copied()
        .collect();
    let mut codes: Vec<Code> = (cx.unit_fns().into_iter())
        .filter(|&d| app_fn(cx, d) && !in_isolate.contains(&d))
        .map(Code::Fn)
        .collect();
    let classes = program_classes(cx).into_iter();
    codes.extend(
        classes
            .filter(|c| !in_isolate.contains(c))
            .map(Code::Fields),
    );
    let slots = cx.unit_defs().into_iter().map(|i| DefId(i as u32));
    codes.extend(slots.filter(|&d| app_slot(cx, d)).map(Code::Slot));
    let mut found: FxHashMap<DefId, Vec<(Site, Option<Why>)>> = FxHashMap::default();
    let mut order: Vec<DefId> = vec![];
    let mut ask = asking(lits);
    ask.fed = fed.clone();
    for code in codes {
        let Some(f) = body(cx, code) else { continue };
        let mut memo = Memo {
            lits: lits.clone(),
            held: true,
            every: true,
            fed: fed.clone(),
            ..Memo::default()
        };
        let mut sites = slot_changes(cx, &f, rets, (&mut memo, &mut ask));
        sites.retain(|s| read.contains(&s.0));
        for (slot, site) in sites {
            let within = innermost(cx, code, &f, site.span);
            let late = match before.late(cx, within, site.span) {
                None if site.view => None,
                None => continue,
                Some(why) => why,
            };
            let list = found.entry(slot).or_default();
            if list.is_empty() {
                order.push(slot);
            }
            if !list.iter().any(|s| s.0.span == site.span) {
                list.push((site, late));
            }
        }
    }
    for slot in order {
        report(cx, slot, &found[&slot], at);
    }
}

/// The app's variables the installed code reads.
fn reads(cx: &mut Ctx, isolate: &Isolate) -> FxHashSet<DefId> {
    let mut read = FxHashSet::default();
    for &d in &isolate.fns {
        if app_fn(cx, d) {
            if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                walk::block(&f.body.block, &mut Reads { cx, out: &mut read });
            }
        }
    }
    for &c in &isolate.classes {
        if let Some(f) = initializers(cx, c) {
            walk::block(&f.body.block, &mut Reads { cx, out: &mut read });
        }
    }
    read
}

/// The body `code` is.
fn body(cx: &mut Ctx, code: Code) -> Option<FnDef> {
    match code {
        Code::Fn(d) => match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => Some(f.clone()),
            _ => None,
        },
        Code::Fields(c) => initializers(cx, c),
        Code::Slot(g) => {
            let info = cx.global(g)?;
            let init = initializer(cx, g)?.clone();
            let (name, ty, span) = (info.name.clone(), info.ty, info.span);
            Some(as_function(cx, name, ty, vec![init], span))
        }
    }
}

/// Do the top-level statements of module `m` run as the program's entry?
pub(super) fn in_entry(cx: &Ctx, m: usize) -> bool {
    crate::module_scripts::is_root_script(cx, m)
}

/// The closure of `f` (which is `code`) that holds `at`, or `f` itself: a change made to what a
/// closure captured is found in the function that makes the closure.
pub(super) fn innermost(cx: &Ctx, code: Code, f: &FnDef, at: Span) -> Code {
    struct Holding(Span, Option<DefId>);
    impl Visit for Holding {
        fn expr(&mut self, e: &Expr) {
            if let E::Closure(k) = e.kind {
                let s = e.span;
                if s.file == self.0.file && s.lo <= self.0.lo && self.0.hi <= s.hi {
                    self.1 = Some(k);
                }
            }
        }
    }
    let (mut code, mut f) = (code, f);
    loop {
        let mut v = Holding(at, None);
        walk::block(&f.body.block, &mut v);
        let Some(k) = v.1 else { return code };
        let Some(Def::Fn(g)) = &cx.defs[k.0 as usize] else {
            return code;
        };
        (code, f) = (Code::Fn(k), g);
    }
}

/// Why a change may be made after the install: the place that is not shown to run before it.
#[derive(Clone)]
pub(super) struct Why {
    pub(super) span: Span,
    pub(super) text: String,
}

fn why(span: Span, text: &str) -> Why {
    Why {
        span,
        text: text.to_string(),
    }
}

/// The part of the program a call that is given a variable's value runs, in which the functions
/// that change what they are given are followed up to the call.
struct Handed {
    fns: FxHashSet<DefId>,
    /// The functions the call itself runs.
    called: Vec<DefId>,
    /// The call.
    call: Use,
}

/// What runs before the install (module docs).
pub(super) struct Before {
    lits: Rc<Literals>,
    entry: Option<DefId>,
    /// The bodies on the line to the install, each with where its part after the install starts.
    cuts: FxHashMap<Code, u32>,
    /// Is that line known, not just the entry's first part that may lead to an install?
    known: bool,
    pub(super) uses: Rc<Uses>,
    held: FxHashMap<DefId, Rc<HeldCalls>>,
    errors: FxHashMap<DefId, Rc<Caught>>,
    caught: FxHashMap<Code, bool>,
    /// Code shown to run before the install, with what must have settled by then.
    shown: FxHashSet<(Code, Option<Mode>)>,
    /// What each function given a variable's value runs.
    reached: FxHashMap<Vec<DefId>, Rc<Vec<DefId>>>,
}

impl Before {
    /// What runs before the install that `cuts` say the line to, from `entry`.
    pub(super) fn with(
        lits: &Rc<Literals>,
        uses: &Rc<Uses>,
        entry: Option<DefId>,
        cuts: FxHashMap<Code, u32>,
    ) -> Before {
        Before {
            lits: lits.clone(),
            entry,
            cuts,
            known: true,
            uses: uses.clone(),
            held: FxHashMap::default(),
            errors: FxHashMap::default(),
            caught: FxHashMap::default(),
            shown: FxHashSet::default(),
            reached: FxHashMap::default(),
        }
    }

    pub(super) fn set_cuts(&mut self, cuts: FxHashMap<Code, u32>) {
        self.cuts = cuts;
    }

    /// Where the first of the places `spans` of `code` is.
    pub(super) fn first_of(cx: &mut Ctx, code: Code, spans: &[Span]) -> u32 {
        let f = body(cx, code);
        let at = |&s: &Span| f.as_ref().map_or(s.lo, |f| statement_start(f, s));
        spans.iter().map(at).min().unwrap_or(0)
    }

    /// May the change at `at` in `code` be made after the install? The place that is why, if
    /// it is not the change itself.
    pub(super) fn late(&mut self, cx: &mut Ctx, code: Code, at: Span) -> Option<Option<Why>> {
        let f = body(cx, code)?;
        let (runs, from) = place(&f, at);
        let here = || from.map(|s| why(s, "this runs it, after the install"));
        if let Code::Slot(g) = code {
            if self.slot_runs_late(cx, g, runs) {
                return Some(here());
            }
            return self.handed(cx, (code, &f), at, runs).map(Some);
        }
        match self.cuts.get(&code) {
            Some(&cut) if runs >= cut => return Some(here()),
            Some(_) => {}
            None => {
                if self.entry.map(Code::Fn) == Some(code) {
                    return Some(None);
                }
                if let Some(w) = self.up(cx, code, None, None) {
                    return Some(Some(w));
                }
            }
        }
        self.handed(cx, (code, &f), at, runs).map(Some)
    }

    /// May the initializer of module variable `g` run its part at `at` after the install? Those of
    /// the entry's module run between its top-level statements, as they are written.
    fn slot_runs_late(&self, cx: &Ctx, g: DefId, at: u32) -> bool {
        let Some(cut) = self.entry.and_then(|e| self.cuts.get(&Code::Fn(e))) else {
            return true;
        };
        cx.global(g)
            .is_none_or(|g| in_entry(cx, g.module) && at >= *cut)
    }

    /// `code` isn't shown to run to its end before the install, and what it returns to settle:
    /// why. `within`: only the uses there count, up to the call it starts from.
    fn up(
        &mut self,
        cx: &mut Ctx,
        code: Code,
        settle: Option<Mode>,
        within: Option<&Handed>,
    ) -> Option<Why> {
        let mut seen: FxHashSet<(Code, Option<Mode>)> = FxHashSet::default();
        let mut work = vec![(code, settle)];
        while let Some((code, settle)) = work.pop() {
            if within.is_none() && self.shown.contains(&(code, settle)) {
                continue;
            }
            if self.cuts.contains_key(&code) || !seen.insert((code, settle)) {
                continue;
            }
            let mut uses = self.uses.of(code).to_vec();
            if let Some(h) = within {
                // The call's own body: checked by its caller, but for what it returns.
                if code == h.call.from {
                    if let Some(w) = self.up(cx, code, settle, None) {
                        return Some(w);
                    }
                    continue;
                }
                uses.retain(|u| matches!(u.from, Code::Fn(d) if h.fns.contains(&d)));
                if matches!(code, Code::Fn(d) if h.called.contains(&d)) {
                    uses.push(h.call);
                }
            }
            let mut settle = settle;
            if let Code::Fn(d) = code {
                if self.entry == Some(d) {
                    let at = cx.fn_info(d).name_span;
                    return Some(why(
                        at,
                        "no single line of calls leads from here to the install",
                    ));
                }
                if within.is_none() {
                    if let Some(w) = self.unknown(cx, d) {
                        return Some(w);
                    }
                }
                let i = cx.fn_info(d);
                if let (true, Some(u)) = (i.is_generator, uses.first()) {
                    return Some(why(
                        u.span,
                        "a generator's body runs when it is iterated, not at this call",
                    ));
                }
                if i.is_async {
                    // Its promise waits for the one it returns, but for none in an array.
                    if let (Some(Mode::Each), Some(u)) = (settle, uses.first()) {
                        return Some(not_awaited(u.span));
                    }
                    settle = Some(Mode::Whole);
                }
            }
            for u in uses {
                match self.one(cx, settle, &u) {
                    Ok(Some(next)) => work.push(next),
                    Ok(None) => {}
                    Err(w) => return Some(w),
                }
            }
        }
        // Everything `code` is run by was looked at.
        if within.is_none() {
            self.shown.extend(seen);
        }
        None
    }

    /// The use `u` of code whose promises (`settle`) must have settled by the install: the code
    /// that must run before it too, or why `u` may run after it.
    fn one(
        &mut self,
        cx: &mut Ctx,
        settle: Option<Mode>,
        u: &Use,
    ) -> Result<Option<(Code, Option<Mode>)>, Why> {
        let wanted = match (u.way, settle) {
            (Way::Value, _) => {
                return Err(why(
                    u.span,
                    "this function is used as a value, which may be called at any time",
                ))
            }
            (Way::Call, m) => m,
            (Way::Now | Way::Mapped, None) => None,
            (Way::Mapped, Some(Mode::Whole)) => Some(Mode::Each),
            (Way::Settled, None | Some(Mode::Whole)) => Some(Mode::Whole),
            (Way::Now | Way::Mapped | Way::Settled, Some(_)) => return Err(not_awaited(u.span)),
        };
        let late = match u.from {
            Code::Slot(g) => self.slot_runs_late(cx, g, u.at),
            from => self.cuts.get(&from).is_some_and(|&cut| u.at >= cut),
        };
        if late {
            let text = match self.known {
                true => "this runs after the install",
                false => "an install may be made in this call, or before it",
            };
            return Err(why(u.span, text));
        }
        let mut settle = None;
        if let Some(m) = wanted {
            match self.held(cx, u.from).and_then(|h| h.how(u.call, m)) {
                Some(Held::Awaited) => {}
                Some(Held::Returned(m)) => settle = Some(m),
                None => return Err(not_awaited(u.span)),
            }
        }
        // Module start-up is done by the install, and a body on the line to it that returns before
        // its cut never gets there.
        let done = matches!(u.from, Code::Slot(_)) || self.cuts.contains_key(&u.from);
        Ok((!done).then_some((u.from, settle)))
    }

    /// May code this check doesn't see call `d`?
    pub(super) fn unknown(&self, cx: &mut Ctx, d: DefId) -> Option<Why> {
        let at = cx.fn_info(d).name_span;
        if cx.c_exports.iter().any(|e| e.def == d) {
            return Some(why(at, "C code may call this function at any time"));
        }
        let (owner, key) = method_key(cx, d)?;
        let (key, accessor) = (key.to_string(), cx.fn_info(d).is_getter);
        // `Object.assign(…, v)` and the like read what an `any` holds.
        let read = (accessor || crate::defs::is_setter_key(&key))
            && held_adts(cx, &self.lits.clone()).contains(&owner);
        (read || called_by_std(cx, d)).then(|| Why {
            span: at,
            text: format!("`{key}` may run at any time, with no call written for it"),
        })
    }

    /// The change at `at` in `code` is a call given the variable's value: a function it runs that
    /// changes what it is given, and is not shown to have done so before the install.
    fn handed(
        &mut self,
        cx: &mut Ctx,
        (code, f): (Code, &FnDef),
        at: Span,
        runs: u32,
    ) -> Option<Why> {
        let mut calls = CallsAt(at, vec![]);
        walk::block(&f.body.block, &mut calls);
        let mut all = vec![];
        for (callee, args, ty, call_of) in calls.1 {
            let called = match &callee {
                Made::Call(c) => {
                    // What std runs with the value (`p.then(fill)`); `table.set("a", f)` runs none.
                    let named = |a: &Expr| named_fn(cx, &f.body.block, a);
                    let given = match only_stores(cx, c) {
                        true => vec![],
                        false => args.iter().filter_map(named).collect(),
                    };
                    all.push((given, callback_way(cx, c), ty, call_of));
                    call_targets(cx, &self.lits.clone(), c, &args)
                }
                Made::New(c) => constructor(cx, *c).into_iter().collect(),
            };
            let std = |d: &DefId| cx.modules[cx.fn_info(*d).module].is_std;
            // A function of the program is looked into for what it does with what it is given.
            if !called.iter().all(std) {
                all.pop();
            }
            all.push((called, Way::Call, ty, call_of));
        }
        for (mut called, way, ty, call_of) in all {
            called.retain(|&d| !cx.modules[cx.fn_info(d).module].is_std);
            if called.is_empty() {
                continue;
            }
            let fns = match self.reached.get(&called) {
                Some(r) => r.clone(),
                None => {
                    let roots = called.iter().copied();
                    let r = Rc::new(isolate_code(cx, &self.lits.clone(), &self.uses, roots).fns);
                    self.reached.insert(called.clone(), r.clone());
                    r
                }
            };
            let handed = Handed {
                fns: fns.iter().copied().collect(),
                called,
                call: Use {
                    from: code,
                    span: at,
                    call: call_of,
                    ty,
                    at: runs,
                    way,
                },
            };
            for &g in fns.iter() {
                let Some(i) = cx.try_fn(g) else { continue };
                if cx.modules[i.module].is_std || i.modified_params | i.modified_captures == 0 {
                    continue;
                }
                if let Some(w) = self.up(cx, Code::Fn(g), None, Some(&handed)) {
                    return Some(w);
                }
            }
        }
        None
    }

    /// Which calls of `code` are awaited (`super::worker_awaits`); `None` where nothing can be.
    fn held(&mut self, cx: &mut Ctx, code: Code) -> Option<Rc<HeldCalls>> {
        let Code::Fn(d) = code else { return None };
        if let Some(h) = self.held.get(&d) {
            return Some(h.clone());
        }
        let errors = self.errors(cx, d)?;
        let given = self.caught(cx, code);
        let all = given && self.throws(cx, d);
        let end = self.cuts.get(&code).copied();
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return None;
        };
        let h = Rc::new(held_calls(cx, f, end, &errors, (all, given)));
        self.held.insert(d, h.clone());
        Some(h)
    }

    /// Where function `d` may catch an error.
    fn errors(&mut self, cx: &Ctx, d: DefId) -> Option<Rc<Caught>> {
        if let Some(c) = self.errors.get(&d) {
            return Some(c.clone());
        }
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return None;
        };
        let c = Rc::new(Caught::of(cx, f));
        self.errors.insert(d, c.clone());
        Some(c)
    }

    fn throws(&self, cx: &Ctx, d: DefId) -> bool {
        match &cx.defs[d.0 as usize] {
            // What an async function rejects with is in the type of its call (`Caught::catches`).
            Some(Def::Fn(f)) => f.is_async || f.throws.is_some_and(|t| t != cx.ty.never),
            _ => true,
        }
    }

    /// May an error `code` throws be caught by what runs it, before the install?
    fn caught(&mut self, cx: &Ctx, code: Code) -> bool {
        if let Some(&c) = self.caught.get(&code) {
            return c;
        }
        let mut seen = FxHashSet::default();
        let mut work = vec![code];
        let mut out = false;
        while let Some(c) = work.pop() {
            // An error out of the line to the install ends the program.
            if !seen.insert(c) || self.cuts.contains_key(&c) {
                continue;
            }
            for u in self.uses.of(c).to_vec() {
                match u.from {
                    Code::Fn(d) => {
                        let errors = self.errors(cx, d);
                        out |= errors.is_none_or(|e| e.catches(cx, &u));
                        // A function that throws nothing may return a promise that rejects.
                        if self.throws(cx, d) || holds_promise(cx, u.ty) {
                            work.push(u.from);
                        }
                    }
                    Code::Fields(_) => work.push(u.from),
                    Code::Slot(_) => {}
                }
            }
        }
        self.caught.insert(code, out);
        out
    }

    /// The bodies on the straight line from the entry to the install, each with where its part
    /// after the install starts (module docs). When the line is not known, the entry alone, with
    /// its first part that may lead to an install; none when that isn't known either.
    fn line(&mut self, cx: &mut Ctx, spans: &[Span]) -> FxHashMap<Code, u32> {
        if let Some(line) = self.from_entry(cx, spans) {
            return line;
        }
        self.known = false;
        let Some(entry) = self.entry else {
            return FxHashMap::default();
        };
        // The entry called again runs all of it after an install.
        if !self.uses.of(Code::Fn(entry)).is_empty() {
            return FxHashMap::default();
        }
        let installs = installs(cx, spans);
        let first = first_use(cx, self, entry, &installs);
        (first.into_iter().map(|at| (Code::Fn(entry), at))).collect()
    }

    /// Where the entry's part after the last of the installs starts, when the line to each is
    /// known.
    pub(super) fn last_install(&self, cx: &mut Ctx, spans: &[Span]) -> Option<u32> {
        let entry = Code::Fn(self.entry?);
        let mut last = None;
        for s in spans {
            if self.of_another(cx, *s, spans) {
                continue;
            }
            let cuts = self.from_entry(cx, std::slice::from_ref(s))?;
            last = last.max(Some(*cuts.get(&entry)?));
        }
        last
    }

    /// Is the install at `s` a package's own, made only while another of `spans` is (what `serve`
    /// installs around the handler the program gives it)?
    fn of_another(&self, cx: &mut Ctx, s: Span, spans: &[Span]) -> bool {
        let others = spans.iter().filter(|&&i| i != s);
        let within =
            |x: Span| (others.clone()).any(|i| i.file == x.file && i.lo <= x.lo && x.hi <= i.hi);
        // A package's install is known by the closure it installs.
        let fns = cx.unit_fns().into_iter();
        let mut work: Vec<Code> = fns
            .filter(|d| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.span == s))
            .map(Code::Fn)
            .collect();
        if work.is_empty() {
            return false;
        }
        let mut seen: FxHashSet<Code> = FxHashSet::default();
        while let Some(code) = work.pop() {
            if !seen.insert(code) {
                continue;
            }
            let Code::Fn(d) = code else { return false };
            if app_fn(cx, d) || self.unknown(cx, d).is_some() {
                return false;
            }
            // One of the package's that nothing uses isn't run.
            let uses = self.uses.of(code).iter().filter(|u| !within(u.span));
            work.extend(uses.map(|u| u.from));
        }
        true
    }

    fn from_entry(&self, cx: &mut Ctx, spans: &[Span]) -> Option<FxHashMap<Code, u32>> {
        let entry = self.entry?;
        // One called again (`await main();` in `main`) installs again after it.
        if !self.uses.of(Code::Fn(entry)).is_empty() {
            return None;
        }
        let installs = installs(cx, spans);
        self.climb(cx, entry, &installs)
    }

    /// The bodies on the straight line from `entry` to the installs `installs`, as
    /// [`Before::line`].
    pub(super) fn climb(
        &self,
        cx: &mut Ctx,
        entry: DefId,
        installs: &[(Code, Span)],
    ) -> Option<FxHashMap<Code, u32>> {
        // The function the installs are in, then each caller up to the entry.
        let mut at = installs.first()?.0;
        if installs.iter().any(|i| i.0 != at) {
            return None;
        }
        let mut span = installs.iter().map(|i| i.1).min_by_key(|s| s.lo)?;
        let mut out = FxHashMap::default();
        loop {
            let d = match at {
                Code::Fn(d) => d,
                // `const inst = installOnWorkers(…);` of the entry's module.
                Code::Slot(g) if cx.global(g).is_some_and(|g| in_entry(cx, g.module)) => {
                    out.insert(Code::Fn(entry), body(cx, at)?.body.block.stmts[0].span.lo);
                    return Some(out);
                }
                _ => return None,
            };
            let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
                return None;
            };
            // A call in a loop runs its callee's part before the install again after it.
            if at != installs[0].0 && in_loop(f, span) {
                return None;
            }
            out.insert(Code::Fn(d), statement_start(f, span));
            if d == entry {
                return Some(out);
            }
            let [only] = self.uses.of(Code::Fn(d)) else {
                return None;
            };
            let unknown = f.is_generator || self.unknown(cx, d).is_some();
            if unknown || only.way != Way::Call || out.len() >= MAX_CHAIN {
                return None;
            }
            (at, span) = (only.from, only.span);
            if out.contains_key(&at) {
                return None;
            }
        }
    }
}

/// The installs at `spans`, each with the code that makes it.
fn installs(cx: &mut Ctx, spans: &[Span]) -> Vec<(Code, Span)> {
    let mut installs: Vec<(Code, Span)> = vec![];
    for d in cx.unit_fns() {
        if cx.modules[cx.fn_info(d).module].is_std {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut v = Installs(spans, vec![]);
        walk::block(&f.body.block, &mut v);
        installs.extend(v.1.into_iter().map(|s| (Code::Fn(d), s)));
    }
    for i in cx.unit_defs() {
        let g = Code::Slot(DefId(i as u32));
        if let (true, Some(f)) = (app_slot(cx, DefId(i as u32)), body(cx, g)) {
            let mut v = Installs(spans, vec![]);
            walk::block(&f.body.block, &mut v);
            installs.extend(v.1.into_iter().map(|s| (g, s)));
        }
    }
    installs
}

fn not_awaited(call: Span) -> Why {
    why(
        call,
        "this call starts that work, and nothing awaits it on every path to the install",
    )
}

/// The calls and `new`s at a span, with their arguments and the type of their value.
struct CallsAt(Span, Vec<(Made, Vec<Expr>, TyId, Call)>);

enum Made {
    Call(Callee),
    New(DefId),
}

impl Visit for CallsAt {
    fn expr(&mut self, e: &Expr) {
        if e.span != self.0 {
            return;
        }
        match &e.kind {
            E::Call { callee, args } => {
                (self.1).push((Made::Call(callee.clone()), args.clone(), e.ty, call_at(e)))
            }
            E::New { def, args, .. } => {
                self.1
                    .push((Made::New(*def), args.clone(), e.ty, call_at(e)))
            }
            _ => {}
        }
    }
}

/// A body's installs: the calls at the spans given.
pub(super) struct Installs<'a>(pub(super) &'a [Span], pub(super) Vec<Span>);

impl Visit for Installs<'_> {
    fn expr(&mut self, e: &Expr) {
        if matches!(e.kind, E::Call { .. }) && self.0.contains(&e.span) {
            self.1.push(e.span);
        }
    }
}

/// The program's entry: the root's top-level statements, or its `main`.
fn entry(cx: &Ctx) -> Option<DefId> {
    let items = &cx.scopes.get(cx.root)?.items;
    let item = (items.get(velt_syntax::SCRIPT_MAIN)).or_else(|| items.get("main"));
    match item {
        Some(Item::Def(d)) if cx.try_fn(*d).is_some() => Some(*d),
        _ => None,
    }
}

/// The app's variables a body reads, and the functions whose properties it may read: those it
/// takes as a dynamic value.
struct Reads<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: &'a mut FxHashSet<DefId>,
}

impl Visit for Reads<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Global(d) if app_slot(self.cx, *d) => {
                self.out.insert(*d);
            }
            E::ToDyn { expr, .. } => {
                if let E::FnRef(d, _) = shared(expr).kind {
                    if app_props(self.cx, d) {
                        self.out.insert(d);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The error for variable `slot` and the changes found after the install `at`.
/// Each change comes with the place that is not shown to run before the install.
fn report(cx: &mut Ctx, slot: DefId, sites: &[(Site, Option<Why>)], at: Span) {
    let name = slot_name(cx, slot);
    let declared = declared(cx, slot);
    let what = changed(cx, slot, &name);
    let mut d = Diagnostic::error(
        format!("{what} changes after the handler is installed on the workers, but each worker copied it at the install"),
        sites[0].0.span,
    );
    if let Some(span) = declared {
        d = d.with_label(span, format!("`{name}` is declared here"));
    }
    let mut named: Vec<Span> = vec![];
    for (s, why) in sites {
        d = d.with_label(s.span, format!("{}, after the install", s.text));
        if let Some(w) = why.as_ref().filter(|w| !named.contains(&w.span)) {
            named.push(w.span);
            d = d.with_label(w.span, w.text.clone());
        }
    }
    d = d
        .with_label(at, format!("the handler is installed on the workers here, and reads `{name}`"))
        .with_note("Node keeps one copy for the whole process: the code on the workers would see the change");
    let d = help_notes(cx, slot, &name, d);
    cx.error(d);
}
