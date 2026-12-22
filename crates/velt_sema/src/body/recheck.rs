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
//!   results: each one's additions form a contiguous segment, recorded in its [`Frame`]. The
//!   closures the first check created are created again, in the same order, by the next one,
//!   which reuses their definitions (and names), so none is left behind.

use crate::ctx::Ctx;
use crate::defs::{BodyState, RetSource};
use crate::hir::{Def, DefId};
use velt_common::Diagnostic;

/// Lengths of the lists that checking a body appends to.
#[derive(Clone, Copy)]
pub(crate) struct Lens {
    diags: usize,
    throw_checks: usize,
    fresh_checks: usize,
    fn_hiding: usize,
    object_copies: [usize; 9],
    fn_values: usize,
    part_sites: usize,
    write_sites: usize,
    setterless: usize,
    fn_defs: usize,
    closures: usize,
    reported: usize,
    completed: usize,
    globals_done: usize,
    kept: usize,
    class_values: usize,
    ide: Option<[usize; 4]>,
}

impl Lens {
    pub(crate) fn now(cx: &Ctx) -> Self {
        Lens {
            diags: cx.diags.len(),
            throw_checks: cx.throw_checks.len(),
            fresh_checks: cx.fresh_checks.len(),
            fn_hiding: cx.fn_hiding.len(),
            object_copies: cx.object_copies.mark(),
            fn_values: cx.fn_values.len(),
            part_sites: cx.iface_writes.part_sites.len(),
            write_sites: cx.iface_writes.write_sites.len(),
            setterless: cx.iface_writes.setterless.len(),
            fn_defs: cx.fn_defs.len(),
            closures: cx.closure_defs.len(),
            reported: cx.rec.reported.len(),
            completed: cx.rec.completed.len(),
            globals_done: cx.rec.globals_done.len(),
            kept: cx.kept_consts.len(),
            class_values: cx.objects.class_values.len(),
            ide: cx
                .ide
                .as_ref()
                .map(|r| [r.refs.len(), r.types.len(), r.scopes.len(), r.params.len()]),
        }
    }

    /// The diagnostics' length.
    pub(crate) fn diags(&self) -> usize {
        self.diags
    }
}

/// One body being checked (`Ctx::rechecks`, innermost last).
#[derive(Clone, Default)]
pub(crate) struct Frame {
    /// What the bodies it checked meanwhile added: (start, end) of each.
    segments: Vec<(Lens, Lens)>,
    /// Closures of a rolled-back check, for the next check to create again (last first).
    reuse: Vec<DefId>,
}

/// The start of a body's check, to roll back to.
pub(crate) struct Mark {
    lens: Lens,
    /// The body's function and how many of its closures were numbered then (`None`: a mark
    /// inside a body, which only `rollback` uses).
    closures: Option<(String, Option<u32>)>,
    /// How many segments the frame that `rollback` finds had then: 0 for a body's start (its
    /// frame is entered after the mark), the current frame's count for a mark inside a body.
    segments: usize,
}

impl Frame {
    /// Drops the segments recorded after the first `n`: bodies checked since a mark, which its
    /// rollback has undone. (A segment's end can't tell: it is read before the body itself is
    /// recorded as completed, so a body that checked nothing ends where the mark started.)
    fn truncate_segments(&mut self, n: usize) {
        self.segments.truncate(n);
    }
}

/// Keep, of `v`'s elements from `from` on, those inside `keep` (index ranges), in order; returns
/// the others.
fn keep_ranges<T>(v: &mut Vec<T>, from: usize, keep: &[(usize, usize)]) -> Vec<T> {
    let tail = v.split_off(from.min(v.len()));
    let mut dropped = vec![];
    for (i, x) in tail.into_iter().enumerate() {
        if keep.iter().any(|&(s, e)| (s..e).contains(&(from + i))) {
            v.push(x);
        } else {
            dropped.push(x);
        }
    }
    dropped
}

impl Mark {
    /// The lists as they are now, before checking `def`'s body.
    pub(crate) fn new(cx: &Ctx, def: DefId) -> Self {
        let name = cx.fn_info(def).name.clone();
        let count = cx.closure_counts.get(&name).copied();
        Mark {
            lens: Lens::now(cx),
            closures: Some((name, count)),
            segments: 0,
        }
    }

    /// The lists as they are now, inside the body being checked: for a try that may be undone
    /// with `rollback` (`expr/jsx/list_fold.rs`).
    pub(crate) fn here(cx: &Ctx) -> Self {
        Mark {
            lens: Lens::now(cx),
            closures: None,
            segments: cx.rechecks.last().map_or(0, |f| f.segments.len()),
        }
    }

    pub(crate) fn lens(&self) -> Lens {
        self.lens
    }

    /// The diagnostics the check since the mark (inside a body, [`Self::here`]) reported itself.
    /// Those of the bodies it checked on demand meanwhile (their segments in the body's frame)
    /// are theirs: a trial doesn't fail for them, and the rollback unchecks those bodies, whose
    /// next check reports them again (#4945).
    pub(crate) fn own_diags<'a>(&self, cx: &'a Ctx) -> impl Iterator<Item = &'a Diagnostic> {
        let others = cx.rechecks.last().map_or(&[][..], |f| {
            f.segments.get(self.segments..).unwrap_or_default()
        });
        (cx.diags.iter().enumerate().skip(self.lens.diags))
            .filter(move |(i, _)| !others.iter().any(|(s, e)| (s.diags..e.diags).contains(i)))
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
        let m = &self.lens;
        cx.diags.truncate(m.diags);
        cx.throw_checks.truncate(m.throw_checks);
        cx.fresh_checks.truncate(m.fresh_checks);
        cx.fn_hiding.truncate(m.fn_hiding);
        cx.object_copies.rollback(m.object_copies);
        cx.fn_values.truncate(m.fn_values);
        (cx.iface_writes.part_sites).truncate(m.part_sites);
        (cx.iface_writes.write_sites).truncate(m.write_sites);
        (cx.iface_writes.setterless).truncate(m.setterless);
        let fns = cx.fn_defs.split_off(m.fn_defs);
        for d in keep_impl_fns(cx, fns) {
            drop_orphan(cx, d);
        }
        let (mut kept, mut dropped) = (vec![], vec![]);
        for c in cx
            .closure_defs
            .split_off(m.closures.min(cx.closure_defs.len()))
        {
            match cx.object_impls.keeps(c) {
                true => kept.push(c),
                false => {
                    forget_closure(cx, c);
                    dropped.push(c);
                }
            }
        }
        renumber(cx, &dropped, &kept);
        cx.closure_defs.extend(kept);
        cx.rec.reported.truncate(m.reported);
        let kept = cx.kept_consts.split_off(m.kept.min(cx.kept_consts.len()));
        crate::kept_consts::unkeep(cx, kept);
        let values = &mut cx.objects.class_values;
        let values = values.split_off(m.class_values.min(values.len()));
        cx.drop_class_values(values);
        if let (Some(r), Some([refs, types, scopes, params])) = (&mut cx.ide, m.ide) {
            r.refs.truncate(refs);
            r.types.truncate(types);
            r.scopes.truncate(scopes);
            r.params.truncate(params);
        }
        for (g, inferred) in cx.rec.completed.split_off(m.completed) {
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
        for g in cx.rec.globals_done.split_off(m.globals_done) {
            if let crate::defs::DefInfo::Global(g) = &mut cx.info[g.0 as usize] {
                g.state = BodyState::Unchecked;
                g.init = None;
            }
        }
        // Bodies checked since the mark are unchecked again; those checked before it keep
        // their segments.
        if let Some(frame) = cx.rechecks.last_mut() {
            frame.truncate_segments(self.segments);
        }
    }

    /// Undoes what the body's own check added since the mark, keeping what the bodies it
    /// checked meanwhile added (their segments). Its closures are created again by the next
    /// check (`reuse_closure`).
    pub(crate) fn rollback_own(&self, cx: &mut Ctx) {
        let m = self.lens;
        let segments = cx
            .rechecks
            .last()
            .map(|f| f.segments.clone())
            .unwrap_or_default();
        let ranges = |f: fn(&Lens) -> usize| -> Vec<(usize, usize)> {
            segments.iter().map(|(s, e)| (f(s), f(e))).collect()
        };
        keep_ranges(&mut cx.diags, m.diags, &ranges(|l| l.diags));
        keep_ranges(
            &mut cx.throw_checks,
            m.throw_checks,
            &ranges(|l| l.throw_checks),
        );
        keep_ranges(
            &mut cx.fresh_checks,
            m.fresh_checks,
            &ranges(|l| l.fresh_checks),
        );
        keep_ranges(&mut cx.fn_hiding, m.fn_hiding, &ranges(|l| l.fn_hiding));
        let copies = &mut cx.object_copies;
        let start = m.object_copies;
        keep_ranges(
            &mut copies.copies,
            start[0],
            &ranges(|l| l.object_copies[0]),
        );
        keep_ranges(
            &mut copies.writes,
            start[1],
            &ranges(|l| l.object_copies[1]),
        );
        keep_ranges(&mut copies.seen, start[2], &ranges(|l| l.object_copies[2]));
        keep_ranges(
            &mut copies.in_optional,
            start[3],
            &ranges(|l| l.object_copies[3]),
        );
        keep_ranges(
            &mut copies.null_literals,
            start[4],
            &ranges(|l| l.object_copies[4]),
        );
        keep_ranges(&mut cx.fn_values, m.fn_values, &ranges(|l| l.fn_values));
        let sites = &mut cx.iface_writes.part_sites;
        keep_ranges(sites, m.part_sites, &ranges(|l| l.part_sites));
        let writes = &mut cx.iface_writes.write_sites;
        keep_ranges(writes, m.write_sites, &ranges(|l| l.write_sites));
        let setterless = &mut cx.iface_writes.setterless;
        keep_ranges(setterless, m.setterless, &ranges(|l| l.setterless));
        let own_fns = keep_ranges(&mut cx.fn_defs, m.fn_defs, &ranges(|l| l.fn_defs));
        let own_fns = keep_impl_fns(cx, own_fns);
        let mut own_closures =
            keep_ranges(&mut cx.closure_defs, m.closures, &ranges(|l| l.closures));
        let kept: Vec<DefId> = (own_closures.iter().copied())
            .filter(|c| cx.object_impls.keeps(*c))
            .collect();
        own_closures.retain(|c| !kept.contains(c));
        cx.closure_defs.extend(kept);
        for &c in &own_closures {
            forget_closure(cx, c);
        }
        keep_ranges(&mut cx.rec.reported, m.reported, &ranges(|l| l.reported));
        keep_ranges(&mut cx.rec.completed, m.completed, &ranges(|l| l.completed));
        let kept = keep_ranges(&mut cx.kept_consts, m.kept, &ranges(|l| l.kept));
        crate::kept_consts::unkeep(cx, kept);
        let values = &mut cx.objects.class_values;
        let values = keep_ranges(values, m.class_values, &ranges(|l| l.class_values));
        cx.drop_class_values(values);
        if let (Some(r), Some(start)) = (&mut cx.ide, m.ide) {
            let ide = |k: usize| -> Vec<(usize, usize)> {
                segments
                    .iter()
                    .filter_map(|(s, e)| Some((s.ide?[k], e.ide?[k])))
                    .collect()
            };
            keep_ranges(&mut r.refs, start[0], &ide(0));
            keep_ranges(&mut r.types, start[1], &ide(1));
            keep_ranges(&mut r.scopes, start[2], &ide(2));
            keep_ranges(&mut r.params, start[3], &ide(3));
        }
        for d in own_fns.iter().filter(|d| !own_closures.contains(d)) {
            drop_orphan(cx, *d);
        }
        let end = Lens::now(cx);
        if let Some(frame) = cx.rechecks.last_mut() {
            frame.segments = vec![(m, end)];
            frame.reuse = own_closures.into_iter().rev().collect();
        }
        if let Some((name, count)) = &self.closures {
            match count {
                Some(n) => cx.closure_counts.insert(name.clone(), *n),
                None => cx.closure_counts.remove(name),
            };
        }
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
    cx.rechecks.push(Frame::default());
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
        outer.segments.push((start, end));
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
    let segments = (cx.rechecks.last()).map_or_else(Vec::new, |f| f.segments.clone());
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
    /// with as many completed bodies as the mark saw: its rollback still drops its segment, and
    /// keeps the one recorded before the mark.
    #[test]
    fn rollback_drops_the_segments_after_a_mark_inside_a_body() {
        let mut frame = Frame::default();
        frame.segments.push((lens(0), lens(0)));
        // Mark::here: one segment so far, one completed body (the first one's).
        let at = frame.segments.len();
        let mark = lens(1);
        // A body checked during the try: its segment ends before it is completed.
        frame.segments.push((lens(1), lens(1)));
        assert_eq!(frame.segments[1].1.completed, mark.completed);
        frame.truncate_segments(at);
        assert_eq!(frame.segments.len(), 1);
        assert_eq!(frame.segments[0].1.completed, 0);
    }
}
