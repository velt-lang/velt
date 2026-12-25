//! What each body's check added, recorded for a kept check (`crate::kept`), and the bodies such a
//! check forgets to check them again. How one check undoes a body's is `super`.

use super::*;

/// What a body's check added, recorded for a kept check (crate `kept`, dev-warm-front-end.md
/// step 3 "C3"), which checks the body again long after the lists grew past it: where its
/// additions start and end in each list, the segments of the bodies it checked meanwhile (theirs,
/// not its own), its function's closure count then, and whether its result was inferred.
#[derive(Clone)]
pub(crate) struct BodyRecord {
    pub(super) start: Lens,
    pub(super) end: Lens,
    pub(super) segments: Vec<(Lens, Lens)>,
    closures: Option<(String, Option<u32>)>,
    inferred: bool,
}

/// Records `def`'s check, which started at `mark` and is done but for leaving its frame, when the
/// context records bodies (`Ctx::body_records`).
pub(crate) fn record(cx: &mut Ctx, def: DefId, mark: &Mark, inferred: bool) {
    if cx.body_records.is_none() {
        return;
    }
    let mut segments = (cx.rechecks.last()).map_or_else(Vec::new, |f| {
        (f.parts.iter().filter(|p| p.of == PartOf::Body))
            .map(|p| (p.start, p.end))
            .collect()
    });
    let end = Lens::now(cx);
    let globals = cx.rec.globals_done[mark.lens.globals_done..end.globals_done].iter();
    segments.extend(places(cx, globals));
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

/// Where the recorded checks of `defs` start and end.
fn places<'a>(cx: &Ctx, defs: impl Iterator<Item = &'a DefId>) -> Vec<(Lens, Lens)> {
    let Some(records) = cx.body_records.as_ref() else {
        return vec![];
    };
    defs.filter_map(|d| records.get(d).map(|r| (r.start, r.end)))
        .collect()
}

/// Records the check of the module constant (or static field) `d`, which started when the lists
/// were `start` long and its closures were numbered from `closures` on, as [`record`] does a
/// body's. A constant's check has no frame, so what it checked meanwhile is told by the lists.
pub(crate) fn record_global(cx: &mut Ctx, d: DefId, start: Lens, closures: (String, Option<u32>)) {
    if cx.body_records.is_none() {
        return;
    }
    let end = Lens::now(cx);
    let bodies = cx.rec.completed[start.completed..end.completed].iter();
    let globals = cx.rec.globals_done[start.globals_done..end.globals_done].iter();
    let inside = bodies.map(|(b, _)| b).chain(globals.filter(|g| **g != d));
    let record = BodyRecord {
        segments: places(cx, inside),
        start,
        end,
        closures: Some(closures),
        inferred: false,
    };
    if let Some(records) = cx.body_records.as_mut() {
        records.insert(d, record);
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
    drop_own(&mut cx.fn_sites.value_stores, &own(&|l| l.value_stores));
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
    drop_own(&mut c.left_out.made, &copies(9));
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
    drop_own(&mut cx.rec.globals_done, &own(&|l| l.globals_done));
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
    let place = |d: DefId| match cx.global(d) {
        Some(g) => g.src.init.map_or(g.src.span, |e| e.span),
        None => match cx.fn_info(d).source.get() {
            Some(crate::defs::FnSource::Decl(decl)) => decl.body.span,
            _ => cx.fn_info(d).span,
        },
    };
    let places: Vec<velt_common::Span> = defs.iter().map(|&d| place(d)).collect();
    let bodies = Bodies::new(cx, places);
    forget_places(cx, &bodies);
    for (def, r) in &records {
        forget_notes(cx, *def);
        if let Some((name, count)) = &r.closures {
            match count {
                Some(n) => cx.closure_counts.insert(name.clone(), *n),
                None => cx.closure_counts.remove(name),
            };
        }
        cx.defs[def.0 as usize] = None;
        if let Some(stored) = cx
            .global(*def)
            .map(|g| crate::collect::stored_from_start(cx, g))
        {
            let error = cx.ty.error;
            if let crate::defs::DefInfo::Global(g) = &mut cx.info[def.0 as usize] {
                (g.ty, g.weak, g.stored, g.init) = (error, false, stored, None);
                g.state = BodyState::Unchecked;
            }
            continue;
        }
        let f = cx.fn_info_mut(*def);
        f.state = BodyState::Unchecked;
        if r.inferred {
            f.ret_source = RetSource::Body;
        }
    }
    Ok(())
}

/// The functions a generator is as a value (`gen_value.rs`) that the check of function `d`'s body
/// made, in order.
pub(crate) fn generator_values_in(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let Some(crate::defs::FnSource::Decl(decl)) = cx.fn_info(d).source.get() else {
        return vec![];
    };
    let body = Bodies::new(cx, vec![decl.body.span]);
    let mut out: Vec<DefId> = (cx.generator_values.values().map(|(c, _)| *c))
        .filter(|&c| body.holds(&cx.fn_info(c).span))
        .collect();
    out.sort_unstable();
    out
}

/// Where the bodies of some functions are, without the functions declared in them, whose checks
/// are their own.
pub(crate) struct Bodies {
    places: Vec<velt_common::Span>,
    declared: Vec<velt_common::Span>,
}

impl Bodies {
    pub fn new(cx: &Ctx, places: Vec<velt_common::Span>) -> Bodies {
        let mut out = Bodies {
            places,
            declared: vec![],
        };
        let own = (cx.info.iter()).filter_map(|i| {
            let crate::defs::DefInfo::Fn(f) = i else {
                return None;
            };
            let Some(crate::defs::FnSource::Decl(decl)) = f.source.get() else {
                return None;
            };
            let (body, lo) = (decl.body.span, f.span.lo.min(decl.body.span.lo));
            let whole = velt_common::Span { lo, ..body };
            (out.within(&whole) && !out.places.contains(&body)).then_some(whole)
        });
        out.declared = own.collect();
        out
    }

    fn within(&self, s: &velt_common::Span) -> bool {
        (self.places.iter()).any(|p| p.file == s.file && p.lo <= s.lo && s.hi <= p.hi)
    }

    /// Is `s` a place in one of the bodies?
    pub fn holds(&self, s: &velt_common::Span) -> bool {
        self.within(s)
            && !(self.declared.iter()).any(|d| d.file == s.file && d.lo <= s.lo && s.hi <= d.hi)
    }
}

/// Forgets what the checks of the `bodies` recorded by the place of an expression.
pub(crate) fn forget_places(cx: &mut Ctx, bodies: &Bodies) {
    let inside = |s: &velt_common::Span| bodies.holds(s);
    cx.fn_shapes.retain(|s, _| !inside(s));
    cx.frozen_elems.retain(|s| !inside(s));
    cx.loop_roots.retain(|s, _| !inside(s));
    cx.late_consts.retain(|s| !inside(s));
    cx.widening_values.retain(|s, _| !inside(s));
    cx.default_throws.retain(|s, _| !inside(s));
    cx.generic_defaults.retain(|s, _| !inside(s));
    cx.delegate_closes.retain(|s, _| !inside(s));
    cx.super_calls.retain(|s| !inside(s));
    cx.catch_spans.retain(|s| !inside(s));
    cx.any_off_catches.retain(|s| !inside(s));
}

/// Forgets what the check of `def`'s body noted of it.
pub(crate) fn forget_notes(cx: &mut Ctx, def: DefId) {
    cx.literal_types.remove(&def);
    cx.any_uses.remove(&def);
    cx.late_returns.forget(def);
    cx.key_bodies.forget(def);
}

/// When `def`'s recorded check started, in the order bodies were checked (how many were done
/// then): edited bodies are checked again in the order of their first checks.
pub(crate) fn recorded_at(cx: &Ctx, def: DefId) -> Option<usize> {
    let r = cx.body_records.as_ref()?.get(&def)?;
    Some(r.start.completed)
}
