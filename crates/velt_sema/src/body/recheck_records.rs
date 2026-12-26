//! What each body's check added, recorded for a kept check (`crate::kept`), and the bodies such a
//! check forgets to check them again. How one check undoes a body's is `super`.

use super::places::{each_list, Forget, PutBack};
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
pub(super) type Own = (usize, usize, Vec<(usize, usize)>);

/// Drops `v`'s elements that lie in any of `own` (indices of `v` as it is) and `go`, and returns
/// them, in order; later elements move down. One pass, so every range is read against the same
/// list. And where they stood: before which of the elements left, how many.
pub(super) fn drop_own<T>(
    v: &mut Vec<T>,
    own: &[Own],
    go: impl Fn(&T) -> bool,
) -> (Vec<T>, Vec<(usize, usize)>) {
    let Some(from) = own.iter().map(|(s, _, _)| *s).min() else {
        return (vec![], vec![]);
    };
    let tail = v.split_off(from.min(v.len()));
    let (mut dropped, mut places) = (vec![], vec![]);
    for (i, x) in tail.into_iter().enumerate() {
        let i = from + i;
        let mine = |(s, e, keep): &Own| {
            (*s..*e).contains(&i) && !keep.iter().any(|&(a, b)| (a..b).contains(&i))
        };
        if !own.iter().any(mine) || !go(&x) {
            v.push(x);
            continue;
        }
        dropped.push(x);
        match places.last_mut() {
            Some((at, n)) if *at == v.len() => *n += 1,
            _ => places.push((v.len(), 1)),
        }
    }
    (dropped, places)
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
    // Defaults that one of them was the first to use, with functions made for them that would go
    // with it (`once_done`), are checked by the cold check.
    for (def, r) in &records {
        let own =
            |i: usize| !(r.segments.iter()).any(|(a, b)| (a.once_done..b.once_done).contains(&i));
        if (r.start.once_done..r.end.once_done).any(|i| cx.rec.once_done[i].made && own(i)) {
            return Err(*def);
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
    // An adapter is made for whichever body needs it first and used by all: its functions stay.
    // What the bodies made is made again as it was (`made_again.rs`).
    let adapters: Vec<DefId> = (cx.iface_adapters.values())
        .flat_map(|a| cx.impls[a.impl_index as usize].methods.clone())
        .collect();
    cx.object_impls.keep(adapters, vec![], vec![]);
    let made: Vec<DefId> = own(&|l| l.defs)
        .iter()
        .flat_map(|(s, e, keep)| {
            (*s..*e).filter(move |i| !keep.iter().any(|&(a, b)| (a..b).contains(i)))
        })
        .map(|i| DefId(i as u32))
        .collect();
    cx.offer_again(made.into_iter());
    cx.rec.again.ends = records.iter().map(|(d, r)| (*d, r.end.defs)).collect();
    let mut lists = Forget {
        own: &own,
        places: vec![],
    };
    each_list(cx, &mut lists);
    drop_own(&mut cx.diags, &own(&|l| l.diags), |_| true);
    // The functions of interface implementations stay (`super::keep_impl_fns`), and closures of
    // theirs.
    let mut fns = std::mem::take(&mut cx.fn_defs);
    let go = |d: &DefId| !cx.object_impls.keeps(*d) && !cx.collected(*d);
    let own_fns = lists.dropped(&mut fns, &|l| l.fn_defs, go);
    cx.fn_defs = fns;
    let mut closures = std::mem::take(&mut cx.closure_defs);
    let before = closures.clone();
    let own_closures = lists.dropped(&mut closures, &|l| l.closures, |c| {
        !cx.object_impls.keeps(*c)
    });
    cx.closure_defs = closures;
    let kept: Vec<DefId> = (before.into_iter())
        .filter(|c| cx.object_impls.keeps(*c))
        .collect();
    for &c in &own_closures {
        forget_closure(cx, c);
    }
    // A generator's value wrapper (`gen_value.rs`) made by a forgotten check is made again by the
    // new one, with what its check adds (the copies of its coercions went with the old one's).
    (cx.generator_values).retain(|_, (c, _)| !own_closures.contains(c));
    drop_own(&mut cx.rec.reported, &own(&|l| l.reported), |_| true);
    drop_own(&mut cx.rec.completed, &own(&|l| l.completed), |_| true);
    cx.rec.completed.retain(|(d, _)| !defs.contains(d));
    drop_own(&mut cx.rec.globals_done, &own(&|l| l.globals_done), |_| {
        true
    });
    let consts = lists.dropped(&mut cx.kept_consts, &|l| l.kept, |_| true);
    crate::kept_consts::unkeep(cx, consts);
    let values = lists.dropped(&mut cx.objects.class_values, &|l| l.class_values, |_| true);
    cx.rec.places = lists.places;
    cx.drop_class_values(values);
    for d in own_fns.iter().filter(|d| !own_closures.contains(d)) {
        drop_orphan(cx, *d);
    }
    // The closures are created again, in order, under the names they had.
    renumber(cx, &own_closures, &kept);
    // What the checks recorded by the place of an expression inside the bodies: the new bodies
    // record their own, and an old place left behind would be read for whatever is now there.
    let bodies = Bodies::of(cx, defs);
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
            // Or by a use of it whose check stays.
            .map(|g| crate::collect::stored_from_start(cx, g) || cx.kept_consts.contains(def))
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

/// The bodies `forget_all` forgot are checked again: what they added stands where it did.
pub(crate) fn put_back(cx: &mut Ctx) {
    let mut back = PutBack(std::mem::take(&mut cx.rec.places).into_iter());
    each_list(cx, &mut back);
    back.back(&mut cx.fn_defs);
    back.back(&mut cx.closure_defs);
    back.back(&mut cx.kept_consts);
    back.back(&mut cx.objects.class_values);
}

/// Why what the bodies checked again made isn't what it was, if it isn't (`made_again.rs`).
pub(crate) fn made_otherwise(cx: &mut Ctx) -> Option<String> {
    cx.made_otherwise()
}

/// Where the declarations in a piece of code are.
struct Declared(Vec<velt_common::Span>);

impl<'a> velt_syntax::visit::Visit<'a> for Declared {
    fn item(&mut self, item: &'a velt_syntax::ast::Item) {
        self.0.push(item.span);
    }
}

/// The functions a generator is as a value (`gen_value.rs`) that the check of function `d`'s body
/// made, in order.
pub(crate) fn generator_values_in(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let body = Bodies::of(cx, &[d]);
    let mut out: Vec<DefId> = (cx.generator_values.values().map(|(c, _)| *c))
        .filter(|&c| body.holds(&cx.fn_info(c).span))
        .collect();
    out.sort_unstable();
    out
}

/// Where the bodies of some functions and variables are, without the functions and classes declared
/// in them: definitions of their own, whose bodies aren't checked again with them.
pub(crate) struct Bodies {
    places: Vec<velt_common::Span>,
    declared: Vec<velt_common::Span>,
}

impl Bodies {
    pub fn of(cx: &Ctx, defs: &[DefId]) -> Bodies {
        let place = |d: DefId| match cx.global(d) {
            Some(g) => g.src.init.map_or(g.src.span, |e| e.span),
            None => match cx.fn_info(d).source.get() {
                Some(crate::defs::FnSource::Decl(decl)) => decl.body.span,
                _ => cx.fn_info(d).span,
            },
        };
        let mut declared = Declared(vec![]);
        for &d in defs {
            match (cx.global(d), cx.try_fn(d).map(|f| f.source.get())) {
                (Some(g), _) => (g.src.init.iter())
                    .for_each(|e| velt_syntax::visit::walk_expr(e, &mut declared)),
                (_, Some(Some(crate::defs::FnSource::Decl(decl)))) => {
                    velt_syntax::visit::walk_fn(decl, &mut declared)
                }
                _ => {}
            }
        }
        Bodies {
            places: defs.iter().map(|&d| place(d)).collect(),
            declared: declared.0,
        }
    }

    /// Is `s` a place in one of the bodies?
    pub fn holds(&self, s: &velt_common::Span) -> bool {
        let within = |places: &[velt_common::Span]| {
            (places.iter()).any(|p| p.file == s.file && p.lo <= s.lo && s.hi <= p.hi)
        };
        within(&self.places) && !within(&self.declared)
    }
}

/// Forgets what the checks of the `bodies` recorded by the place of an expression.
pub(crate) fn forget_places(cx: &mut Ctx, bodies: &Bodies) {
    let inside = |s: &velt_common::Span| bodies.holds(s);
    cx.offer_converts(inside);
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
    cx.fn_sites.wraps.by.remove(&def);
    cx.late_returns.forget(def);
    cx.flat_bodies.forget(def);
    cx.key_bodies.forget(def);
}

/// When `def`'s recorded check started, in the order bodies were checked (how many were done
/// then): edited bodies are checked again in the order of their first checks.
pub(crate) fn recorded_at(cx: &Ctx, def: DefId) -> Option<usize> {
    let r = cx.body_records.as_ref()?.get(&def)?;
    Some(r.start.completed)
}
