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
//!   closures the first check created are created again, in the same order, by the next one,
//!   which reuses their definitions (and names), so none is left behind.

use super::recheck_parts::{keep_ranges, outermost, Lens, Part, PartOf};
use crate::ctx::Ctx;
use crate::defs::{BodyState, RetSource};
use crate::hir::{Def, DefId};
use velt_common::Diagnostic;

/// One body being checked (`Ctx::rechecks`, innermost last).
#[derive(Clone, Default)]
pub(crate) struct Frame {
    /// What the bodies it checked meanwhile added, and what is made once per program at its
    /// first use ([`made_once`]), in the order they ended.
    parts: Vec<Part>,
    /// Closures of a rolled-back check, for the next check to create again (last first).
    reuse: Vec<DefId>,
    /// The body's place among those being checked (`Ctx::checking`).
    at: usize,
    /// The outermost place of what was read here before its type was known ([`read_open`]).
    open: Option<usize>,
    /// The functions whose throws were read here while they were being checked themselves.
    throws_read: Vec<DefId>,
}

/// The start of a body's check, to roll back to.
pub(crate) struct Mark {
    lens: Lens,
    /// The body's function and how many of its closures were numbered then (`None`: a mark
    /// inside a body, which only `rollback` uses).
    closures: Option<(String, Option<u32>)>,
    /// How many parts the frame that `rollback` finds had then: 0 for a body's start (its
    /// frame is entered after the mark), the current frame's count for a mark inside a body.
    parts: usize,
}

impl Frame {
    /// Drops the parts recorded after the first `n`: bodies checked since a mark, which its
    /// rollback has undone. (A segment's end can't tell: it is read before the body itself is
    /// recorded as completed, so a body that checked nothing ends where the mark started.)
    fn truncate_parts(&mut self, n: usize) {
        self.parts.truncate(n);
    }
}

impl Mark {
    /// The lists as they are now, before checking `def`'s body.
    pub(crate) fn new(cx: &Ctx, def: DefId) -> Self {
        let name = cx.fn_info(def).name.clone();
        let count = cx.closure_counts.get(&name).copied();
        Mark {
            lens: Lens::now(cx),
            closures: Some((name, count)),
            parts: 0,
        }
    }

    /// The lists as they are now, inside the body being checked: for a try that may be undone
    /// with `rollback` (`expr/jsx/list_fold.rs`).
    pub(crate) fn here(cx: &Ctx) -> Self {
        Mark {
            lens: Lens::now(cx),
            closures: None,
            parts: cx.rechecks.last().map_or(0, |f| f.parts.len()),
        }
    }

    pub(crate) fn lens(&self) -> Lens {
        self.lens
    }

    /// The diagnostics the check since the mark (inside a body, [`Self::here`]) reported itself.
    /// Those of the bodies it checked on demand meanwhile (their parts in the body's frame)
    /// are theirs: a trial doesn't fail for them, and its rollback unchecks those bodies, whose
    /// next check reports them again, or keeps them with what they reported (#4945).
    pub(crate) fn own_diags<'a>(&self, cx: &'a Ctx) -> impl Iterator<Item = &'a Diagnostic> {
        let others = cx
            .rechecks
            .last()
            .map_or(&[][..], |f| f.parts.get(self.parts..).unwrap_or_default());
        (cx.diags.iter().enumerate().skip(self.lens.diags))
            .filter(move |(i, _)| {
                !(others.iter())
                    .any(|p| p.of == PartOf::Body && (p.start.diags..p.end.diags).contains(i))
            })
            .map(|(_, d)| d)
    }

    /// Did the check since the mark report a diagnostic of its own ([`Self::own_diags`])?
    pub(crate) fn own_failed(&self, cx: &Ctx) -> bool {
        self.own_diags(cx).next().is_some()
    }

    /// Did the check since the mark report an error of its own ([`Self::own_diags`])?
    pub(crate) fn own_errors(&self, cx: &Ctx) -> bool {
        self.own_diags(cx).any(|d| d.is_error())
    }

    /// Undoes everything checked since the mark: what was added is dropped (closures created
    /// meanwhile are left unreferenced, without a body), and the bodies checked meanwhile are
    /// checked again when next needed (keeping the return types they inferred unless those
    /// depended on a placeholder).
    pub(crate) fn rollback(&self, cx: &mut Ctx) {
        self.undo(cx, &[]);
    }

    /// [`Self::rollback`] of a try (a mark inside a body, [`Self::here`]) that is checked for
    /// real afterwards, keeping the bodies it had checked on demand: they don't depend on the
    /// try's locals, and unchecking them made each link of a chain of such tries check the rest
    /// of the chain twice (#5545). Not those of functions the try itself created, which go with it.
    pub(crate) fn rollback_keeping_bodies(&self, cx: &mut Ctx) {
        let since = (cx.rechecks.last())
            .and_then(|f| f.parts.get(self.parts..))
            .unwrap_or_default();
        // One that read a type not known yet is checked again, when it may be; so are those
        // after it, which may have read its.
        let known = since.iter().position(|p| p.open).unwrap_or(since.len());
        let since = &since[..known];
        // The new index of each part (`PartOf::Once` counts them).
        let mut keep: Vec<Part> = vec![];
        let mut at: Vec<usize> = vec![];
        let whole = |k: usize| {
            (since[k + 1..].iter())
                .any(|p| matches!(p.of, PartOf::Once(from) if from <= self.parts + k))
        };
        for (k, p) in since.iter().enumerate() {
            at.push(keep.len());
            let existed = || {
                let body = cx.rec.completed.get(p.end.completed);
                body.is_some_and(|(d, _)| (d.0 as usize) < self.lens.defs)
            };
            match p.of {
                PartOf::Body if !existed() && !whole(k) => {}
                PartOf::Body => keep.push(*p),
                PartOf::Once(from) => {
                    let inside = from.saturating_sub(self.parts);
                    let from = at.get(inside).copied().unwrap_or(keep.len());
                    keep.push(Part {
                        of: PartOf::Once(from),
                        ..*p
                    });
                }
            }
        }
        self.undo(cx, &keep);
    }

    /// [`Self::rollback`], but for the parts `keep` (which count from the first of them).
    fn undo(&self, cx: &mut Ctx, parts: &[Part]) {
        let m = &self.lens;
        let keep = &outermost(parts)[..];
        let Dropped {
            fns,
            closures,
            kept,
        } = drop_since(cx, m, keep);
        for d in fns {
            drop_orphan(cx, d);
        }
        renumber(cx, &closures, &kept);
        let completed: Vec<(usize, usize)> = (keep.iter())
            .map(|(s, e)| (s.completed, e.completed))
            .collect();
        for (g, inferred) in keep_ranges(&mut cx.rec.completed, m.completed, &completed) {
            cx.defs[g.0 as usize] = None;
            let error = cx.ty.has_error(cx.fn_info(g).ret);
            let f = cx.fn_info_mut(g);
            f.state = BodyState::Unchecked;
            if inferred && error {
                f.ret_source = RetSource::Body;
            }
        }
        // So are the module constants checked since the mark (a first read inside a trial,
        // #1475): the closures their initializers created are gone with the trial.
        let globals: Vec<(usize, usize)> = (keep.iter())
            .map(|(s, e)| (s.globals_done, e.globals_done))
            .collect();
        for g in keep_ranges(&mut cx.rec.globals_done, m.globals_done, &globals) {
            if let crate::defs::DefInfo::Global(g) = &mut cx.info[g.0 as usize] {
                g.state = BodyState::Unchecked;
                g.init = None;
            }
        }
        // Bodies checked since the mark are unchecked again; those checked before it keep
        // their parts, and so do the kept ones, where they are now.
        if let Some(frame) = cx.rechecks.last_mut() {
            frame.truncate_parts(self.parts);
            let base = frame.parts.len();
            (frame.parts).extend(parts.iter().map(|p| p.moved(m, keep, base)));
        }
    }

    /// Undoes what the body's own check added since the mark, keeping what the bodies it
    /// checked meanwhile added (their parts), and what is made once. Its closures are created again by the next
    /// check (`reuse_closure`).
    pub(crate) fn rollback_own(&self, cx: &mut Ctx) {
        let m = self.lens;
        let parts = (cx.rechecks.last())
            .map(|f| f.parts.clone())
            .unwrap_or_default();
        let keep = outermost(&parts);
        let Dropped { fns, closures, .. } = drop_since(cx, &m, &keep);
        let completed: Vec<(usize, usize)> = (keep.iter())
            .map(|(s, e)| (s.completed, e.completed))
            .collect();
        keep_ranges(&mut cx.rec.completed, m.completed, &completed);
        for d in fns.iter().filter(|d| !closures.contains(d)) {
            drop_orphan(cx, *d);
        }
        if let Some(frame) = cx.rechecks.last_mut() {
            frame.parts = parts.iter().map(|p| p.moved(&m, &keep, 0)).collect();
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

/// What [`drop_since`] dropped: functions (closures among them), closures; and the closures
/// created meanwhile that it kept.
struct Dropped {
    fns: Vec<DefId>,
    closures: Vec<DefId>,
    kept: Vec<DefId>,
}

/// Drops what was added to each list since `m`, but for the (start, end) of `keep` (bodies
/// checked meanwhile and what was made once), of which none is inside another.
fn drop_since(cx: &mut Ctx, m: &Lens, keep: &[(Lens, Lens)]) -> Dropped {
    // The records of the kept bodies follow their additions down the lists.
    if let Some(records) = &mut cx.body_records {
        for (start, end) in keep {
            for (d, _) in &cx.rec.completed[start.completed..end.completed] {
                if let Some(r) = records.get_mut(d) {
                    r.start = r.start.moved(m, keep);
                    r.end = r.end.moved(m, keep);
                    for (s, e) in &mut r.segments {
                        (*s, *e) = (s.moved(m, keep), e.moved(m, keep));
                    }
                }
            }
        }
    }
    let ranges = |f: &dyn Fn(&Lens) -> usize| -> Vec<(usize, usize)> {
        keep.iter().map(|(s, e)| (f(s), f(e))).collect()
    };
    macro_rules! drop_from {
        ($list:expr, $of:expr) => {
            keep_ranges(&mut $list, $of(m), &ranges(&$of))
        };
    }
    // Resolved again, so that what they note is noted again.
    cx.type_level.expanded.types.clear();
    drop_from!(cx.diags, |l: &Lens| l.diags);
    drop_from!(cx.throw_checks, |l: &Lens| l.throw_checks);
    drop_from!(cx.thread_local_uses, |l: &Lens| l.thread_local_uses);
    drop_from!(cx.fresh_checks, |l: &Lens| l.fresh_checks);
    drop_from!(cx.fn_hiding, |l: &Lens| l.fn_hiding);
    let c = &mut cx.object_copies;
    drop_from!(c.copies, |l: &Lens| l.object_copies[0]);
    drop_from!(c.writes, |l: &Lens| l.object_copies[1]);
    drop_from!(c.seen, |l: &Lens| l.object_copies[2]);
    drop_from!(c.in_optional, |l: &Lens| l.object_copies[3]);
    drop_from!(c.null_literals, |l: &Lens| l.object_copies[4]);
    drop_from!(c.record_writes, |l: &Lens| l.object_copies[5]);
    drop_from!(c.view_casts, |l: &Lens| l.object_copies[6]);
    drop_from!(c.frozen, |l: &Lens| l.object_copies[7]);
    drop_from!(c.defines, |l: &Lens| l.object_copies[8]);
    drop_from!(cx.fn_values, |l: &Lens| l.fn_values);
    drop_from!(cx.iface_writes.part_sites, |l: &Lens| l.part_sites);
    drop_from!(cx.iface_writes.write_sites, |l: &Lens| l.write_sites);
    drop_from!(cx.iface_writes.setterless, |l: &Lens| l.setterless);
    drop_from!(cx.rec.reported, |l: &Lens| l.reported);
    let fns = drop_from!(cx.fn_defs, |l: &Lens| l.fn_defs);
    let fns = keep_impl_fns(cx, fns);
    let closures = drop_from!(cx.closure_defs, |l: &Lens| l.closures);
    let (stay, closures): (Vec<DefId>, Vec<DefId>) =
        (closures.into_iter()).partition(|c| cx.object_impls.keeps(*c));
    cx.closure_defs.extend(stay);
    let kept = cx.closure_defs[m.closures.min(cx.closure_defs.len())..].to_vec();
    for &c in &closures {
        forget_closure(cx, c);
    }
    // A generator's wrapper made by the undone check is made again at its next use.
    (cx.generator_values).retain(|_, (c, _)| !closures.contains(c));
    let values = drop_from!(cx.objects.class_values, |l: &Lens| l.class_values);
    cx.drop_class_values(values);
    // A constant the undone check kept in the module state isn't listed again by a kept body
    // that relies on it.
    if keep.is_empty() {
        let consts = drop_from!(cx.kept_consts, |l: &Lens| l.kept);
        crate::kept_consts::unkeep(cx, consts);
    }
    if let (Some(r), Some(_)) = (&mut cx.ide, m.ide) {
        let ide = |k: usize| move |l: &Lens| l.ide.map_or(0, |n| n[k]);
        drop_from!(r.refs, ide(0));
        drop_from!(r.types, ide(1));
        drop_from!(r.scopes, ide(2));
        drop_from!(r.params, ide(3));
    }
    Dropped {
        fns,
        closures,
        kept,
    }
}

/// Of the functions `fns` created since a mark being rolled back, those of the interface
/// implementations made for object types meanwhile (`crate::object_ifaces`) stay: the
/// implementations do (`Ctx::object_iface_impl` finds them again, and so does `find_impl`), so
/// their functions stay defined (#1952). So do the functions of std modules added meanwhile
/// (`crate::std_load`, [`Ctx::collected`]): the modules stay, and a body of theirs checked later
/// is one of the program's, which the passes over `cx.fn_defs` must see (`soften_moves`, #4476).
/// They go back to `cx.fn_defs`; the others are returned.
fn keep_impl_fns(cx: &mut Ctx, fns: Vec<DefId>) -> Vec<DefId> {
    let (kept, dropped): (Vec<DefId>, Vec<DefId>) =
        (fns.into_iter()).partition(|d| cx.object_impls.keeps(*d) || cx.collected(*d));
    cx.fn_defs.extend(kept);
    dropped
}

/// The function `d`, created by a check that was rolled back, is referenced by nothing: its
/// body and captures are emptied so that passes over every definition (move checking) find
/// nothing in it. (A function without a body would be an extern declaration.)
fn drop_orphan(cx: &mut Ctx, d: DefId) {
    // A function's value entry made in the rolled-back check is made again at its next use.
    cx.value_entries.retain(|_, e| *e != d);
    if let Some(Def::Fn(f)) = &mut cx.defs[d.0 as usize] {
        f.body.block.stmts.clear();
        f.body.block.value = None;
        f.captures.clear();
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

/// A body's check starts: the bodies it checks meanwhile record their segments for it.
pub(crate) fn enter(cx: &mut Ctx) {
    let at = cx.checking.len();
    cx.rechecks.push(Frame {
        at,
        ..Frame::default()
    });
}

/// A body's check that started at `start` is done: it is one segment of the body checking it.
/// Closures of an earlier check that this one did not create again stay unreferenced.
pub(crate) fn leave(cx: &mut Ctx, start: Lens) {
    let frame = cx.rechecks.pop().unwrap_or_default();
    for d in frame.reuse {
        drop_orphan(cx, d);
    }
    let end = Lens::now(cx);
    if let Some(outer) = cx.rechecks.last_mut() {
        let open = frame.open.is_some_and(|at| at < frame.at);
        outer.parts.push(Part::new(start, end, PartOf::Body, open));
        outer.open = outer.open.into_iter().chain(frame.open).min();
        for d in frame.throws_read {
            if !outer.throws_read.contains(&d) {
                outer.throws_read.push(d);
            }
        }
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
    let part = frame.parts.len().checked_sub(1);
    if cx.rec.keeping_tries == 0 {
        return;
    }
    let throws = crate::throws::throws_now(cx, d, &[]);
    if throws.is_none() || throws == cx.recursion_hint(d) {
        return;
    }
    if let Some(frame) = cx.rechecks.last_mut() {
        if let Some(p) = part.and_then(|k| frame.parts.get_mut(k)) {
            p.open = true;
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
pub(crate) struct Once {
    start: Lens,
    /// How many parts the frame had.
    from: usize,
    /// What the frame had read that was not known.
    open: Option<usize>,
}

impl Once {
    pub(crate) fn start(cx: &mut Ctx) -> Once {
        let start = Lens::now(cx);
        let frame = cx.rechecks.last_mut();
        let (from, open) = frame.map_or((0, None), |f| (f.parts.len(), f.open.take()));
        Once { start, from, open }
    }

    pub(crate) fn done(self, cx: &mut Ctx) {
        let Once { start, from, open } = self;
        let end = Lens::now(cx);
        if let Some(frame) = cx.rechecks.last_mut() {
            if start != end {
                let of = PartOf::Once(from);
                (frame.parts).push(Part::new(start, end, of, frame.open.is_some()));
            }
            frame.open = frame.open.into_iter().chain(open).min();
        }
    }
}

/// What a body's check added, recorded for a kept check (crate `kept`, dev-warm-front-end.md
/// step 3 "C3"), which checks the body again long after the lists grew past it: where its
/// additions start and end in each list, the segments of the bodies it checked meanwhile (theirs,
/// not its own), its function's closure count then, and whether its result was inferred.
#[derive(Clone)]
pub(crate) struct BodyRecord {
    start: Lens,
    end: Lens,
    segments: Vec<(Lens, Lens)>,
    closures: Option<(String, Option<u32>)>,
    inferred: bool,
}

/// Records `def`'s check, which started at `mark` and is done but for leaving its frame, when the
/// context records bodies (`Ctx::body_records`).
pub(crate) fn record(cx: &mut Ctx, def: DefId, mark: &Mark, inferred: bool) {
    if cx.body_records.is_none() {
        return;
    }
    let segments = (cx.rechecks.last()).map_or_else(Vec::new, |f| {
        (f.parts.iter().filter(|p| p.of == PartOf::Body))
            .map(|p| (p.start, p.end))
            .collect()
    });
    let end = Lens::now(cx);
    let record = BodyRecord {
        start: mark.lens,
        end,
        segments,
        closures: mark.closures.clone(),
        inferred,
    };
    if let Some(records) = cx.body_records.as_mut() {
        records.insert(def, record);
    }
}

/// One body's own additions to a list, by index: `[start, end)` but for the segments of the
/// bodies it checked meanwhile.
type Own = (usize, usize, Vec<(usize, usize)>);

/// Drops `v`'s elements that lie in any of `own` (indices of `v` as it is) and returns them, in
/// order; later elements move down. One pass, so every range is read against the same list.
fn drop_own<T>(v: &mut Vec<T>, own: &[Own]) -> Vec<T> {
    let Some(from) = own.iter().map(|(s, _, _)| *s).min() else {
        return vec![];
    };
    let tail = v.split_off(from.min(v.len()));
    let mut dropped = vec![];
    for (i, x) in tail.into_iter().enumerate() {
        let i = from + i;
        let mine = |(s, e, keep): &Own| {
            (*s..*e).contains(&i) && !keep.iter().any(|&(a, b)| (a..b).contains(&i))
        };
        match own.iter().any(mine) {
            true => dropped.push(x),
            false => v.push(x),
        }
    }
    dropped
}

/// Undoes what the checks of `defs` added, by their records, so that `ensure_body` checks each
/// again as if for the first time: what the bodies they checked meanwhile added stays, their
/// closures are created again under their names (`reuse_closure`), and they are unchecked.
/// All at once, against the lists as the records saw them: once a body's additions are gone, the
/// records of the bodies after it no longer match the lists, so a context forgets once (a kept
/// check forgets in a clone it throws away after). `Err` names a body that was not recorded
/// (nothing changed then).
pub(crate) fn forget_all(cx: &mut Ctx, defs: &[DefId]) -> Result<(), DefId> {
    let mut records = vec![];
    for &def in defs {
        match cx.body_records.as_ref().and_then(|m| m.get(&def)) {
            Some(r) => records.push((def, r.clone())),
            None => return Err(def),
        }
    }
    // What the generated-code demand walked of the bodies (`generated::demand::Walked`) holds
    // these bodies' calls as they were: walked again.
    cx.gen.binding.walked = Default::default();
    let own = |f: &dyn Fn(&Lens) -> usize| -> Vec<Own> {
        (records.iter())
            .map(|(_, r)| {
                let keep = r.segments.iter().map(|(a, b)| (f(a), f(b))).collect();
                (f(&r.start), f(&r.end), keep)
            })
            .collect()
    };
    drop_own(&mut cx.diags, &own(&|l| l.diags));
    drop_own(&mut cx.throw_checks, &own(&|l| l.throw_checks));
    drop_own(&mut cx.fresh_checks, &own(&|l| l.fresh_checks));
    drop_own(&mut cx.fn_hiding, &own(&|l| l.fn_hiding));
    let copies = |i: usize| own(&move |l: &Lens| l.object_copies[i]);
    let c = &mut cx.object_copies;
    drop_own(&mut c.copies, &copies(0));
    drop_own(&mut c.writes, &copies(1));
    drop_own(&mut c.seen, &copies(2));
    drop_own(&mut c.in_optional, &copies(3));
    drop_own(&mut c.null_literals, &copies(4));
    drop_own(&mut c.record_writes, &copies(5));
    drop_own(&mut c.view_casts, &copies(6));
    drop_own(&mut c.frozen, &copies(7));
    drop_own(&mut c.defines, &copies(8));
    drop_own(&mut cx.fn_values, &own(&|l| l.fn_values));
    drop_own(&mut cx.iface_writes.part_sites, &own(&|l| l.part_sites));
    drop_own(&mut cx.iface_writes.write_sites, &own(&|l| l.write_sites));
    drop_own(&mut cx.iface_writes.setterless, &own(&|l| l.setterless));
    let own_fns = drop_own(&mut cx.fn_defs, &own(&|l| l.fn_defs));
    let own_fns = keep_impl_fns(cx, own_fns);
    let mut own_closures = drop_own(&mut cx.closure_defs, &own(&|l| l.closures));
    let kept: Vec<DefId> = (own_closures.iter().copied())
        .filter(|c| cx.object_impls.keeps(*c))
        .collect();
    own_closures.retain(|c| !kept.contains(c));
    cx.closure_defs.extend(kept.iter().copied());
    for &c in &own_closures {
        forget_closure(cx, c);
    }
    // A generator's value wrapper (`gen_value.rs`) made by a forgotten check is made again by the
    // new one, with what its check adds (the copies of its coercions went with the old one's).
    (cx.generator_values).retain(|_, (c, _)| !own_closures.contains(c));
    drop_own(&mut cx.rec.reported, &own(&|l| l.reported));
    drop_own(&mut cx.rec.completed, &own(&|l| l.completed));
    cx.rec.completed.retain(|(d, _)| !defs.contains(d));
    let consts = drop_own(&mut cx.kept_consts, &own(&|l| l.kept));
    crate::kept_consts::unkeep(cx, consts);
    let values = drop_own(&mut cx.objects.class_values, &own(&|l| l.class_values));
    cx.drop_class_values(values);
    for d in own_fns.iter().filter(|d| !own_closures.contains(d)) {
        drop_orphan(cx, *d);
    }
    // The closures are created again, in order, under the names they had.
    renumber(cx, &own_closures, &kept);
    // What the checks recorded by the place of an expression inside the bodies: the new bodies
    // record their own, and an old place left behind would be read for whatever is now there.
    let place = |d: DefId| match cx.fn_info(d).source.get() {
        Some(crate::defs::FnSource::Decl(decl)) => decl.body.span,
        _ => cx.fn_info(d).span,
    };
    let places: Vec<velt_common::Span> = defs.iter().map(|&d| place(d)).collect();
    let inside = |s: &velt_common::Span| {
        (places.iter()).any(|p| p.file == s.file && p.lo <= s.lo && s.hi <= p.hi)
    };
    cx.fn_shapes.retain(|s, _| !inside(s));
    cx.frozen_elems.retain(|s| !inside(s));
    cx.loop_roots.retain(|s, _| !inside(s));
    cx.late_consts.retain(|s| !inside(s));
    for (def, r) in &records {
        cx.literal_types.remove(def);
        cx.any_uses.remove(def);
        if let Some((name, count)) = &r.closures {
            match count {
                Some(n) => cx.closure_counts.insert(name.clone(), *n),
                None => cx.closure_counts.remove(name),
            };
        }
        cx.defs[def.0 as usize] = None;
        let f = cx.fn_info_mut(*def);
        f.state = BodyState::Unchecked;
        if r.inferred {
            f.ret_source = RetSource::Body;
        }
    }
    Ok(())
}

/// When `def`'s recorded check started, in the order bodies were checked (how many were done
/// then): edited bodies are checked again in the order of their first checks.
pub(crate) fn recorded_at(cx: &Ctx, def: DefId) -> Option<usize> {
    let r = cx.body_records.as_ref()?.get(&def)?;
    Some(r.start.completed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lens(completed: usize) -> Lens {
        Lens {
            diags: 0,
            throw_checks: 0,
            thread_local_uses: 0,
            fresh_checks: 0,
            fn_hiding: 0,
            object_copies: [0; 9],
            fn_values: 0,
            part_sites: 0,
            write_sites: 0,
            setterless: 0,
            fn_defs: 0,
            closures: 0,
            reported: 0,
            completed,
            globals_done: 0,
            kept: 0,
            class_values: 0,
            defs: 0,
            ide: None,
        }
    }

    #[test]
    fn a_closure_name_gives_its_function_and_number() {
        assert_eq!(closure_number("main::{closure#0}"), Some(("main", 0)));
        assert_eq!(
            closure_number("std/lang/hooks/class_object::classObject::{closure#12}"),
            Some(("std/lang/hooks/class_object::classObject", 12))
        );
        assert_eq!(
            closure_number("f::{closure#1}::{closure#3}"),
            Some(("f::{closure#1}", 3))
        );
        assert_eq!(closure_number("main"), None);
        assert_eq!(closure_number("f::{closure#x}"), None);
    }

    /// A body checked after a mark inside the body (`Mark::here`) that checks nothing else ends
    /// with as many completed bodies as the mark saw: its rollback still drops its part, and
    /// keeps the one recorded before the mark.
    #[test]
    fn rollback_drops_the_parts_after_a_mark_inside_a_body() {
        let body = |at: usize| Part::new(lens(at), lens(at), PartOf::Body, false);
        let mut frame = Frame::default();
        frame.parts.push(body(0));
        // Mark::here: one part so far, one completed body (the first one's).
        let at = frame.parts.len();
        // A body checked during the try: its part ends before it is completed.
        frame.parts.push(body(1));
        frame.truncate_parts(at);
        assert_eq!(frame.parts.len(), 1);
        assert_eq!(frame.parts[0].whole_end().completed, 1);
    }

    /// What is made once holds the bodies checked for it: the outermost parts are a body, and
    /// one made thing with the body inside it, each with the bodies' own entries.
    #[test]
    fn a_part_inside_another_is_not_an_outermost_one() {
        let body = |s: usize, e: usize| Part::new(lens(s), lens(e), PartOf::Body, false);
        let once = Part::new(lens(1), lens(3), PartOf::Once(1), false);
        let parts = [body(0, 0), body(1, 2), once];
        let found: Vec<(usize, usize)> = (outermost(&parts).iter())
            .map(|(s, e)| (s.completed, e.completed))
            .collect();
        assert_eq!(found, [(0, 1), (1, 3)]);
        // With what lay between them gone, a later one moves down.
        let keep = [(lens(2), lens(4))];
        assert_eq!(lens(3).moved(&lens(1), &keep).completed, 2);
        assert_eq!(lens(4).moved(&lens(1), &keep).completed, 3);
    }
}
