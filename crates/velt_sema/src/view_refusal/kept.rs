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
//! The look makes types on its way. They are made again in the same order, so that they and later ones have
//! the numbers they had, which goes only where the types before them are the same. What is asked here may make
//! some in another order: it is asked of a copy of the context.
//!
//! A debug compiler, or one with `VELT_RELOAD_CHECK` set, looks for the views of the whole program beside it and
//! compares the two.

use std::cell::RefCell;

use velt_common::Span;

use super::names::Names;
use super::says::{All, Asked as Says};
use super::Accepted;
use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::kept_calls::{made_from, make_again};
use crate::kept_rules::{checks, Asked};
use crate::object_view_demand::Views;
use crate::record_cast_views::UnseenCasts;
use crate::timings;
use crate::units::codec::content_of;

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
#[derive(Clone, Default)]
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
    /// The types whose places without a cast are places of a view (`Ctx::given_pairs`).
    placed: Vec<TyId>,
}

impl Noted {
    pub(super) fn placed(&mut self) -> &mut Vec<TyId> {
        &mut self.placed
    }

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
    said: All,
    answer: Answer,
    /// The types that were there before the look, from the kept context's last on, as a number.
    before: u64,
    /// Those the look made.
    made: Vec<TyKind>,
}

/// All of the answer that names types.
struct Answer {
    /// The types cast to that hold one with an array's fields.
    lists: Vec<TyId>,
    noted: Noted,
    accepted: Accepted,
    /// What the look wrote.
    stopped: bool,
    tested: Vec<(TyId, TyId, String)>,
    unkept: Vec<(TyId, TyId)>,
    unfit: Vec<String>,
    walked: Vec<(TyId, TyId, (String, u32))>,
    newly: Vec<(Option<TyId>, TyId)>,
}

impl Answer {
    /// Has `names` look at each type in it.
    fn name(&self, names: &Names) {
        let Answer {
            lists,
            noted,
            accepted: (pairs, _, extended),
            stopped: _,
            tested,
            unkept,
            unfit: _,
            walked,
            newly,
        } = self;
        let Noted {
            casts,
            seen,
            writes,
            copies,
            placed,
        } = noted;
        for types in [lists, copies, placed] {
            names.set(types);
        }
        for of in [casts, pairs, unkept] {
            names.set(of);
        }
        names.set(seen);
        names.set(writes);
        names.set(extended);
        names.set(tested);
        names.set(walked);
        names.set(newly);
    }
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
    let names = Names::of(from);
    cx.with_types_kept(|cx| cx.start_views());
    let before = content_of(&made_from(cx, from));
    let (tables, lists, said) = asked_of(cx.clone(), &names);
    let start = cx.ty.table.len();
    let mut noted = Noted::default();
    let accepted = cx.with_types_kept(|cx| cx.find_accepted(false, &mut noted));
    let made = made_from(cx, start);
    // What a look adds to what it reads (the types generic code casts to) an answer taken would leave out.
    if grown(&tables, &self::tables(cx, &names)) {
        return Err("no answer is kept: the look adds to what it reads");
    }
    let views = &cx.object_impls.views;
    let answer = Answer {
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
    answer.name(&names);
    if names.late() {
        return Err("no answer is kept: it names a type that a later pass makes");
    }
    Ok(Kept {
        tables,
        said,
        answer,
        before,
        made,
    })
}

/// What the look goes by in `cx`, a copy of its context.
fn asked_of(mut cx: Ctx, names: &Names) -> (Tables, Vec<TyId>, All) {
    let tables = tables(&mut cx, names);
    let targets = cx.object_impls.views.targets.clone();
    let lists = cx.with_lists(&targets);
    let mut said = All::default();
    let says = Says::of(&cx, &lists, names);
    for d in (0..cx.defs.len() as u32).map(DefId) {
        velt_common::give_up::point();
        if !std_def(&cx, d) {
            said.add(d, says.said(&cx, d));
        }
    }
    (tables, lists, said)
}

/// Did the look change what it reads? (Its own answers are kept: `Kept::newly`, and the casts it takes out.)
fn grown(before: &Tables, after: &Tables) -> bool {
    let own = |name: &str| name == NEWLY || name == CASTS;
    let mut pairs = before.iter().zip(after);
    pairs.any(|(a, b)| a != b && !own(a.0))
}

fn in_order<T: Clone + Ord>(of: &[T]) -> Vec<T> {
    let mut out = of.to_vec();
    out.sort_unstable();
    out.dedup();
    out
}

type Tables = Vec<(&'static str, u64)>;

const NEWLY: &str = "the types that are asked newly";
const CASTS: &str = "whether a cast makes a view";

/// What the look reads of tables, each with a number for what it holds.
fn tables(cx: &mut Ctx, names: &Names) -> Tables {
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
        ("the objects held as `any`", names.set(&impls.sources)),
        ("the setters made for a type", names.set(&setters)),
        ("the objects seen at another type", names.set(&seen)),
    ];
    out.extend(of_views(cx, names));
    out
}

fn of_views(cx: &Ctx, names: &Names) -> Tables {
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
    } = &cx.object_impls.views;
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
        ("the types it casts to", names.set(targets)),
        ("what it casts", names.set(casts_from)),
        ("the members of unions it casts to", names.set(members)),
        ("the types it gives an `any` as", names.set(&given)),
        ("the types that ask for member slots", names.set(fills)),
        ("what it deletes", names.set(deleted)),
        ("the names it deletes", names.set(absent)),
        ("the names given room", names.set(widened)),
        ("the types it looks at as a whole", names.set(looked)),
        ("the types it converts elements to", names.set(elements)),
        ("the elements it writes", names.set(element_writes)),
        ("the literals that are views", names.set(literal_pairs)),
        ("the fields getters read", names.set(pairs)),
        ("the names of fields getters read", names.set(fields)),
        ("the fields it writes", names.set(writes)),
        ("the keys it adds", names.set(added_keys)),
        ("the keys it writes through `any`", names.set(any_writes)),
        ("the keys a write may add", names.set(adding_writes)),
        ("the getters that convert", names.set(getters)),
        (NEWLY, names.set(newly)),
        ("the literals made an `any`", names.set(made)),
        ("the writes that are tested", names.set(tests)),
        (
            "the types that hold generators",
            names.set(generator_holders),
        ),
        ("the classes that gain a field", names.set(added_classes)),
        ("the classes held as `any`", names.set(classes)),
        ("the interfaces held as `any`", names.set(ifaces)),
        ("the types it freezes", names.set(frozen)),
        ("the types it spreads", names.set(spreads)),
        ("the types it assigns from", names.set(assigned)),
        ("the types it compares", names.set(compared)),
        ("the types it casts records to", names.set(records)),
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
        let found = (rules.views_kept())
            .and_then(|kept| self.by_kept(kept, &other, &Names::of(rules.types())));
        LEFT.set(found.as_ref().err().copied());
        let found = match found {
            Ok(found) => found,
            Err(why) => {
                timings_say(why);
                return None;
            }
        };
        if let Some(mut twin) = twin {
            twin.one_types = None;
            let whole = twin.with_types_kept(|cx| cx.find_accepted(false, &mut Noted::default()));
            assert!(
                self.ty.table.same(&twin.ty.table),
                "ICE: the look for views makes other types, or in another order, than are kept"
            );
            let names = Names::of(rules.types());
            let (a, b) = (told(self, &found, &names), told(&twin, &whole, &names));
            let other = a.iter().zip(&b).find(|(a, b)| a != b);
            assert!(
                other.is_none(),
                "ICE: the views of the kept check are another program's: {other:?}"
            );
        }
        Some(found)
    }

    fn by_kept(
        &mut self,
        kept: &Kept,
        other: &[DefId],
        names: &Names,
    ) -> Result<Accepted, &'static str> {
        if !self.for_reload.same_calls {
            return Err("other calls or types");
        }
        if content_of(&made_from(self, names.kept())) != kept.before {
            return Err("the types made before");
        }
        let mut copy = timings::pass("views: kept, a copy", || Box::new(self.clone()));
        let now = timings::pass("views: kept, tables", || tables(&mut copy, names));
        let another = kept.tables.iter().zip(&now).find(|(a, b)| a != b);
        if let Some((what, _)) = another {
            return Err(what.0);
        }
        let is = &kept.answer;
        let news = timings::pass("views: kept, said", || {
            let says = Says::of(self, &is.lists, names);
            let own = other.iter().filter(|d| !std_def(self, **d));
            let now: Vec<_> = own.map(|d| (*d, says.said(self, *d))).collect();
            kept.said.news(&now)
        });
        if news {
            return Err("what a function writes or converts");
        }
        let casts = copy.with_types_kept(|cx| cx.written_casts());
        if in_order(&casts) != in_order(&is.noted.casts) {
            return Err("the records it casts, or what generic code does");
        }
        let (mut unseen, mut copies) = (UnseenCasts::default(), vec![]);
        for (t, seen, none) in &is.noted.seen {
            let found = timings::pass("views: kept, who sees", || {
                copy.casts_unseen(*t, &is.noted.writes, &mut unseen)
            });
            if (found.seen, found.unseen.is_empty()) != (*seen, *none) {
                return Err("who sees an object it casts");
            }
            if is.noted.copies.contains(t) {
                copies.extend(found.unseen);
            }
        }
        make_again(self, &kept.made);
        is.noted.placed.iter().for_each(|t| self.place_given(*t));
        let views = &mut self.object_impls.views;
        views.casts.retain(|at| !copies.contains(at));
        views.stopped = is.stopped;
        views.tested = is.tested.clone();
        views.unkept = is.unkept.clone();
        views.unfit = is.unfit.clone();
        views.walked = is.walked.clone();
        views.newly = is.newly.clone();
        Ok(is.accepted.clone())
    }
}

fn timings_say(why: &str) {
    timings::say(|| format!("the views of the whole program: {why}"));
}

/// What was found and written.
fn told(cx: &Ctx, (pairs, all, extended): &Accepted, names: &Names) -> Tables {
    let views = &cx.object_impls.views;
    let casts: Vec<_> = (views.casts.iter())
        .map(|s| (s.file.0, s.lo, s.hi))
        .collect();
    let mut out = vec![
        ("the pairs", names.set(pairs)),
        ("every pair", u64::from(*all)),
        ("the types with an added field", names.set(extended)),
        ("stopped", u64::from(views.stopped)),
        ("tested", names.set(&views.tested)),
        ("unkept", names.set(&views.unkept)),
        ("unfit", names.set(&views.unfit)),
        ("walked", names.set(&views.walked)),
        ("casts", names.set(&casts)),
    ];
    out.extend(of_views(cx, names));
    out
}
