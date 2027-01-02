//! The mode inference of a kept check's reload (`crate::kept`): asked again only of the functions
//! edited, and of those that read an answer that is another now.
//!
//! A reload always starts from the kept check, never from the last edit: it checks every function
//! edited since again. So what is kept here ([`Kept`]) is the kept check's own answers and stays them,
//! however long the series of edits.
//!
//! The answers are those of the least fixpoint (`super::infer`). Where no chain of calls leads from a
//! function back to it, its answers follow from its body and those of the functions it reads alone. So
//! an edited function is visited in the finished surroundings of the kept check, from its body as
//! checked, and what others can read of it ([`answers`]) compared with what the same visit gave of
//! its body in the kept check. The same: nobody else's answer can differ. Another: those that read it
//! are visited too, each from its body as checked, never from its old answer, which may be too strong
//! now.
//!
//! Anything this doesn't hold for is left to [`super::infer_modes`] over the whole program: a circle of
//! calls, a method raised with those that share its slot, a program whose rules for kept function
//! values (`super::kept_fns`) are turned on or off, anything reported.

use std::collections::hash_map::Entry;
use std::hash::Hasher;

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnInfo};
use crate::hir::{Body, Def, DefId, Expr, ExprKind as E, FnDef, PassMode, TyId};
use crate::units::codec::content_of;
use crate::visit_ref;

use super::evidence::global_closure;
use super::infer::{finish_body, settle, settle_kept_fns};
use super::kept_fns::{keeps, KeptFns};
use super::mutation::Dispatch;
use super::patch::modes_of;
use super::worklist::reads_of;

/// So many functions are visited apart from the rest; a change that reaches more goes over the whole
/// program.
const MOST: usize = 200;

/// The functions, and what was made of them, of a context.
pub(crate) struct Functions<'m> {
    pub defs: crate::ctx::DefTable<Option<Def>>,
    pub info: crate::ctx::DefTable<DefInfo<'m>>,
}

/// What the inference over the whole program says of single functions on its way.
#[derive(Default)]
pub(crate) struct Noted {
    /// The functions that keep a borrowed function value (`kept_fns::any_kept`), and whether the
    /// rules for them are on whatever a function does.
    keepers: FxHashSet<DefId>,
    waits: bool,
    /// The parameters lowered in the end (`finish::demote`), by their function.
    lowered: Vec<(DefId, Vec<usize>)>,
}

impl Noted {
    /// After the first run: are the rules for kept function values on?
    pub(super) fn first_run(&mut self, cx: &mut Ctx, fns: &[DefId]) -> bool {
        self.waits = super::kept_fns::settlers_wait(cx);
        self.keepers = fns.iter().copied().filter(|d| keeps(cx, *d)).collect();
        self.waits || !self.keepers.is_empty()
    }

    /// Every mode is settled, and none lowered yet.
    pub(super) fn settled(&mut self, cx: &Ctx) {
        let mut of: Vec<DefId> = cx.fn_values.iter().map(|(d, ..)| *d).collect();
        of.sort_unstable();
        of.dedup();
        let lowered = of.into_iter().map(|d| (d, super::finish::to_demote(cx, d)));
        self.lowered = lowered.filter(|(_, l)| !l.is_empty()).collect();
    }
}

/// The answers of a kept check, and what is needed to tell whether one still holds.
pub(crate) struct Kept<'m> {
    /// Every function as the inference left it.
    after: Functions<'m>,
    kept_fns: KeptFns,
    noted: Noted,
    /// The functions used as values: lowered.
    values: Vec<DefId>,
    /// By function outside every other: what others can read of it and its closures, visited in the
    /// finished surroundings ([`answers`]).
    own: FxHashMap<DefId, u64>,
    shared: Shared,
    /// By function or interface: the functions (outside every other) that read its answers, and by
    /// function those it reads.
    readers: FxHashMap<DefId, Vec<DefId>>,
    reads: FxHashMap<DefId, Vec<DefId>>,
    dispatch: Dispatch,
    groups: FxHashMap<DefId, Vec<usize>>,
    slots: FxHashMap<DefId, Vec<usize>>,
    /// How many definitions, types and kept constants there were.
    sizes: [usize; 3],
    /// The constants the inference keeps in the module state (`crate::kept_consts::keep`), each for a
    /// function that names it.
    consts: Vec<DefId>,
    /// What else the inference reads ([`surroundings`]), from the first type the passes made on.
    from: usize,
    surroundings: [u64; 5],
}

/// What the inference reads of the program beside its functions, and an edit may change: the types
/// from `from` on (as many, they may be others), the implementations (whose methods share slots),
/// whether something is read out of a `shared`, whether a promise's settlers wait, and how many names of std's
/// there are.
fn surroundings(cx: &Ctx, from: usize) -> [u64; 5] {
    let mut types = FxHasher::default();
    for t in from..cx.ty.table.len() {
        types.write_u64(content_of(cx.ty.table.kind(TyId(t as u32))));
    }
    let waits = super::kept_fns::settlers_wait(cx);
    [
        types.finish(),
        content_of(&cx.impls),
        cx.frozen_reads.into(),
        waits.into(),
        // A save may bring the first name of a class whose module is there already.
        cx.prelude.len() as u64,
    ]
}

fn sizes(cx: &Ctx) -> [usize; 3] {
    [cx.defs.len(), cx.ty.table.len(), cx.kept_consts.len()]
}

/// The function or closure `d` and the closures made in it, however deep: each after the one that makes
/// it. (Of a body as checked or as the inference left it: it makes no closure and takes none away.)
fn family(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let mut out = vec![d];
    let mut at = 0;
    while let Some(&d) = out.get(at) {
        at += 1;
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
                if let E::Closure(c) = e.kind {
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
            });
        }
    }
    out
}

/// Do the functions `of` name one of the constants `consts`?
fn names_one(cx: &Ctx, of: &[DefId], consts: &[DefId]) -> bool {
    let mut hit = false;
    for m in of.iter().filter(|_| !consts.is_empty()) {
        if let Some(Def::Fn(f)) = &cx.defs[m.0 as usize] {
            visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
                hit |= matches!(e.kind, E::Global(g) if consts.contains(&g));
            });
        }
    }
    hit
}

/// The parameters a function borrows and shares into what it keeps, itself or through one it calls
/// (`infer::kept_by_share`): what its caller reads of its body, which no mode says.
type Shared = FxHashSet<(DefId, usize)>;

/// [`Shared`] of all of `fns`.
fn shared_params(cx: &Ctx, fns: &[DefId]) -> Shared {
    let mut from: FxHashMap<(DefId, usize), Vec<(DefId, usize)>> = FxHashMap::default();
    let mut work = vec![];
    for &d in fns {
        super::infer::param_shares(cx, d, &mut |k, to| match to {
            None => work.push((d, k)),
            Some(to) => from.entry(to).or_default().push((d, k)),
        });
    }
    let mut out = Shared::default();
    while let Some(p) = work.pop() {
        if out.insert(p) {
            work.extend(from.get(&p).into_iter().flatten());
        }
    }
    out
}

/// Notes in `shared`, which is right for every function they call, what the functions `of` share.
fn share_again(cx: &Ctx, of: &[DefId], shared: &mut Shared) {
    shared.retain(|(d, _)| !of.contains(d));
    let mut on = vec![];
    for &d in of {
        super::infer::param_shares(cx, d, &mut |k, to| match to {
            None => _ = shared.insert((d, k)),
            Some(to) => on.push(((d, k), to)),
        });
    }
    // One of them may call itself.
    while let Some(at) = on.iter().position(|(_, to)| shared.contains(to)) {
        shared.insert(on.swap_remove(at).0);
    }
}

/// What others can read of the answers for the functions `of`, as one number. Every field of both
/// records is named here, so that a new one is decided on.
fn answers(cx: &Ctx, of: &[DefId], shared: &Shared) -> u64 {
    let mut h = FxHasher::default();
    let modes = |h: &mut FxHasher, m: PassMode| h.write_u8(m as u8);
    for &d in of {
        let (DefInfo::Fn(info), Some(Def::Fn(f))) =
            (&cx.info[d.0 as usize], &cx.defs[d.0 as usize])
        else {
            continue;
        };
        #[rustfmt::skip]
        let FnInfo {
            this, params, fixed_modes, escaping, keeps_fn_params, soft_params, modified_params,
            modified_captures, written_params, written_captures, known_params, known_captures,
            lent_fn_params,
            // Its declaration's, or its check's, which a reload has compared already
            // (`kept_reload::signature`).
            name: _, name_span: _, span: _, module: _, kind: _, generics: _, ret: _, ret_span: _,
            ret_source: _, source: _, state: _, throw_srcs: _, declared_throws: _, owner: _,
            is_async: _, host: _, c: _, intrinsic: _, unsafe_intrinsic: _, rest: _, sig_unsafe: _,
            generator: _, extern_sig: _, is_generator: _, is_async_gen: _, is_private: _,
            is_getter: _, inline_marker: _, variants: _, inherits_this: _, ret_this: _,
            assigns_capture: _,
            // Read for its own body alone.
            local_kinds: _, soft_moves: _, mutated_captures: _, mutated_through: _, body_facts: _,
            // Later rules'.
            throws: _,
        } = &**info;
        h.write_u32(d.0);
        this.iter().for_each(|t| modes(&mut h, t.mode));
        params.iter().for_each(|p| modes(&mut h, p.mode));
        for b in [*fixed_modes, *escaping, *keeps_fn_params] {
            h.write_u8(u8::from(b));
        }
        soft_params.iter().for_each(|k| h.write_usize(*k));
        h.write_u8(0xff);
        for w in [
            *modified_params,
            *modified_captures,
            *written_params,
            *written_captures,
            *known_params,
            *known_captures,
            *lent_fn_params,
        ] {
            h.write_u64(w);
        }
        #[rustfmt::skip]
        let FnDef {
            params, captures, body: Body { locals, block: _ }, shares_captures,
            name: _, generics: _, ret: _, is_async: _, is_generator: _, self_ty: _, span: _,
            // Later rules'.
            let_go: _, throws: _,
        } = f;
        for p in params {
            modes(&mut h, p.mode);
            h.write_u8(u8::from(locals[p.local.0 as usize].mutable));
        }
        for c in captures {
            modes(&mut h, c.mode);
            h.write_u8(u8::from(locals[c.inner.0 as usize].mutable));
        }
        h.write_u8(u8::from(*shares_captures));
        for k in (0..params.len()).filter(|k| shared.contains(&(d, *k))) {
            h.write_usize(k);
        }
        h.write_u8(0xff);
        let mut forced: Vec<u32> = (cx.kept_fns.forced.iter())
            .filter(|(of, _)| *of == d)
            .map(|(_, l)| l.0)
            .collect();
        forced.sort_unstable();
        forced.into_iter().for_each(|l| h.write_u32(l));
    }
    h.finish()
}

/// Visits `of` ([`family`]), whose bodies are as checked, to the end in the surroundings `cx` has.
/// `rules`: those for kept function values are on in the end. Whether one of them keeps one.
fn visit(cx: &mut Ctx, of: &[DefId], rules: bool) -> bool {
    let none = Dispatch::none();
    cx.kept_fns.forced.retain(|(d, _)| !of.contains(d));
    super::kept_fns::note_parents(cx, of);
    cx.kept_fns.on = false;
    settle(cx, of, &none, None);
    let kept = of.iter().any(|d| keeps(cx, *d));
    if rules {
        settle_kept_fns(cx, of, &none);
    }
    cx.kept_fns.on = rules;
    kept
}

/// Puts the modes back that the last step of the inference lowered in all but `leave`.
fn put_back(cx: &mut Ctx, lowered: &[(DefId, Vec<usize>)], leave: &FxHashSet<DefId>) {
    for (d, params) in lowered.iter().filter(|(d, _)| !leave.contains(d)) {
        let info = cx.fn_info_mut(*d);
        params
            .iter()
            .for_each(|&k| info.params[k].mode = PassMode::BorrowMut);
    }
}

/// Lowers them again.
fn lower(cx: &mut Ctx, lowered: &[(DefId, Vec<usize>)], leave: &FxHashSet<DefId>) {
    for (d, params) in lowered.iter().filter(|(d, _)| !leave.contains(d)) {
        let info = cx.fn_info_mut(*d);
        params
            .iter()
            .for_each(|&k| info.params[k].mode = PassMode::Borrow);
    }
}

impl<'m> Kept<'m> {
    /// Runs the inference in `cx`, whose bodies are as checked, over the whole program, and keeps its
    /// answers. `None` where a reload could not go by them. `types`: how many there were in the kept
    /// context.
    pub(crate) fn of(cx: &mut Ctx<'m>, types: usize) -> Option<Kept<'m>> {
        if cx.units_stage != crate::units::Stage::Both {
            return None;
        }
        let (before, reported) = (sizes(cx), cx.diags.len());
        let surroundings = surroundings(cx, types);
        let early = Functions {
            defs: cx.defs.clone(),
            info: cx.info.clone(),
        };
        let mut noted = Noted::default();
        super::infer::infer_noting(cx, Some(&mut noted));
        let [defs, types_now, consts] = sizes(cx);
        if [defs, types_now] != before[..2] || cx.diags.len() != reported {
            return None;
        }
        velt_common::give_up::point();
        let consts = cx.kept_consts.get(before[2]..consts)?.to_vec();
        let dispatch = Dispatch::new(cx);
        let mut kept = Kept {
            after: Functions {
                defs: cx.defs.clone(),
                info: cx.info.clone(),
            },
            kept_fns: cx.kept_fns.clone(),
            noted,
            values: values(cx),
            own: FxHashMap::default(),
            shared: Shared::default(),
            readers: FxHashMap::default(),
            reads: FxHashMap::default(),
            groups: dispatch.membership(),
            slots: dispatch.slots(),
            dispatch,
            sizes: before,
            consts,
            from: types,
            surroundings,
        };
        let fns: Vec<DefId> = (cx.unit_fns().into_iter())
            .filter(|d| cx.defs[d.0 as usize].is_some())
            .collect();
        put_back(cx, &kept.noted.lowered, &FxHashSet::default());
        kept.shared = shared_params(cx, &fns);
        for d in fns {
            if cx.kept_fns.parents.contains_key(&d) {
                continue;
            }
            velt_common::give_up::point();
            let of = family(cx, d);
            kept.note_reads(cx, d, &of);
            let after = swap(cx, &early, &of);
            visit(cx, &of, kept.kept_fns.on);
            kept.own.insert(d, answers(cx, &of, &kept.shared));
            for (m, (def, info)) in of.iter().zip(after) {
                (cx.defs[m.0 as usize], cx.info[m.0 as usize]) = (def, info);
            }
            cx.kept_fns.forced = kept.kept_fns.forced.clone();
        }
        // Over what the kept context shares: what the passes left as it was is there once.
        let after = &mut kept.after;
        (after.defs).share_changed(|now, was| content_of(now) == content_of(was));
        (after.info).share_changed(|now, was| content_of(now) == content_of(was));
        Some(kept)
    }

    /// Makes `cx` what the inference over the whole program made of it.
    pub(crate) fn finished(&self, cx: &mut Ctx<'m>) {
        cx.defs = self.after.defs.clone();
        cx.info = self.after.info.clone();
        cx.kept_fns = self.kept_fns.clone();
    }

    /// Function `d` as the inference left it.
    pub(crate) fn body(&self, d: DefId) -> &Option<Def> {
        &self.after.defs[d.0 as usize]
    }

    /// Has `cx` as many definitions and types as the kept check had: did the edit make none?
    pub(crate) fn as_many(&self, cx: &Ctx) -> bool {
        sizes(cx) == self.sizes
    }

    /// The functions outside every other with the code of the `edited` ones, as they are now and as
    /// they were.
    pub(crate) fn edited(&self, cx: &Ctx, edited: &[DefId]) -> FxHashSet<DefId> {
        let mut out = FxHashSet::default();
        for &d in edited {
            let i = d.0 as usize;
            match &cx.info[i] {
                DefInfo::Global(_) => {
                    out.extend(made_by(&cx.info[i]));
                    out.extend(made_by(&self.after.info[i]));
                    out.insert(d);
                }
                _ => {
                    out.insert(self.outer(d));
                }
            }
            out.extend(self.unmade(cx, d));
        }
        out
    }

    /// The closures of the function or variable `d` that no body makes: a wrapper around a callback that
    /// the check made for one type and then didn't need stays behind, with the places it has.
    fn unmade(&self, cx: &Ctx, d: DefId) -> Vec<DefId> {
        let within = match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => format!("{}::{{closure#", f.name),
            DefInfo::Global(g) => format!("{}::{{closure#", g.qual_name),
            _ => return vec![],
        };
        let first = cx.unit_base.min(cx.info.len() as u32);
        (first..cx.info.len() as u32)
            .map(DefId)
            .filter(|c| !self.kept_fns.parents.contains_key(c))
            .filter(|c| match &cx.info[c.0 as usize] {
                DefInfo::Fn(f) => f.name.starts_with(&within),
                _ => false,
            })
            .collect()
    }

    /// Is `d`, or what it is a closure of, among `of`?
    pub(crate) fn within(&self, d: DefId, of: &FxHashSet<DefId>) -> bool {
        of.contains(&self.outer(d))
    }

    /// Notes what `d`, with its closures `of`, reads.
    fn note_reads(&mut self, cx: &mut Ctx, d: DefId, of: &[DefId]) {
        let reads = outside(cx, of);
        for r in &reads {
            self.readers.entry(*r).or_default().push(d);
        }
        self.reads.insert(d, reads);
    }

    /// The function outside every other that `d` is in.
    fn outer(&self, mut d: DefId) -> DefId {
        while let Some(&p) = self.kept_fns.parents.get(&d) {
            d = p;
        }
        d
    }

    /// The inference for `cx`, whose bodies are as checked, and those of all but `edited` the kept
    /// check's: only `edited`, and what they change. The functions and closures asked again, with those the
    /// edit took away: all others are as in the kept check. `Err`, and `cx` as it was: over the whole
    /// program, and why.
    pub(crate) fn again(
        &self,
        cx: &mut Ctx<'m>,
        edited: &[DefId],
    ) -> Result<Vec<DefId>, &'static str> {
        if values(cx) != self.values {
            return Err("other functions used as values");
        }
        if surroundings(cx, self.from) != self.surroundings {
            return Err("other types or implementations");
        }
        let unsaid = &self.kept_fns.unsaid;
        if unsaid
            .iter()
            .any(|d| crate::body::lazy_std::is_live(cx, *d))
        {
            return Err("code of std runs that never did");
        }
        let early = Functions {
            defs: std::mem::replace(&mut cx.defs, self.after.defs.clone()),
            info: std::mem::replace(&mut cx.info, self.after.info.clone()),
        };
        let fns = std::mem::replace(&mut cx.kept_fns, self.kept_fns.clone());
        let reported = cx.diags.len();
        let (consts, made) = (cx.kept_consts.len(), cx.made.consts.len());
        // In the module state, as the kept check's records have them; none of the functions asked
        // again names one ([`Again::add`]), so those that keep them are as they were.
        cx.kept_consts.extend(&self.consts);
        cx.made.consts.extend(&self.consts);
        let mut after = self.sizes;
        after[2] += self.consts.len();
        let done = Again {
            kept: self,
            early: &early,
            shared: self.shared.clone(),
            families: FxHashMap::default(),
            todo: vec![],
            keepers: FxHashSet::default(),
            gone: FxHashSet::default(),
        }
        .run(cx, edited);
        let done = done.and_then(
            |asked| match sizes(cx) == after && cx.diags.len() == reported {
                true => Ok(asked),
                false => Err("something is reported, or a constant kept"),
            },
        );
        if done.is_err() {
            cx.diags.truncate(reported);
            cx.kept_consts.truncate(consts);
            cx.made.consts.truncate(made);
            (cx.defs, cx.info, cx.kept_fns) = (early.defs, early.info, fns);
        }
        done
    }
}

/// The closures made in the value of a module variable.
fn made_by(info: &DefInfo) -> Vec<DefId> {
    let mut out = vec![];
    if let DefInfo::Global(g) = info {
        if let Some(e) = &g.init {
            visit_ref::exprs_in(e, &mut |e: &Expr| {
                if let E::Closure(c) = e.kind {
                    out.push(c);
                }
            });
        }
    }
    out
}

/// The functions used as values.
fn values(cx: &Ctx) -> Vec<DefId> {
    let mut out: Vec<DefId> = cx.fn_values.iter().map(|(d, ..)| *d).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// What the bodies of `of` read the answers of, but for `of`.
fn outside(cx: &mut Ctx, of: &[DefId]) -> Vec<DefId> {
    let mut out: Vec<DefId> = of.iter().flat_map(|d| reads_of(cx, *d)).collect();
    out.sort_unstable();
    out.dedup();
    out.retain(|r| !of.contains(r));
    out
}

/// Gives `cx` the entries of `of` as `early` has them; those it had.
fn swap<'m>(
    cx: &mut Ctx<'m>,
    early: &Functions<'m>,
    of: &[DefId],
) -> Vec<(Option<Def>, DefInfo<'m>)> {
    (of.iter().map(|m| m.0 as usize))
        .map(|i| {
            (
                std::mem::replace(&mut cx.defs[i], early.defs[i].clone()),
                std::mem::replace(&mut cx.info[i], early.info[i].clone()),
            )
        })
        .collect()
}

/// [`Kept::again`] on its way.
struct Again<'a, 'm> {
    kept: &'a Kept<'m>,
    early: &'a Functions<'m>,
    /// Of the functions as they are now.
    shared: Shared,
    /// The functions visited or to be: each with its closures and what they read outside.
    families: FxHashMap<DefId, (Vec<DefId>, Vec<DefId>)>,
    /// Those to be.
    todo: Vec<DefId>,
    /// Those that keep a borrowed function value.
    keepers: FxHashSet<DefId>,
    /// Closures the edits took away.
    gone: FxHashSet<DefId>,
}

impl<'m> Again<'_, 'm> {
    fn run(mut self, cx: &mut Ctx<'m>, edited: &[DefId]) -> Result<Vec<DefId>, &'static str> {
        put_back(cx, &self.kept.noted.lowered, &FxHashSet::default());
        for &d in edited {
            for d in self.roots(cx, d)? {
                self.add(cx, d)?;
            }
        }
        while let Some(at) = self.next()? {
            let d = self.todo.swap_remove(at);
            self.one(cx, d)?;
        }
        self.end(cx)
    }

    /// The functions outside every other that hold the code of `d`: itself, or the closures of a
    /// module variable's value.
    fn roots(&self, cx: &mut Ctx<'m>, d: DefId) -> Result<Vec<DefId>, &'static str> {
        let i = d.0 as usize;
        if self.kept.consts.contains(&d) {
            return Err("a constant the inference keeps");
        }
        if let DefInfo::Global(_) = &self.early.info[i] {
            let mut out = made_by(&cx.info[i]);
            out.extend(made_by(&self.early.info[i]));
            let held = global_closure(cx, d);
            // The variable itself is the edited one.
            cx.info[i] = self.early.info[i].clone();
            cx.defs[i] = self.early.defs[i].clone();
            // What calls it reads another function now.
            if global_closure(cx, d) != held {
                return Err("a constant holds another function");
            }
            out.extend(self.kept.unmade(cx, d));
            out.sort_unstable();
            out.dedup();
            return Ok(out);
        }
        let mut out = vec![self.kept.outer(d)];
        out.extend(self.kept.unmade(cx, d));
        Ok(out)
    }

    /// `d` is to be visited.
    fn add(&mut self, cx: &mut Ctx<'m>, d: DefId) -> Result<(), &'static str> {
        let Entry::Vacant(at) = self.families.entry(d) else {
            return Ok(());
        };
        // Its closures as they were: one the edit took away is as the check left it.
        let was = family(cx, d);
        let mut keeps = names_one(cx, &was, &self.kept.consts);
        swap(cx, self.early, &was);
        let mut of = family(cx, d);
        let new: Vec<DefId> = of.iter().copied().filter(|m| !was.contains(m)).collect();
        swap(cx, self.early, &new);
        keeps |= names_one(cx, &of, &self.kept.consts);
        if keeps {
            return Err("a function that names a constant the inference keeps");
        }
        of.retain(|m| matches!(&self.early.defs[m.0 as usize], Some(Def::Fn(_))));
        // A closure that is no longer made is nobody's.
        for gone in was.iter().filter(|m| !of.contains(m)) {
            // As many definitions, but its number may be another's now, which nobody would visit.
            let i = gone.0 as usize;
            let (now, then) = (&self.early.info[i], &self.kept.after.info[i]);
            if crate::kept_rules::named(now) != crate::kept_rules::named(then) {
                return Err("another definition in the place of a closure");
            }
            cx.kept_fns.parents.remove(gone);
            cx.kept_fns.closure_free.remove(gone);
            cx.kept_fns.forced.retain(|(d, _)| d != gone);
            self.gone.insert(*gone);
        }
        let reads = outside(cx, &of);
        at.insert((of, reads));
        self.todo.push(d);
        match self.families.len() > MOST {
            true => Err("the edit reaches too many functions"),
            false => Ok(()),
        }
    }

    /// One of [`Self::todo`] that reads the answers of no other of them, however far.
    fn next(&self) -> Result<Option<usize>, &'static str> {
        if self.todo.is_empty() {
            return Ok(None);
        }
        for (at, d) in self.todo.iter().enumerate() {
            let (itself, other) = self.reaches(*d);
            if itself {
                return Err("a circle of calls");
            }
            if !other {
                return Ok(Some(at));
            }
        }
        Err("a circle of calls")
    }

    /// Does `d` read its own answers through another function, and those of one of
    /// [`Self::todo`]?
    fn reaches(&self, d: DefId) -> (bool, bool) {
        let mut seen = FxHashSet::default();
        let mut work = vec![d];
        let mut other = false;
        while let Some(f) = work.pop() {
            let reads = match self.families.get(&f) {
                Some((_, reads)) => reads,
                None => match self.kept.reads.get(&f) {
                    Some(reads) => reads,
                    None => continue,
                },
            };
            for r in reads {
                let groups = self.kept.slots.get(r).into_iter().flatten();
                let through = groups.flat_map(|&g| self.kept.dispatch.members(g));
                for to in std::iter::once(r).chain(through) {
                    let to = self.kept.outer(*to);
                    if to == d {
                        return (true, other);
                    }
                    if seen.insert(to) {
                        other |= self.todo.contains(&to);
                        work.push(to);
                    }
                }
            }
        }
        (false, other)
    }

    /// Visits `d`, which reads finished answers alone.
    fn one(&mut self, cx: &mut Ctx<'m>, d: DefId) -> Result<(), &'static str> {
        let (of, _) = &self.families[&d];
        if visit(cx, of, self.kept.kept_fns.on) {
            self.keepers.insert(d);
        }
        let grouped = |m: &DefId| self.kept.groups.get(m).map_or(&[][..], |g| g);
        share_again(cx, of, &mut self.shared);
        if self.kept.own.get(&d) == Some(&answers(cx, of, &self.shared)) {
            // What the others of its group raised it to before.
            let mut raised = false;
            for m in of {
                if !grouped(m).iter().any(|g| self.kept.dispatch.raises(*g)) {
                    continue;
                }
                let modes = self.modes(*m);
                if modes_of(cx, *m) != modes {
                    cx.raise_modes(*m, modes);
                    raised = true;
                }
            }
            if raised {
                settle(cx, of, &Dispatch::none(), None);
            }
            return Ok(());
        }
        if of.iter().any(|m| !grouped(m).is_empty()) {
            return Err("a method others share a slot with");
        }
        let readers = |m: &DefId| self.kept.readers.get(m).into_iter().flatten();
        let mut more: Vec<DefId> = of.iter().flat_map(readers).copied().collect();
        more.sort_unstable();
        more.dedup();
        more.into_iter().try_for_each(|r| self.add(cx, r))
    }

    /// The modes function `m` had when all were settled.
    fn modes(&self, m: DefId) -> Vec<PassMode> {
        let DefInfo::Fn(info) = &self.kept.after.info[m.0 as usize] else {
            return vec![];
        };
        let lowered = self.kept.noted.lowered.iter().find(|(d, _)| *d == m);
        let params = info.params.iter().enumerate().map(|(k, p)| {
            match lowered.is_some_and(|(_, l)| l.contains(&k)) {
                true => PassMode::BorrowMut,
                false => p.mode,
            }
        });
        info.this.iter().map(|t| t.mode).chain(params).collect()
    }

    /// Every mode is settled.
    fn end(self, cx: &mut Ctx<'m>) -> Result<Vec<DefId>, &'static str> {
        let mut visited: Vec<DefId> = (self.families.values())
            .flat_map(|(of, _)| of)
            .copied()
            .collect();
        visited.sort_unstable();
        let set: FxHashSet<DefId> = visited.iter().copied().collect();
        let noted = &self.kept.noted;
        let others = |d: &DefId| !set.contains(d) && !self.gone.contains(d);
        let keep = noted.keepers.iter().any(others) || !self.keepers.is_empty();
        if (noted.waits || keep) != self.kept.kept_fns.on {
            return Err("the program keeps function values, or no longer does");
        }
        lower(cx, &noted.lowered, &set);
        for d in &self.kept.values {
            if set.contains(d) {
                super::finish::demote(cx, *d);
            }
        }
        visited.iter().for_each(|&d| finish_body(cx, d));
        visited.extend(self.gone.iter().filter(|d| !set.contains(d)));
        // A function the edit took out of the program is none that a pass over all would note.
        for d in &visited {
            if cx.rec.orphans.contains(d) {
                cx.kept_fns.closure_free.remove(d);
            }
        }
        Ok(visited)
    }
}
