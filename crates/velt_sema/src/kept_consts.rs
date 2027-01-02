//! Module constants kept in the module state because of how the program uses them (#1383). A
//! module constant that is only read is evaluated at each use (VIR `global()`); one that a use
//! takes over, modifies or compares by identity would show that each use is a new value, where
//! Node evaluates it once. [`keep`] makes it module state at that use, like a module-level
//! `let`. Once every use is checked, [`keep_readers`] keeps the constants whose initializers
//! read module state that changes: evaluated at each use, they would see those changes.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind as E};

/// Keep module constant `d` in the module state: a use takes its value over (binds, stores or
/// returns it), modifies it or compares it by identity, where a value evaluated at each use
/// would be a different object from the one Node evaluates once. Kept, it is evaluated once like
/// a module-level `let`, and each such use refers to that one object (a move shares it). A
/// `static readonly` field is kept the same way, as Node evaluates it once with its class. Not
/// for a constant of the standard library, `import.meta` (whose fields are read-only), one whose type is an error, or one holding a promise (`driver::promise_in_state`):
/// those keep their errors. Returns whether `d` is module state.
pub(crate) fn keep(cx: &mut Ctx, d: DefId) -> bool {
    let Some(g) = cx.global(d) else { return false };
    if g.stored {
        return true;
    }
    let keepable = g.state == crate::defs::BodyState::Done
        && g.name != velt_syntax::ast::IMPORT_META
        && !cx.modules[g.module].is_std
        && g.ty != cx.ty.error
        && !crate::body::holds_promise_by_value(cx, g.ty, 0);
    // A package's in std's unit, whose code was checked with a value at each use (its own
    // constants that read this one too): this check doesn't count.
    if keepable && cx.is_frozen(d) {
        crate::units::at::check_again(format_args!("it keeps or changes a constant of one"));
        return true;
    }
    if keepable {
        set_stored(cx, d, true);
        cx.kept_consts.push(d);
        cx.made.consts.push(d);
    }
    keepable
}

/// The constants of a check kept for a function that is a part of them ([`keep_for_fn`]).
#[derive(Clone, Default)]
pub(crate) struct ForFns {
    /// The check keeps none.
    off: bool,
    /// Those it kept, which nothing else had by then.
    pub kept: Vec<DefId>,
    /// The parameters only called (`crate::called_params`), found on first use.
    pub called: Option<FxHashSet<velt_common::Span>>,
    /// Those of any function that were asked about (`crate::source_answers::ask_again`).
    pub asked: FxHashSet<velt_common::Span>,
    /// The constants an initializer gives to a function that keeps them, which this check makes
    /// again at each use all the same, each with the initializer ([`say_lost`]).
    lost: Vec<(DefId, velt_common::Span)>,
}

/// [`keep`] for a use of a function that is a part of `d` as a value (`body/expr/per_use.rs`): the
/// function has nothing to write, and only `===` tells it from another, so a check that reports
/// errors starts over without these ([`retry`]). So it does for a constant kept because an
/// initializer gives it to a function that keeps it ([`keep_readers`]). Module state can't be used in a `with` callback,
/// say, which may read another part of `d`.
pub(crate) fn keep_for_fn(cx: &mut Ctx, d: DefId) {
    if !cx.for_fns.off && !changes(cx, d) && keep(cx, d) {
        cx.for_fns.kept.push(d);
    }
}

/// Starts a check that keeps no constant for a function, if `off`.
pub(crate) fn assume(cx: &mut Ctx, off: bool) {
    cx.for_fns.off = off;
}

/// Is the check that ended in `cx` to start over without the constants kept for a function?
pub(crate) fn retry(cx: &Ctx, off: &mut bool) -> bool {
    if *off || cx.for_fns.kept.is_empty() || crate::error_count(cx) == 0 {
        return false;
    }
    *off = true;
    true
}

/// Undo [`keep`] for `kept` (the constants a rolled-back check kept).
pub(crate) fn unkeep(cx: &mut Ctx, kept: Vec<DefId>) {
    for d in kept {
        set_stored(cx, d, false);
    }
}

fn set_stored(cx: &mut Ctx, d: DefId, stored: bool) {
    if let DefInfo::Global(g) = &mut cx.info[d.0 as usize] {
        g.stored = stored;
    }
}

/// Is global `d` module state that the program may change: a module-level `let`, a constant
/// whose value is not a constant (`const seen = new Map()`), or one [`keep`] or
/// [`keep_readers`] kept? Each is one object the program can modify.
pub(crate) fn changes(cx: &Ctx, d: DefId) -> bool {
    cx.global(d).is_some_and(|g| g.stored)
}

/// Once every use is checked: a module constant or `static readonly` field whose initializer
/// reads module state that changes (a module-level `let`, a constant kept there), directly or through the functions it calls,
/// would see those changes if it were evaluated at each use, where Node evaluated it once before
/// them. It is kept in the module state too (evaluated once, in Node's order), and counts as
/// changing for the constants that read it in turn (`const C = getK()` may be `K` itself), until
/// nothing changes (a walk over who reads and calls what, so each is handled once). One that
/// can't be kept (it holds a promise) is an error.
pub(crate) fn keep_readers(cx: &mut Ctx) {
    // In the app's stage of a check by units, std's unit holds only std's constants, which are
    // left out below: not read (reading one of its definitions decodes it).
    let from = match cx.units_stage {
        crate::units::Stage::App => cx.unit_base as usize,
        _ => 0,
    };
    let consts: Vec<DefId> = (from..cx.info.len())
        .map(|i| DefId(i as u32))
        .filter(|&d| {
            cx.global(d).is_some_and(|g| {
                g.init.is_some()
                    && !g.mutable
                    && g.ty != cx.ty.error
                    && !cx.modules[g.module].is_std
            })
        })
        .collect();
    // A constant first checked inside a check that was rolled back keeps what that check's
    // `keep` did: an initializer that takes another constant over (`const B = { a: A }`).
    let mut inits = FxHashMap::default();
    let mut giving = vec![];
    for &d in &consts {
        // Read in place (a finished unit's constants, in a check by units, are never written).
        let DefInfo::Global(g) = &cx.info[d.0 as usize] else {
            continue;
        };
        let Some(init) = &g.init else {
            continue;
        };
        let mut facts = Facts::default();
        crate::visit_ref::expr(init, &mut facts);
        if facts.gives {
            giving.push(init.clone());
        }
        for &a in &facts.shared {
            keep(cx, a);
        }
        inits.insert(d, facts);
    }
    giving.extend(variables_giving(cx, from));
    for init in giving {
        for a in crate::ownership::kept_of_initializer(cx, &init) {
            keep_for_fn(cx, a);
            if cx.for_fns.off && !changes(cx, a) {
                cx.for_fns.lost.push((a, init.span));
            }
        }
    }
    let fns = reachable_fns(cx, &inits);
    // Who reads each global, and who calls or creates each function: a constant or a function
    // that reads changing state makes its readers and callers read it too.
    let mut readers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (&n, facts) in inits.iter().chain(fns.iter()) {
        for &g in &facts.globals {
            readers.entry(g).or_default().push(n);
        }
        for &f in &facts.fns {
            callers.entry(f).or_default().push(n);
        }
    }
    // The constants and functions that read changing state, each handled once.
    let mut reaching: FxHashSet<DefId> = FxHashSet::default();
    let mut work: Vec<DefId> = (readers.iter())
        .filter(|(&g, _)| changes(cx, g))
        .flat_map(|(_, rs)| rs.iter().copied())
        .collect();
    while let Some(n) = work.pop() {
        if !reaching.insert(n) {
            continue;
        }
        if let Some(cs) = callers.get(&n) {
            work.extend(cs.iter().copied());
        }
        if !inits.contains_key(&n) || changes(cx, n) {
            continue;
        }
        // A constant that reads changing state: kept, it changes for its readers in turn.
        if keep(cx, n) {
            if let Some(rs) = readers.get(&n) {
                work.extend(rs.iter().copied());
            }
        } else if let Some(g) = cx.global(n) {
            let (ty, span) = (g.ty, g.src.span);
            crate::body::promise_in_state(cx, n, ty, span);
        }
    }
    unkeep_unread(cx);
}

/// Warns of the constants an initializer gives to a function that keeps them, which this check makes
/// again at each use all the same ([`retry`]: kept, one would be module state where the program reads
/// it under a lock): what is changed through the one that was given is lost for the others. Not of an
/// object that no code of the program writes a field of, nor of one it holds. Once everything is
/// checked: with an error of another kind left, that is why none is kept, not a read under a lock.
pub(crate) fn say_lost(cx: &mut Ctx) {
    let lost = std::mem::take(&mut cx.for_fns.lost);
    if lost.is_empty() || crate::error_count(cx) > 0 {
        return;
    }
    let written = crate::assigned_fields::assigned_objects(cx);
    for (d, at) in lost {
        let Some((ty, name)) = cx.global(d).map(|g| (g.ty, g.name.clone())) else {
            continue;
        };
        let writes = match cx.ty.kind(ty) {
            hir::TyKind::Adt(..) => writes_within(cx, &written, ty, &mut FxHashSet::default()),
            _ => true,
        };
        if !writes {
            continue;
        }
        let d = velt_common::Diagnostic::warning(
            format!("a change through the `{name}` given on here is lost for the rest of the program"),
            at,
        )
        .with_note(format!("`{name}` is a module constant that code under a lock reads, so each use makes it anew, and what is given on is an object of its own"))
        .with_note(format!("read what the lock's callback needs of `{name}` before it, or make both in `main`"));
        cx.error(d);
    }
}

/// Is a field of an object that a value of type `ty` is, or holds, one of those `written`?
fn writes_within(
    cx: &Ctx,
    written: &FxHashSet<DefId>,
    ty: hir::TyId,
    seen: &mut FxHashSet<hir::TyId>,
) -> bool {
    if !seen.insert(ty) {
        return false;
    }
    let mut within = |t: hir::TyId| writes_within(cx, written, t, seen);
    match cx.ty.kind(ty) {
        hir::TyKind::Adt(a, args) => {
            let fields = cx.adt(*a).map(|a| &a.fields[..]).unwrap_or_default();
            written.contains(a)
                || args.iter().any(|t| within(*t))
                || fields.iter().any(|f| within(f.ty))
        }
        hir::TyKind::Option(t, _) | hir::TyKind::Array(t) => within(*t),
        hir::TyKind::Tuple(ts) => ts.iter().any(|t| within(*t)),
        _ => false,
    }
}

/// The initializers of the module-level `let`s and changeable statics from definition `from` on in
/// which a call gets a global as an argument (`let api = new Api(config)`).
fn variables_giving(cx: &Ctx, from: usize) -> Vec<hir::Expr> {
    let mut out = vec![];
    for i in from..cx.info.len() {
        let DefInfo::Global(g) = &cx.info[i] else {
            continue;
        };
        let Some(init) = g.init.as_ref().filter(|_| g.mutable) else {
            continue;
        };
        if cx.modules[g.module].is_std {
            continue;
        }
        let mut facts = Facts::default();
        crate::visit_ref::expr(init, &mut facts);
        if facts.gives {
            out.push(init.clone());
        }
    }
    out
}

/// A constant kept that no live code reads is one again. Lowering evaluates what is in the module
/// state whether or not code reads it, but only code that is live was checked for what it needs of
/// std, and a dependency's is live once the program reaches it (`lazy_std::live_roots`). Nothing
/// sees that it isn't evaluated.
fn unkeep_unread(cx: &mut Ctx) {
    use crate::body::lazy_std::{is_live, lowers};
    // By units each slot is live (`live_units`), once this check is over.
    if cx.units || !lowers(cx) {
        return;
    }
    let mut unread = cx.kept_consts.clone();
    unread.retain(|&d| !is_live(cx, d));
    unkeep(cx, unread);
}

/// What evaluating an expression or a function body may reach: the globals it reads, the
/// functions it calls or creates, the constants it takes over (`Share` of a constant, as
/// `global_read` makes them), and whether a call in it gets a global as an argument.
#[derive(Default)]
struct Facts {
    globals: Vec<DefId>,
    fns: Vec<DefId>,
    shared: Vec<DefId>,
    gives: bool,
}

impl crate::visit_ref::Visit for Facts {
    fn expr(&mut self, e: &hir::Expr) {
        match &e.kind {
            E::Global(d) => self.globals.push(*d),
            E::Closure(c) | E::FnRef(c, _) => self.fns.push(*c),
            E::Call {
                callee: hir::Callee::Def(g, _),
                ..
            } => self.fns.push(*g),
            _ => {}
        }
        if let E::Call { args, .. } | E::New { args, .. } = &e.kind {
            self.gives |= !self.gives && args.iter().any(crate::ownership::roots_global);
        }
        if let E::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
        } = &e.kind
        {
            if let Some(E::Global(d)) = args.first().map(|a| &a.kind) {
                self.shared.push(*d);
            }
        }
    }
}

/// Every function reachable from the initializers `inits`, through the functions they call or
/// create, with its facts (each collected once).
fn reachable_fns(cx: &mut Ctx, inits: &FxHashMap<DefId, Facts>) -> FxHashMap<DefId, Facts> {
    let mut fns: FxHashMap<DefId, Facts> = FxHashMap::default();
    let mut work: Vec<DefId> = inits.values().flat_map(|f| f.fns.iter().copied()).collect();
    while let Some(f) = work.pop() {
        if fns.contains_key(&f) {
            continue;
        }
        let mut facts = Facts::default();
        if let Some(hir::Def::Fn(def)) = cx.defs.get(f.0 as usize).and_then(|d| d.as_ref()) {
            crate::visit_ref::block(&def.body.block, &mut facts);
        }
        work.extend(facts.fns.iter().copied());
        fns.insert(f, facts);
    }
    fns
}
