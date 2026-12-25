//! What each body's check added, recorded for a kept check (`crate::kept`), and the bodies such a
//! check forgets to check them again. How one check undoes a body's is `super`.

use super::*;

/// What a body's check added, recorded for a kept check (crate `kept`, dev-warm-front-end.md
/// step 3 "C3"), which checks the body again long after the lists grew past it: where its notes
/// start and end in each list, the segments of the bodies it checked meanwhile (theirs, not its
/// own), what it made of what every body can find, and how its check went.
#[derive(Clone)]
pub(crate) struct BodyRecord {
    start: Lens,
    end: Lens,
    segments: Vec<(Lens, Lens)>,
    made: Made,
    checked: Checked,
}

/// Records the bodies and constants in `node`, which is about to be written out into the lists of
/// `cx`, when the context records bodies (`Ctx::body_records`).
pub(super) fn record(cx: &mut Ctx, node: &Node) {
    let Some(mut records) = cx.body_records.take() else {
        return;
    };
    node.places(Lens::now(cx), &mut |n, start, end| {
        let (Of::Body(def, checked) | Of::Global(def, checked)) = &n.of else {
            return;
        };
        // What is made once for it is its own.
        let (mut segments, mut made) = (vec![], Made::default());
        own(n, start, &mut segments, &mut made);
        let record = BodyRecord {
            start,
            end,
            segments,
            made,
            checked: checked.clone(),
        };
        records.insert(*def, record);
    });
    cx.body_records = Some(records);
}

/// The segments of the bodies and constants checked for `n`, written out from `at` on, and what
/// `n` made.
fn own(n: &Node, at: Lens, segments: &mut Vec<(Lens, Lens)>, made: &mut Made) {
    made.add(&n.lists.made);
    let mut before = Lens::default();
    for c in &n.children {
        let start = at.plus(c.at).plus(before);
        match c.of {
            Of::Once => own(c, start, segments, made),
            _ => segments.push((start, start.plus(c.len()))),
        }
        before = before.plus(c.len());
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
    drop_own(&mut cx.thread_local_uses, &own(&|l| l.thread_local_uses));
    drop_own(&mut cx.fresh_checks, &own(&|l| l.fresh_checks));
    drop_own(&mut cx.ctor_this_calls, &own(&|l| l.this_calls));
    drop_own(&mut cx.key_orders, &own(&|l| l.key_orders));
    drop_own(&mut cx.literal_orders, &own(&|l| l.literal_orders));
    drop_own(&mut cx.param_field_writes, &own(&|l| l.param_writes));
    drop_own(&mut cx.param_proxy_targets, &own(&|l| l.param_proxies));
    drop_own(&mut cx.fn_hiding, &own(&|l| l.fn_hiding));
    let c = &mut cx.object_copies;
    drop_own(&mut c.copies, &own(&|l| l.copies));
    drop_own(&mut c.writes, &own(&|l| l.writes));
    drop_own(&mut c.seen, &own(&|l| l.seen));
    drop_own(&mut c.in_optional, &own(&|l| l.in_optional));
    drop_own(&mut c.null_literals, &own(&|l| l.null_literals));
    drop_own(&mut c.record_writes, &own(&|l| l.record_writes));
    drop_own(&mut c.view_casts, &own(&|l| l.view_casts));
    drop_own(&mut c.frozen, &own(&|l| l.frozen));
    drop_own(&mut c.defines, &own(&|l| l.defines));
    drop_own(&mut c.left_out.made, &own(&|l| l.left_out));
    drop_own(&mut cx.fn_values, &own(&|l| l.fn_values));
    drop_own(&mut cx.iface_writes.part_sites, &own(&|l| l.part_sites));
    drop_own(&mut cx.iface_writes.write_sites, &own(&|l| l.write_sites));
    drop_own(&mut cx.iface_writes.setterless, &own(&|l| l.setterless));
    let closures = drop_own(&mut cx.closure_defs, &own(&|l| l.closures));
    let kept: Vec<DefId> = (closures.iter().copied())
        .filter(|c| cx.object_impls.keeps(*c))
        .collect();
    let mut made = Made::default();
    for (_, r) in &records {
        made.add(&r.made);
    }
    let consts = std::mem::take(&mut made.consts);
    cx.kept_consts.retain(|d| !consts.contains(d));
    crate::kept_consts::unkeep(cx, consts);
    // A generator's value wrapper (`gen_value.rs`) made by a forgotten check is made again by the
    // new one, with what its check adds (the copies of its coercions went with the old one's).
    let own_closures = drop_made(cx, made, closures, false);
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
    // But for a function or class declared in one: a definition of its own, whose bodies aren't
    // checked again and record nothing anew.
    let mut declared = Declared(vec![]);
    for &d in defs {
        match (cx.global(d), cx.try_fn(d).map(|f| f.source.get())) {
            (Some(g), _) => {
                (g.src.init.iter()).for_each(|e| velt_syntax::visit::walk_expr(e, &mut declared))
            }
            (_, Some(Some(crate::defs::FnSource::Decl(decl)))) => {
                velt_syntax::visit::walk_fn(decl, &mut declared)
            }
            _ => {}
        }
    }
    let within = |s: &velt_common::Span, places: &[velt_common::Span]| {
        (places.iter()).any(|p| p.file == s.file && p.lo <= s.lo && s.hi <= p.hi)
    };
    let inside = |s: &velt_common::Span| within(s, &places) && !within(s, &declared.0);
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
    for (def, r) in &records {
        cx.literal_types.remove(def);
        cx.any_uses.remove(def);
        cx.fn_sites.wraps.by.remove(def);
        cx.late_returns.forget(*def);
        cx.flat_bodies.forget(*def);
        cx.key_bodies.forget(*def);
        if let Some((name, count)) = &r.checked.closures {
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
        if r.checked.inferred {
            f.ret_source = RetSource::Body;
        }
    }
    Ok(())
}

/// Where the declarations in a piece of code are.
struct Declared(Vec<velt_common::Span>);

impl<'a> velt_syntax::visit::Visit<'a> for Declared {
    fn item(&mut self, item: &'a velt_syntax::ast::Item) {
        self.0.push(item.span);
    }
}

/// When `def`'s recorded check started, in the order bodies were checked (how many were done
/// then): edited bodies are checked again in the order of their first checks.
pub(crate) fn recorded_at(cx: &Ctx, def: DefId) -> Option<usize> {
    let r = cx.body_records.as_ref()?.get(&def)?;
    Some(r.checked.started)
}
