//! An edit that stays within its functions (`crate::kept`): it says nothing of the program that the kept check
//! didn't say ([`says`]), so what the passes over the whole program found stands, and only the edited
//! functions go through them.
//!
//! The kept check's own context after all its passes is kept too ([`Ended`]), made with its answers between saves. A save
//! takes a copy, puts its functions in as they were checked ([`Within::put`]), and runs for them the passes
//! that write a body: what a closure borrows, the modes, the passes over one body, and the exclusive access
//! ([`alone`]). All others read what a body says, or report. The rest is the kept check's as it is: the types,
//! the tables, and every other function as finished.
//!
//! **Why that is the whole.** First the same passes run for the kept check's bodies of these functions, and
//! must give what the kept context has: what else a pass writes into one of them shows there, and the whole
//! way is taken. So it is where the modes of a function others call are others now, where a function is a task or takes a lock, and wherever
//! [`says`] meets something it has no number for.
//!
//! Places are the edited text's. The tables that go by place get those of the edited bodies
//! ([`Within::places`]).

mod calm;
mod plain;
mod says;

use std::cell::Cell;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::defs::ThrowSrc;
use crate::hir::{Def, DefId};
use crate::kept_literals::{bodies, said_in, std_passes, Body, GpuCode};
use crate::kept_rules::Rules;
use crate::throws::own_clauses::shown_srcs;
use crate::units::codec::content_of;

/// The kept check at the end of its passes: all but the program made of it.
pub(crate) struct Ended {
    cx: Ctx<'static>,
    entry: Option<DefId>,
    generated: crate::generated::bind::Bound,
    /// What the bodies say, as they are checked.
    said: InAll,
    /// How many definitions and types the context has that the bodies are checked in.
    had: [usize; 2],
}

impl Ended {
    /// Makes what it has of its own anew, on the thread that keeps it. The passes left it here and there
    /// between all they made and dropped, and held those pages: some 20 MB of a large program.
    pub(crate) fn settle(&mut self) {
        let defs = self.cx.defs.written_out();
        self.cx = self.cx.clone();
        self.cx.defs = defs;
        self.said.common = self.said.common.clone();
        self.said.calm = self.said.calm.clone();
    }

    pub(crate) fn copy(&self) -> Ctx<'static> {
        self.cx.clone()
    }
}

impl Finished {
    /// The program, with its diagnostics.
    pub(crate) fn built(
        self,
        opts: crate::CheckOptions,
    ) -> Result<(crate::hir::Program, velt_common::Diagnostics), String> {
        if opts.require_main && self.entry.is_none() {
            return Err("no `main`".into());
        }
        let before = self.cx.diags.len();
        let (program, diags) = crate::timings::pass("kept: program built", || {
            crate::program::build_checked(self.cx, self.entry, self.generated, false)
        });
        crate::timings::finish();
        match diags.len() > before {
            true => Err("it reports something".into()),
            false => Ok((program, diags)),
        }
    }
}

thread_local! {
    static LEFT: Cell<Option<&'static str>> = const { Cell::new(Some(NONE_KEPT)) };
}

const NONE_KEPT: &str = "no end is kept";

/// Notes why this thread's last reload asked the passes over the whole program; `None`: it didn't.
pub(crate) fn left(why: Option<&'static str>) {
    LEFT.set(why);
}

/// That, once.
pub(crate) fn take_left() -> Option<&'static str> {
    LEFT.replace(Some(NONE_KEPT))
}

/// A finished program and where it starts, before it is built.
pub(crate) struct Finished {
    pub cx: Ctx<'static>,
    pub entry: Option<DefId>,
    pub generated: crate::generated::bind::Bound,
}

/// What the bodies of a kept check say, before the passes.
pub(crate) struct InAll {
    /// How many say each thing that is said in common.
    common: FxHashMap<u64, u32>,
    calm: FxHashSet<DefId>,
    tables: Vec<(&'static str, u64)>,
}

/// What `kept`, whose bodies are as checked, says.
pub(crate) fn in_all(kept: &Ctx) -> InAll {
    let mut out: FxHashMap<u64, u32> = FxHashMap::default();
    for i in 0..kept.defs.len() {
        velt_common::give_up::point();
        let d = DefId(i as u32);
        if !crate::body::lazy_std::walks(kept, d) {
            continue;
        }
        let Some(Def::Fn(f)) = &kept.defs[i] else {
            continue;
        };
        for c in says::in_common(kept, f) {
            *out.entry(c).or_default() += 1;
        }
    }
    InAll {
        common: out,
        calm: calm::calm(kept),
        tables: tables(kept),
    }
}

/// Keeps `cx`, a copy of a kept context that went through the passes, as it ends. `None`: something is reported, or
/// another round would follow. `said`, `before` and `had`: [`in_all`] of it before
/// them, and how many diagnostics, definitions and types there were.
pub(crate) fn keep(
    mut cx: Ctx<'static>,
    said: InAll,
    before: usize,
    assumed: &crate::body::lazy_std::Assumed,
    had: [usize; 2],
) -> Option<Ended> {
    let opts = crate::CheckOptions {
        require_main: false,
        ..Default::default()
    };
    cx.rules = Default::default();
    let mut assumed = assumed.clone();
    let (entry, generated) = crate::kept_again::ended(&mut cx, opts, before, &mut assumed).ok()?;
    // Each save takes a copy: what the passes wrote is there once.
    (cx.defs).share_changed(|now, was| content_of(now) == content_of(was));
    (cx.info).share_changed(|now, was| content_of(now) == content_of(was));
    Some(Ended {
        cx,
        entry,
        generated,
        said,
        had,
    })
}

/// The program of the edit of `ids`, checked again in `cx`, a copy of `kept`; `Err`: the passes are asked, and why.
/// `were`, `are`: where the edited code was, and where it is. `copy`: gives a copy of the end.
pub(crate) fn of(
    (kept, cx): (&Ctx<'static>, &Ctx<'static>),
    (rules, gpu): (&Rules<'static>, &GpuCode),
    ids: &[DefId],
    (were, are): (&[Span], &[Span]),
    copy: impl FnOnce(&Ended) -> Ctx<'static>,
) -> Result<Finished, &'static str> {
    if std::env::var_os("VELT_KEPT_WITHIN").is_some_and(|v| v == "off") {
        return Err("it is off");
    }
    let ended = rules.ended().ok_or(NONE_KEPT)?;
    use crate::timings::pass;
    let within = pass("kept: what is said of it", || {
        Within::of((kept, cx), (ended, gpu), ids, (were, are))
    })?;
    let mut out = pass("kept: the end copied", || copy(ended));
    pass("kept: within its functions", || {
        within.again(&mut out, rules)?;
        pass("within: places", || within.places(&mut out))
    })?;
    Ok(Finished {
        cx: out,
        entry: ended.entry,
        generated: ended.generated.clone(),
    })
}

/// What `Ctx::objects` holds, but for what only an error asks for (`body/asked_guards.rs`).
fn objects(cx: &Ctx) -> Vec<u64> {
    let crate::anon::ObjectState {
        frozen,
        frozen_defs,
        freezable,
        frozen_keys,
        frozen_found,
        never_made,
        static_tables,
        is_frozen_types,
        partial_types,
        null_proto_records,
        record_accessors,
        ctor_reads,
        record_fills,
        brands,
        hidden,
        layouts,
        class_values,
        expansive_cut,
        endless,
        kept_literals: _,
    } = &cx.objects;
    vec![
        content_of(frozen),
        content_of(frozen_defs),
        content_of(freezable),
        content_of(frozen_keys),
        content_of(frozen_found),
        content_of(never_made),
        content_of(static_tables),
        content_of(is_frozen_types),
        content_of(partial_types),
        content_of(null_proto_records),
        content_of(record_accessors),
        content_of(ctor_reads),
        content_of(record_fills),
        content_of(brands),
        content_of(hidden),
        content_of(layouts),
        content_of(class_values),
        content_of(expansive_cut),
        content_of(endless),
    ]
}

/// The tables that such an edit may leave others, and why nobody goes by that: what they have of a place is given
/// to the end of the passes ([`Within::places`]), or compared (the orders of keys); they say twice what is said once (which
/// fields are written, which types are looked at: `says.rs` has each in common); or they only remember (what
/// was walked of std, the numbers of closures).
const NOTED: [&str; 12] = [
    "def_spans",
    "fn_shapes",
    "fn_sites",
    "key_orders",
    "lazy",
    "literal_orders",
    "object_copies",
    "object_impls",
    "scopes",
    "super_calls",
    "tested_reads",
    "throwing_ops",
];

/// A number for what each table of `cx` holds, but for those of [`NOTED`] and the places of what no clause has to
/// name ([`shown_throws`]).
fn tables(cx: &Ctx) -> Vec<(&'static str, u64)> {
    let mut all = crate::units::codec::contents_of(cx, |name| {
        name != "hidden_throws" && !NOTED.contains(&name)
    });
    for (name, content) in &mut all {
        match *name {
            "objects" => *content = content_of(&objects(cx)),
            "union_views" => *content = content_of(&cx.union_views.contents()),
            // (Where each is used is a place.)
            "fn_values" => {
                let of = cx.fn_values.iter().map(|(d, targs, _)| (*d, targs.clone()));
                *content = content_of(&of.collect::<Vec<_>>());
            }
            _ => {}
        }
    }
    all
}

/// What others see that the functions `all` throw (`throws::own_clauses`), each once, whatever the place: those of
/// the edited code are `at`; and the places elsewhere of what no clause has to name. `throws`: does this function?
fn shown_throws(
    cx: &Ctx,
    all: &[DefId],
    at: &[Span],
    throws: impl Fn(DefId) -> bool,
) -> (Vec<Vec<u64>>, Vec<Span>) {
    let shown = |d: &DefId| {
        let srcs = (cx.try_fn(*d)).map_or_else(Vec::new, |_| shown_srcs(cx, *d));
        let some = |s: &&ThrowSrc| !matches!(s, ThrowSrc::Call(d, ..) if !throws(*d));
        let mut out: Vec<u64> = (srcs.iter().filter(some))
            .map(|s| s.used_at(Span::DUMMY, |t| t))
            .map(|s| match s {
                ThrowSrc::Indirect(t, Some(site), to) if inside(at, &site) => {
                    ThrowSrc::Indirect(t, Some(Span::DUMMY), to)
                }
                s => s,
            })
            .map(|s| content_of(&s))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    };
    let elsewhere = cx.hidden_throws.iter().filter(|s| !inside(at, s));
    let mut elsewhere: Vec<Span> = elsewhere.copied().collect();
    elsewhere.sort_unstable_by_key(|s| (s.file.0, s.lo, s.hi));
    (all.iter().map(shown).collect(), elsewhere)
}

/// An edit that says nothing new.
struct Within<'a> {
    kept: &'a Ctx<'static>,
    now: &'a Ctx<'static>,
    ids: &'a [DefId],
    /// The edited functions and values, with the closures in them.
    all: Vec<DefId>,
    were: &'a [Span],
    are: &'a [Span],
}

/// Is the body the same, but for places? (Not by the numbers of its maker's variables that a closure captured.)
fn same_text(a: &Body, b: &Body) -> bool {
    let text = |b: &Body| {
        let mut b = b.clone();
        if let Body::Fn(f) = &mut b {
            f.captures.iter_mut().for_each(|c| c.outer = c.inner);
            for l in &mut f.body.locals {
                if let Some((head, _, tail)) = crate::kept_literals::hidden_place(&l.name) {
                    l.name = format!("{head}{tail}");
                }
            }
        }
        crate::kept_shape::cut_spans(&format!("{b:?}")).map(|(text, _)| text)
    };
    text(a).is_some_and(|a| Some(a) == text(b))
}

/// Is `s` in one of `at`?
fn inside(at: &[Span], s: &Span) -> bool {
    (at.iter()).any(|p| p.file == s.file && p.lo <= s.lo && s.hi <= p.hi)
}

fn sorted(of: &crate::kept_literals::Bodies) -> Vec<DefId> {
    let mut out: Vec<DefId> = of.keys().copied().collect();
    out.sort_unstable();
    out
}

/// The closures of the functions `ids` that no body makes: a wrapper around a callback that the check made for
/// one type and then didn't need stays, and the passes go over it as over any other.
fn left_behind(cx: &Ctx, ids: &[DefId]) -> Vec<DefId> {
    let name = |d: &DefId| match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => Some(format!("{}::{{closure#", f.name)),
        DefInfo::Global(g) => Some(format!("{}::{{closure#", g.qual_name)),
        _ => None,
    };
    let of: Vec<String> = ids.iter().filter_map(name).collect();
    let one = |d: &DefId| match (&cx.defs[d.0 as usize], &cx.info[d.0 as usize]) {
        (Some(Def::Fn(_)), DefInfo::Fn(f)) => {
            !cx.rec.orphans.contains(d) && of.iter().any(|name| f.name.starts_with(name))
        }
        _ => false,
    };
    (0..cx.defs.len() as u32).map(DefId).filter(one).collect()
}

impl<'a> Within<'a> {
    fn of(
        (kept, now): (&'a Ctx<'static>, &'a Ctx<'static>),
        (ended, gpu): (&Ended, &GpuCode),
        ids: &'a [DefId],
        (were, are): (&'a [Span], &'a [Span]),
    ) -> Result<Within<'a>, &'static str> {
        if [now.defs.len(), now.ty.table.len()] != ended.had {
            return Err("more definitions or types");
        }
        if ids.is_empty() || now.aliases.len() != kept.aliases.len() {
            return Err("a name more, or less");
        }
        if now.diags.len() != kept.diags.len() || said_in(&ended.cx.diags, were) {
            return Err("something is reported of the edited code");
        }
        let none = "an edited function has no body";
        let of = |cx: &Ctx| bodies(cx, ids.iter().copied().chain(left_behind(cx, ids)));
        let (old, new) = (of(kept).ok_or(none)?, of(now).ok_or(none)?);
        let all = sorted(&new);
        if all != sorted(&old) {
            return Err("other closures");
        }
        let throws = |d: DefId| {
            let info = ended.cx.try_fn(d);
            info.is_none_or(|f| f.throws.is_some_and(|t| t != ended.cx.ty.never))
        };
        // `gpuCode`'s text is made of bodies, whatever they say.
        let spans = |d: &DefId| match &old[d] {
            Body::Fn(f) => f.span,
            Body::Init(e) => e.span,
        };
        if all.iter().any(|d| gpu.has(*d, spans(d))) {
            return Err("it is code of the graphics card");
        }
        let calm = |d: DefId| ended.said.calm.contains(&d) && !all.contains(&d);
        let mut more: FxHashMap<u64, i64> = FxHashMap::default();
        for d in &all {
            if same_text(&old[d], &new[d]) {
                continue;
            }
            if let (Body::Fn(was), Body::Fn(is)) = (&old[d], &new[d]) {
                // Where a field gets a value, and which, is asked beside what a task is handed.
                let edited = new.iter().filter_map(|(d, b)| match b {
                    Body::Fn(f) => Some((*d, f)),
                    Body::Init(_) => None,
                });
                let ctor = (now.try_fn(*d)).is_some_and(|f| f.kind == crate::defs::FnKind::Ctor);
                if ctor || crate::ownership::literals_tell(now, *d, (was, is), edited) {
                    return Err("what it gives a field");
                }
            }
            if std_passes(kept, &old[d]) != std_passes(now, &new[d]) {
                return Err("a call of std's that fails, or no longer does");
            }
            let of = |b: &'_ Body, cx: &Ctx| match b {
                Body::Fn(f) => says::of(cx, says::Of::Fn(f), (&throws, &calm)),
                Body::Init(e) => says::of(cx, says::Of::Init(e), (&throws, &calm)),
            };
            let (was, is) = (of(&old[d], kept)?, of(&new[d], now)?);
            if was.own != is.own {
                crate::timings::say(|| {
                    let less = was.own.iter().filter(|x| !is.own.contains(x));
                    let more = is.own.iter().filter(|x| !was.own.contains(x));
                    format!(
                        "not within {d:?}: {:x?}, now {:x?}",
                        less.collect::<Vec<_>>(),
                        more.collect::<Vec<_>>()
                    )
                });
                return Err("what it makes, calls, gives on or writes");
            }
            was.common
                .iter()
                .for_each(|c| *more.entry(*c).or_default() -= 1);
            is.common
                .iter()
                .for_each(|c| *more.entry(*c).or_default() += 1);
        }
        let news = more.iter().any(|(c, more)| {
            let was = ended.said.common.get(c).map_or(0, |n| i64::from(*n));
            (was <= 0) != (was + more <= 0)
        });
        if news {
            return Err("what it reads or calls for the first time, or no longer");
        }
        // The order of an object's keys no body says.
        let orders = |cx: &Ctx, at: &[Span]| -> Vec<Vec<u32>> {
            let mut out: Vec<_> = (cx.literal_orders.iter())
                .filter(|(s, _)| inside(at, s))
                .cloned()
                .collect();
            out.sort_unstable_by_key(crate::kept_orders::place_and_order);
            out.into_iter().map(|(_, order)| order).collect()
        };
        if orders(kept, were) != orders(now, are)
            || crate::kept_orders::Orders::of(kept).types
                != crate::kept_orders::Orders::of(now).types
        {
            return Err("the order a literal writes its keys in");
        }
        // One made for all uses of its kind (an adapter) has the place of the first.
        let elsewhere = |i: &usize| all.binary_search(&DefId(*i as u32)).is_err();
        if (0..ended.cx.def_spans.len())
            .filter(|i| inside(were, &ended.cx.def_spans[*i]))
            .any(|i| elsewhere(&i))
        {
            return Err("something made for others has its place");
        }
        if shown_throws(kept, &all, were, throws) != shown_throws(now, &all, are, throws) {
            return Err("what it throws");
        }
        // What no list has, whatever it is: nobody has shown yet that it may be another.
        let others = ended.said.tables.iter().zip(tables(now));
        let mut others = others
            .filter(|(was, is)| **was != *is)
            .map(|(was, _)| was.0);
        if let Some(name) = others.next() {
            crate::timings::say(|| format!("others too: {:?}", others.collect::<Vec<_>>()));
            return Err(name);
        }
        Ok(Within {
            kept,
            now,
            ids,
            all,
            were,
            are,
        })
    }

    /// Puts the functions into `out` as `from` checked them, with what the passes before the modes say of them.
    fn put(&self, out: &mut Ctx<'static>, from: &Ctx<'static>, finished: &[Finish]) {
        for (d, (def, info)) in self.all.iter().zip(finished) {
            let i = d.0 as usize;
            out.defs[i] = from.defs[i].clone();
            out.info[i] = from.info[i].clone();
            if let (Some(Def::Fn(now)), Some(Def::Fn(was))) = (&mut out.defs[i], def) {
                now.shares_captures = was.shares_captures;
            }
            if let (DefInfo::Fn(now), DefInfo::Fn(was)) = (&mut out.info[i], info) {
                now.throws = was.throws;
            }
        }
    }

    /// Runs the passes that write a body for these functions in `out`, the end of the kept check.
    fn again(&self, out: &mut Ctx<'static>, rules: &Rules<'static>) -> Result<(), &'static str> {
        let finished: Vec<Finish> = (self.all.iter())
            .map(|d| {
                (
                    out.defs[d.0 as usize].clone(),
                    out.info[d.0 as usize].clone(),
                )
            })
            .collect();
        self.put(out, self.kept, &finished);
        let were = alone(out, rules, self.ids, &self.all)?;
        for (d, (def, info)) in self.all.iter().zip(&finished) {
            let i = d.0 as usize;
            if content_of(&out.defs[i]) != content_of(def)
                || content_of(&out.info[i]) != content_of(info)
            {
                if std::env::var_os("VELT_WITHIN_DUMP").is_some() {
                    eprintln!("NOW {:#?}\nWAS {:#?}", out.defs[i], def);
                }
                return Err("another pass writes into it");
            }
        }
        const CROSSES: &str = "a closure that crosses changes an object it captured";
        let changes = crate::ownership::closure_changes_of(out, &self.all).ok_or(CROSSES)?;
        if changes
            .iter()
            .any(|(d, now)| out.closure_changes.get(d) != Some(now))
        {
            return Err("what a closure changes of what it captured");
        }
        self.put(out, self.now, &finished);
        match alone(out, rules, self.ids, &self.all)? == were {
            true => {}
            false => return Err("what others read of it"),
        }
        let changes = crate::ownership::closure_changes_of(out, &self.all).ok_or(CROSSES)?;
        out.closure_changes.extend(changes);
        Ok(())
    }

    /// Gives the tables that go by place what the edited bodies' check noted.
    fn places(&self, out: &mut Ctx<'static>) -> Result<(), &'static str> {
        let (kept, now) = (self.kept, self.now);
        macro_rules! sets {
            ($($table:ident)*) => {$(
                let was = |s: &&Span| inside(self.were, s);
                if out.$table.iter().filter(was).count() != kept.$table.iter().filter(was).count() {
                    return Err(concat!("a pass notes a place in it: ", stringify!($table)));
                }
                out.$table.retain(|s| !inside(self.were, s));
                out.$table.extend(now.$table.iter().filter(|s| inside(self.are, s)).copied());
            )*};
        }
        sets! { throwing_ops tested_reads super_calls }
        let was = |s: &Span| inside(self.were, s);
        if (out.fn_shapes.keys()).any(|s| was(s) && !kept.fn_shapes.contains_key(s)) {
            return Err("a pass notes a place in it: fn_shapes");
        }
        out.fn_shapes.retain(|s, _| !inside(self.were, s));
        let shapes = (now.fn_shapes.iter()).filter(|(s, _)| inside(self.are, s));
        out.fn_shapes.extend(shapes.map(|(s, x)| (*s, x.clone())));
        out.literal_orders.retain(|(s, _)| !inside(self.were, s));
        let orders = (now.literal_orders.iter()).filter(|(s, _)| inside(self.are, s));
        out.literal_orders.extend(orders.cloned());
        let is = |s: &Span| inside(self.are, s);
        if (out.arrow_defaults.iter()).any(|(s, ..)| was(s))
            || (now.arrow_defaults.iter()).any(|(s, ..)| is(s))
        {
            return Err("a default that is a function's");
        }
        let views = &out.object_impls.views;
        if (views.casts.iter()).any(was) || (now.object_impls.views.casts.iter()).any(is) {
            return Err("a view of an object");
        }
        // (A pass may have loaded one more.)
        for (m, (was, is)) in kept.modules.iter().zip(&now.modules).enumerate() {
            if !std::ptr::eq(*was, *is) {
                out.modules[m] = is;
            }
        }
        for d in &self.all {
            out.def_spans[d.0 as usize] = now.def_spans[d.0 as usize];
        }
        Ok(())
    }
}

type Finish = (Option<Def>, DefInfo<'static>);

/// Runs for the functions `all`, edited ones (`ids`) and their closures, which are as checked in `cx`, what
/// the passes write into a body. What others can read of each then.
fn alone(
    cx: &mut Ctx<'static>,
    rules: &Rules<'static>,
    ids: &[DefId],
    all: &[DefId],
) -> Result<Vec<(DefId, u64)>, &'static str> {
    let sizes = |cx: &Ctx| {
        let (made, kept) = (cx.made.consts.len(), cx.kept_consts.len());
        [cx.diags.len(), cx.defs.len(), cx.ty.table.len(), made, kept]
    };
    let before = sizes(cx);
    let only: Rc<FxHashSet<DefId>> = Rc::new(all.iter().copied().collect());
    cx.for_reload.only = Some(only);
    use crate::timings::pass;
    pass("within: before the modes", || {
        crate::undefined_tests::strip_unless_needed(cx);
        crate::ownership::demote_local_closures(cx);
    });
    cx.for_reload.only = None;
    let read = pass("within: modes", || rules.modes_alone(cx, ids))?;
    let only: Rc<FxHashSet<DefId>> = Rc::new(all.iter().copied().collect());
    cx.for_reload.only = Some(only);
    crate::analysis::one_body_passes(cx);
    let done = pass("within: exclusive", || rules.exclusive_alone(cx, all));
    cx.for_reload.only = None;
    done?;
    match sizes(cx) == before {
        true => Ok(read),
        false => Err("something is reported, or made"),
    }
}
