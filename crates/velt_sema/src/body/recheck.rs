//! Checking a function body again: what a check adds to the context, and how to undo it.
//!
//! A body is checked again when its first check learned something the check itself needed:
//! the inferred return type of a recursive function (`recursion`), or the integer type of a
//! local declared from a literal (`literal_locals`). Before that, what the first check added
//! (diagnostics, deferred checks, closures, IDE records) is dropped:
//! - after a recursive function's first pass everything is dropped, and the bodies checked
//!   meanwhile are checked again when next needed (their types may depend on the placeholder);
//! - after a literal-local pass only the body's own additions are dropped. Bodies it checked
//!   meanwhile (`ensure_body` of a callee) don't depend on its locals, so they keep their
//!   results: each one's additions form a contiguous part of the lists, recorded in its [`Frame`]
//!   (`recheck_parts`), as those of what is made once per program ([`made_once`]) do. The
//!   closures it created are created again in order, their definitions (and names) reused.

use super::notes::{Checked, Lens, Lists, Made, Node, Noted, Of};
use crate::ctx::Ctx;
use crate::defs::{BodyState, RetSource};
use crate::hir::{Def, DefId, TyId, TyKind};
use rustc_hash::FxHashSet;
use velt_common::Diagnostic;

#[path = "once_done.rs"]
pub(in crate::body) mod once_done;
#[path = "recheck_places.rs"]
mod places;
#[path = "recheck_records.rs"]
mod records;
pub(in crate::body) use places::ListPlaces;
pub(crate) use records::{
    code_place, forget_all, leave_empty, made_otherwise, put_back, recorded_at, to_leave, Records,
};

/// One body being checked (`Ctx::rechecks`, innermost last), or something else whose notes are
/// kept apart (`super::notes`).
#[derive(Clone, Default)]
pub(crate) struct Frame {
    /// The lists of the check around it.
    pub(super) saved: Noted,
    /// What was checked meanwhile, and what is made once per program at its first use
    /// ([`made_once`]), in the order they ended.
    pub(super) children: Vec<Node>,
    /// Closures of a rolled-back check, for the next check to create again (last first).
    reuse: Vec<DefId>,
    /// The body's place among those being checked (`Ctx::checking`).
    at: usize,
    /// Its number, by which a place in its lists is told from one in another's ([`Place`]).
    pub(super) id: u32,
    /// How many bodies and constants were checked when it started.
    started: usize,
    /// All definitions then.
    defs: usize,
    /// How many function types were waiting for their conversion function then.
    views: usize,
    /// The outermost place of what was read here before its type was known ([`read_open`]).
    open: Option<usize>,
    /// The same of the constants a trial is finding the type of: the outermost's place among them
    /// (`Ctx::typing_globals`).
    typing: Option<usize>,
    /// The functions whose throws were read here while they were being checked themselves.
    throws_read: Vec<DefId>,
}

/// The start of a body's check, or a moment in it, to roll back to.
pub(crate) struct Mark {
    /// How long the body's own lists were.
    lens: Lens,
    /// The body's function and how many of its closures were numbered then (`None`: a mark
    /// inside a body, which only `rollback` uses).
    closures: Option<(String, Option<u32>)>,
    /// How many bodies and other things the body had checked by then.
    children: usize,
    /// All definitions then.
    defs: usize,
    pending_methods: usize,
}

impl Mark {
    /// The start of the check of `def`'s body, which [`enter`] has just begun.
    pub(crate) fn new(cx: &Ctx, def: DefId) -> Self {
        let name = cx.fn_info(def).name.clone();
        let count = cx.closure_counts.get(&name).copied();
        Mark {
            closures: Some((name, count)),
            ..Mark::here(cx)
        }
    }

    /// The lists as they are now, inside the body being checked: for a try that may be undone
    /// with `rollback` (`expr/jsx/list_fold.rs`).
    pub(crate) fn here(cx: &Ctx) -> Self {
        Mark {
            lens: Lens::now(cx),
            closures: None,
            children: children(cx).len(),
            defs: cx.info.len(),
            pending_methods: cx.type_level.expanded.pending_methods.len(),
        }
    }

    /// How many diagnostics the check had then.
    pub(crate) fn diags(&self) -> usize {
        self.lens.diags as usize
    }

    /// The diagnostics the check since the mark reported itself. Those of the bodies it checked on
    /// demand meanwhile are theirs: a trial doesn't fail for them, and its rollback unchecks those
    /// bodies, whose next check reports them again, or keeps them with what they reported (#4945).
    pub(crate) fn own_diags<'a>(&self, cx: &'a Ctx) -> impl Iterator<Item = &'a Diagnostic> {
        cx.diags.iter().skip(self.diags())
    }

    /// Did the check since the mark report a diagnostic of its own ([`Self::own_diags`])?
    pub(crate) fn own_failed(&self, cx: &Ctx) -> bool {
        self.own_diags(cx).next().is_some()
    }

    /// Did the check since the mark report an error of its own ([`Self::own_diags`])?
    pub(crate) fn own_errors(&self, cx: &Ctx) -> bool {
        self.own_diags(cx).any(|d| d.is_error())
    }

    /// Undoes everything since the mark: the diagnostics, deferred checks, closures and IDE
    /// records added, and the bodies checked (they are unchecked again).
    pub(crate) fn rollback(&self, cx: &mut Ctx) {
        self.undo(cx, |_, _| false);
    }

    /// [`Self::rollback`] of a try (a mark inside a body, [`Self::here`]) that is checked for
    /// real afterwards, keeping the bodies it had checked on demand: they don't depend on the
    /// try's locals, and unchecking them made each link of a chain of such tries check the rest
    /// of the chain twice (#5545). Not those of functions the try itself created, which go with it.
    pub(crate) fn rollback_keeping_bodies(&self, cx: &mut Ctx) {
        // One that read a type not known yet is checked again, when it may be; so are those
        // after it, which may have read its.
        let mut known = true;
        let defs = self.defs;
        self.undo(cx, |_, n| {
            known &= !n.open;
            known
                && match &n.of {
                    Of::Body(d, _) => (d.0 as usize) < defs,
                    Of::Global(..) | Of::Once => true,
                }
        });
    }

    /// [`Self::rollback`], but for what `keep` holds for.
    fn undo(&self, cx: &mut Ctx, mut keep: impl FnMut(&Ctx, &Node) -> bool) {
        cx.type_level
            .expanded
            .pending_methods
            .truncate(self.pending_methods);
        let since = split_children(cx, self.children);
        // Outside every body their notes are in the lists already, among the others.
        let outside = cx.rechecks.is_empty();
        let (mut kept, mut dropped) = (vec![], vec![]);
        for n in since {
            match !outside && keep(cx, &n) {
                true => kept.push(n),
                false => dropped.push(n),
            }
        }
        let closures = drop_notes(cx, &self.lens, &dropped, &kept, true);
        let mut still: Vec<DefId> = vec![];
        for n in &kept {
            n.each(&mut |n| still.extend(n.noted.closures()));
        }
        renumber(cx, &closures, &still);
        for n in &dropped {
            n.each(&mut |n| uncheck(cx, n));
        }
        self.restore_children(cx, kept);
    }

    /// A trial can truncate one list just before the mark, then grow it
    /// again before checking a child. Cut the joined suffix: a child from
    /// before the mark may stand past it too. Only the positions change,
    /// never the writes that the children kept in their own lists.
    fn restore_children(&self, cx: &mut Ctx, kept: Vec<Node>) {
        if kept.is_empty() {
            return;
        }
        let children = children_mut(cx);
        children.extend(kept);
        cut_children(children, self.lens);
    }

    /// Undoes what the body's own check added since its start, keeping what it checked meanwhile,
    /// and what is made once. Its closures are created again by the next check
    /// (`reuse_closure`).
    pub(crate) fn rollback_own(&self, cx: &mut Ctx) {
        cx.type_level
            .expanded
            .pending_methods
            .truncate(self.pending_methods);
        let kept = split_children(cx, self.children);
        let closures = drop_notes(cx, &self.lens, &[], &kept, false);
        self.restore_children(cx, kept);
        if let Some(frame) = cx.rechecks.last_mut() {
            frame.reuse = closures.into_iter().rev().collect();
        }
        if let Some((name, count)) = &self.closures {
            match count {
                Some(n) => cx.closure_counts.insert(name.clone(), *n),
                None => cx.closure_counts.remove(name),
            };
        }
    }
}

/// What the check that runs has checked meanwhile. Outside every body: what was checked since the
/// lists were read last, whose notes are written out already.
fn children<'a>(cx: &'a Ctx) -> &'a [Node] {
    match cx.rechecks.last() {
        Some(f) => &f.children,
        None => &cx.checked,
    }
}

fn children_mut<'a>(cx: &'a mut Ctx) -> &'a mut Vec<Node> {
    match cx.rechecks.last_mut() {
        Some(f) => &mut f.children,
        None => &mut cx.checked,
    }
}

fn split_children(cx: &mut Ctx, at: usize) -> Vec<Node> {
    let v = children_mut(cx);
    v.split_off(at.min(v.len()))
}

/// `n`, whose notes are gone, is unchecked: a body or a constant is checked again when it is next
/// needed (the closures of a constant's initializer are gone with it, #1475).
fn uncheck(cx: &mut Ctx, n: &Node) {
    match &n.of {
        Of::Body(g, c) => {
            cx.defs[g.0 as usize] = None;
            let ret = cx.fn_info(*g).ret;
            // A result with an object literal of the body's in it, whose type is an interface of that
            // check's own, is no type the next check's literal has.
            let again = cx.ty.has_error(ret) || c.inferred && holds_own_literal(cx, ret);
            // As one not inferred yet is declared (`collect::sigs`).
            let unknown = match *cx.ty.kind(ret) {
                TyKind::Promise(_, e) => cx.ty.intern(TyKind::Promise(cx.ty.error, e)),
                _ => cx.ty.error,
            };
            let f = cx.fn_info_mut(*g);
            f.state = BodyState::Unchecked;
            if c.inferred && again {
                f.ret_source = RetSource::Body;
                if !f.is_generator {
                    f.ret = unknown;
                }
            }
        }
        Of::Global(g, _) => {
            if let crate::defs::DefInfo::Global(g) = &mut cx.info[g.0 as usize] {
                g.state = BodyState::Unchecked;
                g.init = None;
            }
        }
        Of::Once => {}
    }
}

/// Is `t`, or a part of it, the interface of its own that an object literal with accessors has?
fn holds_own_literal(cx: &mut Ctx, t: TyId) -> bool {
    let (mut todo, mut seen) = (vec![t], FxHashSet::default());
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        if matches!(cx.ty.kind(t), TyKind::Dyn(d, _) if cx.literal_ifaces.contains(d)) {
            return true;
        }
        todo.extend(crate::types::contents(cx.ty.kind(t)));
        todo.extend(cx.union_members(t).into_iter().flatten());
    }
    false
}

/// Drops what the check noted since `at`, and what `dropped`, checked meanwhile, did; `kept` was
/// too and stays. Returns the closures they created. `all`: they are created anew by the next
/// check, not defined again in the same definitions.
fn drop_notes(cx: &mut Ctx, at: &Lens, dropped: &[Node], kept: &[Node], all: bool) -> Vec<DefId> {
    let own = Lists::since(cx, at);
    if cx.rechecks.is_empty() {
        cx.keep_type_orders(at.key_orders as usize, &own.key_orders);
    }
    cx.type_level.expanded.types.clear(); // Resolved again, what they note is noted again.
    let (mut made, mut closures) = (Made::default(), vec![]);
    for n in dropped {
        n.each(&mut |n| {
            n.noted.made().into_iter().for_each(|m| made.add(m));
            closures.extend(n.noted.closures());
        });
    }
    made.add(&own.made);
    closures.extend(own.closures);
    // A constant the undone check kept in the module state isn't listed again by a kept body
    // that relies on it.
    let consts = std::mem::take(&mut made.consts);
    match kept.is_empty() {
        true => {
            cx.kept_consts.retain(|d| !consts.contains(d));
            crate::kept_consts::unkeep(cx, consts);
        }
        false => cx.made.consts.extend(consts),
    }
    drop_made(cx, made, closures, all)
}

/// Drops what `made` lists of what every body can find, and the `closures`; returns these, but for
/// those that stay ([`keep_impl_fns`]).
fn drop_made(cx: &mut Ctx, made: Made, closures: Vec<DefId>, all: bool) -> Vec<DefId> {
    let Made {
        fns,
        values,
        reported,
        once,
        consts: _,
    } = made;
    once_done::undone(cx, once);
    cx.rec.reported.retain(|d| !reported.contains(d));
    let fns = keep_impl_fns(cx, fns);
    // A trial can be the first to ask for a list, as in
    // Object.fromEntries(Object.entries(o)). Drop its pending entry with
    // the function or the next use will call the discarded definition.
    if !fns.is_empty() {
        cx.kept_lists.take_made(&fns);
    }
    let (stay, closures): (Vec<DefId>, Vec<DefId>) =
        (closures.into_iter()).partition(|c| cx.object_impls.keeps(*c));
    cx.closure_defs.extend(stay);
    for &c in &closures {
        forget_closure(cx, c);
    }
    if !closures.is_empty() {
        // A generator's wrapper made by the undone check is made again at its next use.
        (cx.generator_values).retain(|_, (c, _)| !closures.contains(c));
    }
    if !values.is_empty() {
        let list = std::mem::take(&mut cx.objects.class_values);
        let (gone, stay) = list.into_iter().partition(|(_, g)| values.contains(g));
        cx.objects.class_values = stay;
        cx.drop_class_values(gone);
    }
    for d in fns {
        if all || !closures.contains(&d) {
            drop_orphan(cx, d);
        }
    }
    closures
}

/// Of the functions `fns` created since a mark being rolled back, those of the interface
/// implementations made for object types meanwhile (`crate::object_ifaces`) stay: the
/// implementations do (`Ctx::object_iface_impl` finds them again, and so does `find_impl`), so
/// their functions stay defined (#1952). So do the functions of std modules added meanwhile
/// (`crate::std_load`, [`Ctx::collected`]): the modules stay, and a body of theirs checked later
/// is one of the program's, which the passes over `cx.fn_defs` must see (`soften_moves`, #4476).
/// They go back to `cx.fn_defs`; the others are returned.
fn keep_impl_fns(cx: &mut Ctx, fns: Vec<DefId>) -> Vec<DefId> {
    if fns.is_empty() {
        return fns;
    }
    let gone: rustc_hash::FxHashSet<DefId> = fns.iter().copied().collect();
    cx.fn_defs.retain(|d| !gone.contains(d));
    let (kept, dropped): (Vec<DefId>, Vec<DefId>) =
        (fns.into_iter()).partition(|d| cx.object_impls.keeps(*d) || cx.collected(*d));
    cx.fn_defs.extend(&kept);
    cx.made.fns.extend(kept);
    dropped
}

/// The function `d`, created by a check that was rolled back, is referenced by nothing: its
/// body and captures are emptied so that passes over every definition (move checking) find
/// nothing in it. (A function without a body would be an extern declaration.)
fn drop_orphan(cx: &mut Ctx, d: DefId) {
    // A function's value entry made in the rolled-back check is made again at its next use.
    cx.value_entries.retain(|_, e| *e != d);
    // (Not the declaration of a hook in a linked object: it never has one.)
    if let Some(Def::Fn(f)) = &mut cx.defs[d.0 as usize] {
        cx.rec.orphans.insert(d);
        f.body.block.stmts.clear();
        f.body.block.value = None;
        f.captures.clear();
        if closure_number(&f.name).is_some() {
            unname(cx, &[d]);
        }
    }
}

/// The closures `gone` of undone checks have names no closure has, unless they are made again: the
/// definition of one that a try made or an edit took out stays, and its name may be another one's then
/// (`closure_names.rs`). It says whose they were, by which two checks are compared (`interface`).
fn unname(cx: &mut Ctx, gone: &[DefId]) {
    for c in gone {
        if let Some(Def::Fn(f)) = &mut cx.defs[c.0 as usize] {
            f.name = crate::interface::taken_out(&f.name, *c);
        }
    }
}

/// What a check that is undone noted of closure `c`: the next check may make another closure in
/// the same definition ([`reuse_closure`]), for which none of it holds. A closure of an overload
/// that was tried and not taken left its conversion to that overload's parameter type to the
/// closure of the one taken (#5494).
fn forget_closure(cx: &mut Ctx, c: DefId) {
    cx.callback_wrappers.remove(&c);
    cx.dynamic_fn_closures.remove(&c);
    cx.forget_closure_def(c);
    cx.generic_fns.fresh.remove(&c);
    cx.generic_fns.wrappers.remove(&c);
}

/// A closure definition to create the closure `name` in (`None`: allocate a new one): one of
/// the rolled-back check of the body being checked, or the one a rolled-back try created
/// under that name.
pub(crate) fn reuse_closure(cx: &mut Ctx, name: &str) -> Option<DefId> {
    match cx.rechecks.last_mut().and_then(|f| f.reuse.pop()) {
        Some(d) => Some(d),
        None => cx.dropped_closures.remove(name),
    }
}

/// The closures `old` that an earlier check of a body made, which is checked again from the start
/// (`units::glue`): its next check creates them again in the same definitions, under the same
/// names, as the check after a rollback does ([`renumber`]).
pub(crate) fn reuse_closures(cx: &mut Ctx, old: &[DefId]) {
    for &c in old {
        forget_closure(cx, c);
    }
    renumber(cx, old, &[]);
}

/// After the check [`reuse_closures`] prepared: the closures of `old` it did not make again,
/// which nothing references now (as [`drop_orphan`] leaves them). Whether each was made again.
pub(crate) fn drop_unmade_closures(cx: &mut Ctx, old: &[DefId]) -> Vec<bool> {
    old.iter()
        .map(|&c| {
            let name = cx.fn_info(c).name.clone();
            if cx.dropped_closures.get(&name) != Some(&c) {
                return true;
            }
            cx.dropped_closures.remove(&name);
            drop_orphan(cx, c);
            false
        })
        .collect()
}

/// The closures `dropped` of a rolled-back check are numbered again from where they started,
/// and kept by name for the check that creates them again (`reuse_closure`): a closure's
/// name doesn't depend on what was tried, or which program reached its function first
/// (#1838). A function whose closure was `kept` meanwhile with a later number keeps counting.
fn renumber(cx: &mut Ctx, dropped: &[DefId], kept: &[DefId]) {
    let mut first: Vec<(String, u32)> = vec![];
    for &c in dropped {
        let name = cx.fn_info(c).name.clone();
        let Some((parent, n)) = closure_number(&name) else {
            continue;
        };
        match first.iter_mut().find(|(p, _)| p == parent) {
            Some((_, m)) => *m = (*m).min(n),
            None => first.push((parent.to_string(), n)),
        }
        cx.dropped_closures.insert(name, c);
    }
    for (parent, n) in first {
        let taken = kept.iter().any(|&k| {
            closure_number(&cx.fn_info(k).name).is_some_and(|(p, m)| p == parent && m >= n)
        });
        if !taken {
            cx.closure_counts.insert(parent, n);
        }
    }
}

/// `f::{closure#3}`: `f` and 3.
fn closure_number(name: &str) -> Option<(&str, u32)> {
    let at = name.rfind("::{closure#")?;
    let n = name[at + "::{closure#".len()..].strip_suffix('}')?;
    Some((&name[..at], n.parse().ok()?))
}

/// A check whose notes are kept apart starts: a body's, a constant's, or of what is made once.
pub(crate) fn enter(cx: &mut Ctx) {
    let at = cx.checking.len();
    let saved = Noted::take(cx);
    cx.rec.frames += 1;
    cx.rechecks.push(Frame {
        saved,
        id: cx.rec.frames,
        at,
        started: cx.rec.done,
        defs: cx.info.len(),
        views: cx.fn_views.pending.len(),
        ..Frame::default()
    });
}

/// The check of body `def`, which started at `mark`, is done (`inferred`: its result was). Closures
/// of an earlier check that this one did not create again stay unreferenced.
pub(crate) fn leave_body(cx: &mut Ctx, def: DefId, mark: &Mark, inferred: bool) {
    let checked = Checked {
        started: 0,
        inferred,
        closures: mark.closures.clone(),
    };
    leave(cx, Of::Body(def, checked));
}

/// The check of the initializer of module constant (or static field) `d` is done, whose closures
/// were numbered from `closures` on.
pub(crate) fn leave_global(cx: &mut Ctx, d: DefId, closures: (String, Option<u32>)) {
    let checked = Checked {
        closures: Some(closures),
        ..Checked::default()
    };
    leave(cx, Of::Global(d, checked));
}

/// The check that [`enter`] began is undone ([`Mark::rollback`]) and starts again.
pub(crate) fn leave_undone(cx: &mut Ctx) {
    let frame = cx.rechecks.pop().unwrap_or_default();
    frame.saved.put(cx);
}

/// The check that [`enter`] began is done: its notes go to the one around it, or into the lists.
fn leave(cx: &mut Ctx, mut of: Of) {
    let mut frame = cx.rechecks.pop().unwrap_or_default();
    for d in std::mem::take(&mut frame.reuse) {
        drop_orphan(cx, d);
    }
    if let Of::Body(_, c) | Of::Global(_, c) = &mut of {
        c.started = frame.started;
        cx.rec.done += 1;
    }
    let open = match of {
        Of::Once => frame.open.is_some(),
        _ => frame.open.is_some_and(|at| at < frame.at),
    } || frame.typing.is_some();
    let noted = Noted::take(cx);
    cut_children(&mut frame.children, noted.lens());
    frame.saved.put(cx);
    let node = Node {
        at: Lens::now(cx),
        id: frame.id,
        defs: (frame.defs, cx.info.len()),
        views: frame.views,
        of,
        open,
        noted,
        children: frame.children,
    };
    let Some(outer) = cx.rechecks.last_mut() else {
        return done(cx, node);
    };
    outer.open = outer.open.into_iter().chain(frame.open).min();
    outer.typing = outer.typing.into_iter().chain(frame.typing).min();
    for d in frame.throws_read {
        if !outer.throws_read.contains(&d) {
            outer.throws_read.push(d);
        }
    }
    if !matches!(node.of, Of::Once) || !node.is_empty() {
        cut_children(&mut outer.children, node.at);
        outer.children.push(node);
    }
}

/// The lists that `children` stand in are `to` long now: a trial cut them shorter than they were when
/// it had one of these checked (`diags.truncate`), which stands at the end then. Those before one
/// that lies within lie within too.
fn cut_children(children: &mut [Node], to: Lens) {
    for n in children.iter_mut().rev() {
        match n.at.cut(to) {
            at if at == n.at => break,
            at => n.at = at,
        }
    }
}

/// The outermost check `node` is done: its notes are written out into the lists the passes read.
fn done(cx: &mut Ctx, node: Node) {
    records::record(cx, &node);
    let from = cx.diags.len();
    cx.type_level.kept.written_out(&node, from);
    // A try outside every body cuts the lists to what they were, and unchecks these.
    cx.checked.push(node.bare());
    node.write_out(cx);
    // What types say stands behind it, in no body's notes.
    let orders = std::mem::take(&mut cx.rec.type_orders);
    cx.add_type_orders(orders);
    cx.places_done();
}

impl Ctx<'_> {
    /// Adds what types say of their keys' order, outside every body ([`RecState::type_orders`]).
    ///
    /// [`RecState::type_orders`]: super::recursion::RecState::type_orders
    pub(crate) fn add_type_orders(&mut self, orders: Vec<(DefId, Vec<u32>)>) {
        let at = self.key_orders.len();
        self.rec.type_orders_at.extend(at..at + orders.len());
        self.key_orders.extend(orders);
    }

    /// `Ctx::key_orders` was cut to `to`, and `cut` is what stood behind: what types say of it is
    /// added again.
    fn keep_type_orders(&mut self, to: usize, cut: &[(DefId, Vec<u32>)]) {
        let at = std::mem::take(&mut self.rec.type_orders_at);
        let (before, behind): (Vec<_>, Vec<_>) = at.into_iter().partition(|&i| i < to);
        self.rec.type_orders_at = before;
        let orders = behind.iter().filter_map(|i| cut.get(i - to).cloned());
        self.add_type_orders(orders.collect());
    }
}

/// The body being checked reads something whose type is not known yet, as it is being checked
/// itself: function number `at` of those being checked, or a module constant (0). The check
/// around that may still find the type, so what a body read here is not kept when a try is
/// undone ([`Mark::rollback_keeping_bodies`]).
pub(super) fn read_open(cx: &mut Ctx, at: usize) {
    if let Some(f) = cx.rechecks.last_mut() {
        f.open = f.open.into_iter().chain([at]).min();
    }
}

/// Did the check that runs report an error, or one it ran meanwhile?
pub(super) fn reported(cx: &Ctx) -> bool {
    let mut errors = crate::error_count(cx);
    for n in children(cx) {
        n.written_diags(0, &mut |_, _, d| errors += usize::from(d.is_error()));
    }
    errors > 0
}

/// [`read_open`] of module constant `d`, whose initializer is being checked.
pub(super) fn read_global(cx: &mut Ctx, d: DefId) {
    match cx.typing_globals.iter().position(|x| *x == d) {
        Some(at) => read_typing(cx, at),
        None => {
            read_open(cx, 0);
            // One checked inside a trial: until the outermost is done, as the next may begin elsewhere.
            if !cx.typing_globals.is_empty() {
                read_typing(cx, 0);
            }
        }
    }
}

/// [`read_open`] of constant number `at` of those a trial is finding the type of.
pub(super) fn read_typing(cx: &mut Ctx, at: usize) {
    if let Some(f) = cx.rechecks.last_mut() {
        f.typing = f.typing.into_iter().chain([at]).min();
    }
}

/// The trial of constant number `at` is done. The check after it knows the type: what it has checked that
/// read no other unknown one is the same in every try around it, and is kept. Did it read one?
pub(super) fn typing_done(cx: &mut Ctx, at: usize) -> bool {
    let Some(f) = cx.rechecks.last_mut() else {
        return false;
    };
    f.typing = f.typing.filter(|t| *t < at);
    f.typing.is_some()
}

/// The body being checked reads what function `d` throws, whose body is being checked too: what
/// it had thrown until now ([`settle_throws`]).
pub(crate) fn read_throws(cx: &mut Ctx, d: DefId) {
    if let Some(f) = cx.rechecks.last_mut() {
        if !f.throws_read.contains(&d) {
            f.throws_read.push(d);
        }
    }
}

/// Function `d` is checked. When a body checked for it had read what `d` throws and that was not
/// all, `d`'s part holds a body that may have to be checked again: like one that read an unknown
/// type, it is not kept when a try is undone. (Asked only inside such a try: finding what `d`
/// throws may check more bodies.) A function being checked around the try is still so when the
/// try's bodies would be checked again, so reading that one's throws is no reason.
pub(super) fn settle_throws(cx: &mut Ctx, d: DefId) {
    let Some(frame) = cx.rechecks.last_mut() else {
        return;
    };
    let Some(k) = frame.throws_read.iter().position(|x| *x == d) else {
        return;
    };
    frame.throws_read.swap_remove(k);
    let part = frame.children.len().checked_sub(1);
    if cx.rec.keeping_tries == 0 {
        return;
    }
    let throws = crate::throws::throws_now(cx, d, &[]);
    if throws.is_none() || throws == cx.recursion_hint(d) {
        return;
    }
    if let Some(frame) = cx.rechecks.last_mut() {
        if let Some(n) = part.and_then(|k| frame.children.get_mut(k)) {
            n.open = true;
        }
        frame.open = Some(0);
    }
}

/// Makes with `make` something the program has once, made at its first use wherever that is (a
/// class's value, the function a defaulted one is as a value, a parameter's default): a kept
/// body may use it although the check that made it is undone, so what making it added stays with
/// the bodies.
pub(crate) fn made_once<R>(cx: &mut Ctx, make: impl FnOnce(&mut Ctx) -> R) -> R {
    let once = Once::start(cx);
    let made = make(cx);
    once.done(cx);
    made
}

/// [`made_once`] from [`Once::start`] to [`Once::done`].
pub(crate) struct Once(());

impl Once {
    pub(crate) fn start(cx: &mut Ctx) -> Once {
        enter(cx);
        Once(())
    }

    pub(crate) fn done(self, cx: &mut Ctx) {
        leave(cx, Of::Once);
    }
}

#[cfg(test)]
#[path = "recheck_tests.rs"]
mod tests;
