//! What each body's check added, recorded for a kept check (`crate::kept`), and the bodies such a
//! check forgets to check them again. How one check undoes a body's is `super`.

use super::places::{each_list, Forget, PutBack};
use super::*;
use rustc_hash::FxHashSet;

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
    /// The definitions allocated meanwhile, by number.
    defs: Own,
    /// How many function types waited for their conversion function before it (`Node::views`).
    views: usize,
    checked: Checked,
}

/// The records of a kept check's bodies, by what each is the body of. Copies of the context share
/// those there were when it was kept ([`Records::share`]).
#[derive(Clone, Default)]
pub(crate) struct Records {
    shared: std::rc::Rc<rustc_hash::FxHashMap<DefId, BodyRecord>>,
    since: rustc_hash::FxHashMap<DefId, BodyRecord>,
}

impl Records {
    pub(crate) fn get(&self, d: &DefId) -> Option<&BodyRecord> {
        self.since.get(d).or_else(|| self.shared.get(d))
    }

    fn insert(&mut self, d: DefId, record: BodyRecord) {
        self.since.insert(d, record);
    }

    /// Copies made from here on share the records there are.
    pub(crate) fn share(&mut self) {
        if self.since.is_empty() {
            return;
        }
        let mut all = std::mem::take(&mut self.since);
        for (d, r) in self.shared.iter() {
            all.entry(*d).or_insert_with(|| r.clone());
        }
        self.shared = std::rc::Rc::new(all);
    }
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
        let mut others = vec![];
        own(n, start, &mut segments, &mut made, &mut others);
        let record = BodyRecord {
            start,
            end,
            segments,
            made,
            defs: (n.defs.0, n.defs.1, others),
            views: n.views,
            checked: checked.clone(),
        };
        records.insert(*def, record);
    });
    cx.body_records = Some(records);
}

/// The segments of the bodies and constants checked for `n`, written out from `at` on, what `n`
/// made, and which definitions were allocated for the `others`.
fn own(
    n: &Node,
    at: Lens,
    segments: &mut Vec<(Lens, Lens)>,
    made: &mut Made,
    others: &mut Vec<(usize, usize)>,
) {
    n.noted.made().into_iter().for_each(|m| made.add(m));
    let mut before = Lens::default();
    for c in &n.children {
        let start = at.plus(c.at).plus(before);
        match c.of {
            Of::Once => own(c, start, segments, made, others),
            _ => {
                segments.push((start, start.plus(c.len())));
                others.push(c.defs);
            }
        }
        before = before.plus(c.len());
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
    drop_where(v, from, |i, x| {
        let mine = |(s, e, keep): &Own| {
            (*s..*e).contains(&i) && !keep.iter().any(|&(a, b)| (a..b).contains(&i))
        };
        own.iter().any(mine) && go(x)
    })
}

/// [`drop_own`] of the elements from `from` on that `go`, by index and element.
pub(super) fn drop_where<T>(
    v: &mut Vec<T>,
    from: usize,
    go: impl Fn(usize, &T) -> bool,
) -> (Vec<T>, Vec<(usize, usize)>) {
    let tail = v.split_off(from.min(v.len()));
    let (mut dropped, mut places) = (vec![], vec![]);
    for (i, x) in tail.into_iter().enumerate() {
        if !go(from + i, &x) {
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

/// Where the code of `d` is: a function's body, a variable's initializer.
pub(crate) fn code_place(cx: &Ctx, d: DefId) -> velt_common::Span {
    match cx.global(d) {
        Some(g) => g.src.init.map_or(g.src.span, |e| e.span),
        None => match cx.fn_info(d).source.get() {
            Some(crate::defs::FnSource::Decl(decl)) => decl.body.span,
            _ => cx.fn_info(d).span,
        },
    }
}

/// The definitions `gone`, to be left without code once their checks are undone ([`leave_empty`]): each as it is,
/// and a variable's value.
pub(crate) fn to_leave(cx: &Ctx, gone: &[DefId]) -> Vec<Left> {
    let value = |d: DefId| cx.global(d).and_then(|g| g.init.clone());
    (gone.iter())
        .map(|&d| (d, cx.defs[d.0 as usize].clone(), value(d)))
        .collect()
}

pub(crate) type Left = (DefId, Option<Def>, Option<crate::hir::Expr>);

/// Leaves definitions of functions and variables that are gone without code, under a name that says so: nothing
/// refers to them, and their numbers stay.
pub(crate) fn leave_empty(cx: &mut Ctx, left: Vec<Left>) {
    for (d, mut def, value) in left {
        cx.fn_defs.retain(|f| *f != d);
        if let Some(Def::Fn(f)) = &mut def {
            f.body.block.stmts.clear();
            f.body.block.value = None;
            f.captures.clear();
            f.name = crate::interface::taken_out(&f.name, d);
            cx.fn_info_mut(d).state = BodyState::Done;
        }
        // (A variable's definition is made of its record in the end: `finalize::fixed_def`.)
        if let crate::defs::DefInfo::Global(g) = &mut cx.info[d.0 as usize] {
            g.qual_name = crate::interface::taken_out(&g.qual_name, d);
            g.stored = false;
            g.state = BodyState::Done;
            g.init = value.map(|mut value| {
                value.kind = crate::hir::ExprKind::Lit(crate::hir::Lit::Null);
                value
            });
        }
        cx.defs[d.0 as usize] = def;
        cx.rec.orphans.insert(d);
    }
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
        if r.made.once.iter().any(|o| o.made) {
            return Err(*def);
        }
    }
    // What the generated-code demand walked of the bodies (`generated::demand::Walked`) holds
    // these bodies' calls as they were: walked again.
    cx.rec.type_orders_at.clear(); // No try is on, and the lists' entries move.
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
    let defs_made: Vec<DefId> = (records.iter())
        .flat_map(|(_, r)| {
            let (s, e, keep) = &r.defs;
            (*s..*e).filter(move |i| !keep.iter().any(|&(a, b)| (a..b).contains(i)))
        })
        .map(|i| DefId(i as u32))
        .collect();
    cx.offer_again(defs_made.into_iter());
    cx.rec.again.ends = records.iter().map(|(d, r)| (*d, r.defs.1)).collect();
    cx.rec.again.views_before = records.iter().map(|(d, r)| (*d, r.views)).collect();
    let mut made = Made::default();
    for (_, r) in &records {
        made.add(&r.made);
    }
    let mut lists = Forget {
        own: &own,
        places: vec![],
    };
    each_list(cx, &mut lists);
    drop_own(&mut cx.diags, &own(&|l| l.diags as usize), |_| true);
    // The functions of interface implementations stay (`super::keep_impl_fns`), and closures of
    // theirs.
    let mut fns = std::mem::take(&mut cx.fn_defs);
    let of: FxHashSet<DefId> = made.fns.into_iter().collect();
    let own_fns = lists.found(&mut fns, |d| {
        of.contains(d) && !cx.object_impls.keeps(*d) && !cx.collected(*d)
    });
    cx.fn_defs = fns;
    let mut closures = std::mem::take(&mut cx.closure_defs);
    let kept: Vec<DefId> = (closures.iter().copied())
        .filter(|c| cx.object_impls.keeps(*c))
        .collect();
    let own_closures = lists.dropped(&mut closures, &|l| l.closures as usize, |c| {
        !cx.object_impls.keeps(*c)
    });
    cx.closure_defs = closures;
    for &c in &own_closures {
        forget_closure(cx, c);
    }
    // A generator's value wrapper (`gen_value.rs`) made by a forgotten check is made again by the
    // new one, with what its check adds (the copies of its coercions went with the old one's).
    (cx.generator_values).retain(|_, (c, _)| !own_closures.contains(c));
    cx.rec.reported.retain(|d| !made.reported.contains(d));
    let consts = lists.found(&mut cx.kept_consts, |d| made.consts.contains(d));
    crate::kept_consts::unkeep(cx, consts);
    let values = lists.found(&mut cx.objects.class_values, |(_, g)| {
        made.values.contains(g)
    });
    cx.rec.places = lists.places;
    cx.drop_class_values(values);
    for d in own_fns.iter().filter(|d| !own_closures.contains(d)) {
        drop_orphan(cx, *d);
    }
    // The closures are created again, in order, under the names they had.
    unname(cx, &own_closures);
    renumber(cx, &own_closures, &kept);
    cx.rec.offered = own_closures;
    // What the checks recorded by the place of an expression inside the bodies: the new bodies
    // record their own, and an old place left behind would be read for whatever is now there.
    let places: Vec<velt_common::Span> = defs.iter().map(|&d| code_place(cx, d)).collect();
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
    cx.offer_converts(inside);
    cx.offer_views(inside);
    cx.fn_shapes.retain(|s, _| !inside(s));
    cx.frozen_elems.retain(|s| !inside(s));
    cx.loop_roots.retain(|s, _| !inside(s));
    cx.late_consts.retain(|s| !inside(s));
    cx.widening_values.retain(|s, _| !inside(s));
    cx.default_throws.retain(|s, _| !inside(s));
    cx.generic_defaults.retain(|s, _| !inside(s));
    cx.delegate_closes.retain(|s, _| !inside(s));
    cx.super_calls.retain(|s| !inside(s));
    cx.tested_reads.retain(|s| !inside(s));
    cx.throwing_ops.retain(|s| !inside(s));
    cx.hidden_throws.retain(|s| !inside(s));
    cx.fn_sites.held_params.retain(|s| !inside(s));
    cx.method_facts.forget(inside);
    cx.iface_writes.array_reads.forget(inside);
    // (Of these an entry left behind would refuse more than the program has, never less.)
    cx.adapter_uses.retain(|(_, s)| !inside(s));
    cx.c_thunks.retain(|(_, s)| !inside(s));
    cx.any_thread_callbacks.retain(|(_, s)| !inside(s));
    cx.native_callbacks.retain(|s| !inside(s));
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
        if r.checked.inferred {
            f.ret_source = RetSource::Body;
        }
    }
    Ok(())
}

/// The bodies `forget_all` forgot are checked again: what they added stands where it did.
pub(crate) fn put_back(cx: &mut Ctx) {
    // One that isn't made again has the body and the captures it had, and the passes after this go over every
    // definition.
    let offered = std::mem::take(&mut cx.rec.offered);
    drop_unmade_closures(cx, &offered);
    cx.rec.type_orders_at.clear();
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

/// When `def`'s recorded check started, in the order bodies were checked (how many were done
/// then): edited bodies are checked again in the order of their first checks.
pub(crate) fn recorded_at(cx: &Ctx, def: DefId) -> Option<usize> {
    let r = cx.body_records.as_ref()?.get(&def)?;
    Some(r.checked.started)
}
