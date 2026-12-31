//! The views a program may make ([`Ctx::accepted_views`]), left out of a kept check's reload (`crate::kept`) where
//! the program says of views what it said in the kept check.
//!
//! The look for them goes by types: which the program converts to `any` and from one, which fields it writes. An
//! edit that writes a field another function writes too says nothing new. So the kept check's answer is kept with
//! what it went by: what the functions say ([`super::says`]), as a set, the tables of views ([`tables`]), and the
//! types, by their numbers. The calls and types of the program, its implementations and what its functions
//! throw are compared before (`crate::kept_calls`).
//!
//! Three looks go by more, as they follow a value from function to function, and are taken again in every
//! reload: the conversions without a cast that are only read ([`Ctx::leave_read_only`]), the casts of records
//! and of generic code, and which casts are of an object nothing else sees (`Ctx::casts_unseen`). What they
//! find is compared, but for where.
//!
//! A debug compiler, or one with `VELT_RELOAD_CHECK` set, looks for the views of the whole program beside it and
//! compares the two.

use std::cell::RefCell;
use std::ops::Range;

use velt_common::Span;

use super::says::{All, Asked as Says};
use super::Accepted;
use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::kept_rules::{checks, Asked, Rules};
use crate::object_view_demand::Views;
use crate::record_cast_views::UnseenCasts;
use crate::units::codec::{content_of, Codec};

thread_local! {
    /// Why this thread's last check looked for the views of the whole program; `None`: it didn't.
    static LEFT: RefCell<Option<&'static str>> = const { RefCell::new(Some(NONE_KEPT)) };
}

pub(crate) const NONE_KEPT: &str = "no answer is kept";

/// Why this thread's last check looked for the views of the whole program, once: `None`, it didn't.
pub(crate) fn left() -> Option<&'static str> {
    LEFT.replace(Some(NONE_KEPT))
}

/// What the look goes by that is taken again in every reload, and what is asked for that.
#[derive(Default)]
pub(super) struct Noted {
    /// The pairs of the casts of records and of generic code.
    casts: Vec<(TyId, TyId)>,
    /// The types whose casts were asked whether something else sees their objects: whether one is seen, and
    /// whether none is of an object nothing sees.
    seen: Vec<(TyId, bool, bool)>,
    /// The program's writes, where a type was asked about.
    writes: Vec<(Option<TyId>, String)>,
    /// Those of these types whose casts of an object nothing sees stay copies.
    copies: Vec<TyId>,
}

impl Noted {
    pub(super) fn casts(&mut self, casts: &[(TyId, TyId)]) {
        self.casts = in_order(casts);
    }

    pub(super) fn unseen(
        &mut self,
        casts: &UnseenCasts,
        writes: impl FnOnce() -> Vec<(Option<TyId>, String)>,
        copies: Vec<TyId>,
    ) {
        self.seen = casts.asked();
        if !self.seen.is_empty() {
            self.writes = writes();
        }
        self.copies = copies;
    }
}

/// The kept check's answer, and what it went by.
pub(crate) struct Kept {
    tables: Tables,
    /// How many types there were when the check looked, and a number for those the passes before had made.
    types: (usize, u64),
    /// The types it made then, on its way.
    made: Vec<TyKind>,
    said: All,
    /// The types cast to that hold one with an array's fields.
    lists: Vec<TyId>,
    noted: Noted,
    accepted: Accepted,
    /// What it wrote.
    stopped: bool,
    tested: Vec<(TyId, TyId, String)>,
    unkept: Vec<(TyId, TyId)>,
    unfit: Vec<String>,
    walked: Vec<(TyId, TyId, (String, u32))>,
    newly: Vec<(Option<TyId>, TyId)>,
}

/// Is the look for views to be made at all ([`Ctx::views_changed`])?
fn asked(cx: &Ctx) -> bool {
    let views = &cx.object_impls.views;
    cx.copies_checked && !views.refused && (views.expected || views.asked())
}

/// Looks for the views of `cx`, the kept check's after its passes, and keeps what is found.
///
/// `from`: how many types the kept context has.
pub(crate) fn keep(cx: &mut Ctx, from: usize) -> Result<Kept, &'static str> {
    if !asked(cx) || crate::error_count(cx) > 0 {
        return Err(NONE_KEPT);
    }
    // The passes after the look make types too, which a reload that comes to it doesn't have.
    let (before, after) = cx
        .for_reload
        .types_at_look
        .ok_or("no answer is kept: the check made no look")?;
    cx.with_types_kept(|cx| cx.start_views());
    let (tables, types) = (tables(cx), types(cx, from..before));
    let at = cx.ty.table.len();
    let targets = cx.object_impls.views.targets.clone();
    let lists = cx.with_lists(&targets);
    let mut said = All::default();
    let says = Says::of(cx, &lists);
    for d in (0..cx.defs.len() as u32).map(DefId) {
        velt_common::give_up::point();
        if !std_def(cx, d) {
            said.add(d, says.said(cx, d));
        }
    }
    if cx.ty.table.len() != at {
        return Err("no answer is kept: what is noted for it makes a type");
    }
    let mut noted = Noted::default();
    let accepted = cx.with_types_kept(|cx| cx.find_accepted(false, &mut noted));
    // What a look adds to what it reads (the types generic code casts to) an answer taken would leave out.
    if grown(&tables, &self::tables(cx)) {
        return Err("no answer is kept: the look adds to what it reads");
    }
    if cx.ty.table.len() != at {
        return Err("no answer is kept: another look makes another type");
    }
    let made = (before..after)
        .map(|t| cx.ty.table.kind(TyId(t as u32)).clone())
        .collect();
    let views = &cx.object_impls.views;
    let kept = Kept {
        tables,
        types,
        made,
        said,
        lists,
        noted,
        accepted,
        stopped: views.stopped,
        tested: views.tested.clone(),
        unkept: views.unkept.clone(),
        unfit: views.unfit.clone(),
        walked: views.walked.clone(),
        newly: views.newly.clone(),
    };
    let known = |t: &TyId| (t.0 as usize) < after;
    match kept.answers().iter().all(known) {
        true => Ok(kept),
        false => Err("no answer is kept: it names a type made after the look"),
    }
}

impl Kept {
    /// The types it answers with.
    fn answers(&self) -> Vec<TyId> {
        let Noted {
            casts,
            seen,
            writes,
            copies,
        } = &self.noted;
        let mut out = self.lists.clone();
        let pairs = casts.iter().chain(&self.accepted.0).chain(&self.unkept);
        out.extend(pairs.flat_map(|p| [p.0, p.1]));
        out.extend(seen.iter().map(|s| s.0));
        out.extend(writes.iter().filter_map(|w| w.0));
        out.extend(copies);
        out.extend(&self.accepted.2);
        out.extend(self.tested.iter().flat_map(|p| [p.0, p.1]));
        out.extend(self.walked.iter().flat_map(|p| [p.0, p.1]));
        out.extend(self.newly.iter().flat_map(|p| p.0.into_iter().chain([p.1])));
        out
    }
}

/// Did the look change what it reads? (Its own answers are kept: `Kept::newly`, and the casts it takes out.)
fn grown(before: &Tables, after: &Tables) -> bool {
    let own = |name: &str| name == NEWLY || name == CASTS;
    let mut pairs = before.iter().zip(after);
    pairs.any(|(a, b)| a != b && !own(a.0))
}

/// How many types there are up to the end of `range`, and a number for those in it.
fn types(cx: &Ctx, range: Range<usize>) -> (usize, u64) {
    let table = &cx.ty.table;
    let made: Vec<u64> = (range.clone())
        .map(|t| content_of(table.kind(TyId(t as u32))))
        .collect();
    (range.end, content_of(&made))
}

fn in_order<T: Clone + Ord>(of: &[T]) -> Vec<T> {
    let mut out = of.to_vec();
    out.sort_unstable();
    out.dedup();
    out
}

/// A number for what is in `of`, in whatever order and however often.
fn set<T: Clone + Ord + Codec>(of: &[T]) -> u64 {
    content_of(&in_order(of))
}

type Tables = Vec<(&'static str, u64)>;

const NEWLY: &str = "the types that are asked newly";
const CASTS: &str = "whether a cast makes a view";

/// What the look reads of tables, each with a number for what it holds.
fn tables(cx: &mut Ctx) -> Tables {
    let keeps_keys = crate::body::lazy_std::keeps_keys(cx);
    let flags = vec![
        keeps_keys,
        cx.program_constructs_proxies(),
        cx.any.as_ref().is_some_and(|a| a.members),
        cx.fills_early.members_asked,
        cx.fills_early.taken(),
    ];
    let impls = &cx.object_impls;
    let setters: Vec<DefId> = impls.assign_setters.iter().copied().collect();
    let seen: Vec<TyId> = cx.object_copies.seen.iter().map(|s| s.0).collect();
    let mut out = vec![
        ("flags", content_of(&flags)),
        ("the objects held as `any`", set(&impls.sources)),
        ("the setters made for a type", set(&setters)),
        ("the objects seen at another type", set(&seen)),
    ];
    out.extend(of_views(&impls.views));
    out
}

fn of_views(views: &Views) -> Tables {
    // Not compared: what the look writes itself (`Kept`), and places, which it doesn't go by.
    let Views {
        targets,
        casts_from,
        members,
        given,
        fills,
        fills_wider,
        stopped: _,
        no_fills,
        deletes,
        deleted,
        absent,
        widened,
        unknown_keys,
        looked,
        elements,
        element_writes,
        element_casts: _,
        generic,
        expected,
        refused,
        literals,
        literals_taken,
        literal_views: _,
        literal_casts: _,
        literal_pairs,
        literals_anywhere,
        pairs,
        fields,
        writes,
        added_keys,
        any_writes,
        adding_writes,
        write_backs: _,
        casts,
        getters,
        accepted: _,
        tested: _,
        unfit: _,
        walked: _,
        newly,
        made,
        untested: _,
        tests,
        generator_holders,
        uncopied: _,
        unkept: _,
        extended: _,
        extends,
        added_classes,
        classes,
        ifaces,
        frozen,
        spreads,
        unboxed,
        targets_unboxed,
        assigned,
        compared,
        parsed,
        records,
        lost: _,
        late: _,
        built,
        record_stopped: _,
    } = views;
    let given: Vec<(TyId, bool)> = (given.iter())
        .map(|(t, at)| (*t, *at == Span::DUMMY))
        .collect();
    let flags = vec![
        *fills_wider,
        *no_fills,
        *deletes,
        *unknown_keys,
        *generic,
        *expected,
        *refused,
        *literals,
        *literals_taken,
        *literals_anywhere,
        *extends,
        *unboxed,
        targets_unboxed.0,
        targets_unboxed.1,
        *parsed,
        *built,
    ];
    vec![
        ("flags of views", content_of(&flags)),
        (CASTS, casts.is_empty() as u64),
        ("the types it casts to", set(targets)),
        ("what it casts", set(casts_from)),
        ("the members of unions it casts to", set(members)),
        ("the types it gives an `any` as", set(&given)),
        ("the types that ask for member slots", set(fills)),
        ("what it deletes", set(deleted)),
        ("the names it deletes", set(absent)),
        ("the names given room", set(widened)),
        ("the types it looks at as a whole", set(looked)),
        ("the types it converts elements to", set(elements)),
        ("the elements it writes", set(element_writes)),
        ("the literals that are views", set(literal_pairs)),
        ("the fields getters read", set(pairs)),
        ("the names of fields getters read", set(fields)),
        ("the fields it writes", set(writes)),
        ("the keys it adds", set(added_keys)),
        ("the keys it writes through `any`", set(any_writes)),
        ("the keys a write may add", set(adding_writes)),
        ("the getters that convert", set(getters)),
        (NEWLY, set(newly)),
        ("the literals made an `any`", set(made)),
        ("the writes that are tested", set(tests)),
        ("the types that hold generators", set(generator_holders)),
        ("the classes that gain a field", set(added_classes)),
        ("the classes held as `any`", set(classes)),
        ("the interfaces held as `any`", set(ifaces)),
        ("the types it freezes", set(frozen)),
        ("the types it spreads", set(spreads)),
        ("the types it assigns from", set(assigned)),
        ("the types it compares", set(compared)),
        ("the types it casts records to", set(records)),
    ]
}

impl<'m> Ctx<'m> {
    /// The kept check's answer, where it is this program's.
    pub(super) fn kept_views(&mut self) -> Option<Accepted> {
        let Asked::ByToo(rules, Some(other), _) = &self.rules else {
            LEFT.set(Some("the checks before it went over the whole program"));
            return None;
        };
        let (rules, other) = (rules.clone(), other.clone());
        let twin = checks().then(|| Box::new(self.clone()));
        let views = &self.object_impls.views;
        let before = (views.casts.clone(), views.newly.clone());
        let found = match rules.views_kept() {
            Ok(kept) => self.by_kept(&rules, kept, &other),
            Err(why) => Err(why),
        };
        LEFT.set(found.as_ref().err().copied());
        let found = match found {
            Ok(found) => found,
            Err(why) => {
                timings_say(why);
                let views = &mut self.object_impls.views;
                (views.casts, views.newly) = before;
                return None;
            }
        };
        if let Some(mut twin) = twin {
            twin.one_types = None;
            let whole = twin.with_types_kept(|cx| cx.find_accepted(false, &mut Noted::default()));
            let (a, b) = (told(self, &found), told(&twin, &whole));
            assert!(
                a == b,
                "ICE: the views of the kept check are another program's: {a} and {b}"
            );
        }
        Some(found)
    }

    fn by_kept(
        &mut self,
        rules: &Rules<'m>,
        kept: &Kept,
        other: &[DefId],
    ) -> Result<Accepted, &'static str> {
        if !self.for_reload.same_calls {
            return Err("other calls or types");
        }
        let now = tables(self);
        let another = kept.tables.iter().zip(&now).find(|(a, b)| a != b);
        if let Some((what, _)) = another {
            return Err(what.0);
        }
        if types(self, rules.types()..self.ty.table.len()) != kept.types {
            return Err("types made in another order");
        }
        let says = Says::of(self, &kept.lists);
        let own = other.iter().filter(|d| !std_def(self, **d));
        let now: Vec<_> = own.map(|d| (*d, says.said(self, *d))).collect();
        if kept.said.news(&now) {
            return Err("what a function writes or converts");
        }
        // What the looks below make was made in the kept check as well: with the numbers it had there.
        for kind in &kept.made {
            self.ty.intern(kind.clone());
        }
        let types = self.ty.table.len();
        let casts = self.with_types_kept(|cx| cx.written_casts());
        if in_order(&casts) != kept.noted.casts {
            return Err("the records it casts, or what generic code does");
        }
        let (mut unseen, mut copies) = (UnseenCasts::default(), vec![]);
        for (t, seen, none) in &kept.noted.seen {
            let found = self.casts_unseen(*t, &kept.noted.writes, &mut unseen);
            if (found.seen, found.unseen.is_empty()) != (*seen, *none) {
                return Err("who sees an object it casts");
            }
            if kept.noted.copies.contains(t) {
                copies.extend(found.unseen);
            }
        }
        if self.ty.table.len() != types {
            return Err("another type made on the way");
        }
        let views = &mut self.object_impls.views;
        views.casts.retain(|at| !copies.contains(at));
        views.stopped = kept.stopped;
        views.tested.clone_from(&kept.tested);
        views.unkept.clone_from(&kept.unkept);
        views.unfit.clone_from(&kept.unfit);
        views.walked.clone_from(&kept.walked);
        views.newly.clone_from(&kept.newly);
        Ok(kept.accepted.clone())
    }
}

fn timings_say(why: &str) {
    crate::timings::say(|| format!("the views of the whole program: {why}"));
}

/// What was found and written, in an order of its own.
fn told(cx: &Ctx, (pairs, all, extended): &Accepted) -> String {
    let views = &cx.object_impls.views;
    let mut casts: Vec<_> = (views.casts.iter())
        .map(|s| (s.file.0, s.lo, s.hi))
        .collect();
    casts.sort_unstable();
    casts.dedup();
    format!(
        "{:?} {all} {:?} {} {:?} {:?} {:?} {:?} {:?} {casts:?} {:?} {:?} {:?} {:?}",
        in_order(pairs),
        in_order(extended),
        views.stopped,
        in_order(&views.tested),
        in_order(&views.unkept),
        in_order(&views.unfit),
        in_order(&views.walked),
        in_order(&views.newly),
        in_order(&views.fills),
        views.given,
        types(cx, 0..cx.ty.table.len()),
        of_views(views),
    )
}
