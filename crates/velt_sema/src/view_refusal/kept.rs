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

use velt_common::Span;

use super::names::{Made, Mapped, Named, Names};
use super::says::{All, Asked as Says};
use super::Accepted;
use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};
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
    /// The types in it that the kept context doesn't have.
    made: Made,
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

impl Mapped for Noted {
    fn mapped(&self, f: &mut dyn FnMut(TyId) -> TyId) -> Noted {
        let Noted {
            casts,
            seen,
            writes,
            copies,
            placed,
        } = self;
        Noted {
            casts: casts.mapped(f),
            seen: seen.mapped(f),
            writes: writes.mapped(f),
            copies: copies.mapped(f),
            placed: placed.mapped(f),
        }
    }
}

impl Mapped for Answer {
    fn mapped(&self, f: &mut dyn FnMut(TyId) -> TyId) -> Answer {
        let Answer {
            lists,
            noted,
            accepted,
            stopped,
            tested,
            unkept,
            unfit,
            walked,
            newly,
        } = self;
        Answer {
            lists: lists.mapped(f),
            noted: noted.mapped(f),
            accepted: accepted.mapped(f),
            stopped: *stopped,
            tested: tested.mapped(f),
            unkept: unkept.mapped(f),
            unfit: unfit.clone(),
            walked: walked.mapped(f),
            newly: newly.mapped(f),
        }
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
    let tables = tables(cx, &names);
    let targets = cx.object_impls.views.targets.clone();
    let lists = cx.with_lists(&targets);
    let mut said = All::default();
    let says = Says::of(cx, &lists, &names);
    for d in (0..cx.defs.len() as u32).map(DefId) {
        velt_common::give_up::point();
        if !std_def(cx, d) {
            said.add(d, says.said(cx, d));
        }
    }
    let mut noted = Noted::default();
    let accepted = cx.with_types_kept(|cx| cx.find_accepted(false, &mut noted));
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
    let mut made = Made::default();
    answer.mapped(&mut |t| {
        made.note(cx, from, t);
        t
    });
    Ok(Kept {
        tables,
        said,
        answer,
        made,
    })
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

fn set<T: Named>(cx: &Ctx, names: &Names, of: &[T]) -> u64 {
    names.set(cx, of)
}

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
        ("the objects held as `any`", set(cx, names, &impls.sources)),
        ("the setters made for a type", set(cx, names, &setters)),
        ("the objects seen at another type", set(cx, names, &seen)),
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
        ("the types it casts to", set(cx, names, targets)),
        ("what it casts", set(cx, names, casts_from)),
        ("the members of unions it casts to", set(cx, names, members)),
        ("the types it gives an `any` as", set(cx, names, &given)),
        ("the types that ask for member slots", set(cx, names, fills)),
        ("what it deletes", set(cx, names, deleted)),
        ("the names it deletes", set(cx, names, absent)),
        ("the names given room", set(cx, names, widened)),
        ("the types it looks at as a whole", set(cx, names, looked)),
        (
            "the types it converts elements to",
            set(cx, names, elements),
        ),
        ("the elements it writes", set(cx, names, element_writes)),
        ("the literals that are views", set(cx, names, literal_pairs)),
        ("the fields getters read", set(cx, names, pairs)),
        ("the names of fields getters read", set(cx, names, fields)),
        ("the fields it writes", set(cx, names, writes)),
        ("the keys it adds", set(cx, names, added_keys)),
        (
            "the keys it writes through `any`",
            set(cx, names, any_writes),
        ),
        ("the keys a write may add", set(cx, names, adding_writes)),
        ("the getters that convert", set(cx, names, getters)),
        (NEWLY, set(cx, names, newly)),
        ("the literals made an `any`", set(cx, names, made)),
        ("the writes that are tested", set(cx, names, tests)),
        (
            "the types that hold generators",
            set(cx, names, generator_holders),
        ),
        (
            "the classes that gain a field",
            set(cx, names, added_classes),
        ),
        ("the classes held as `any`", set(cx, names, classes)),
        ("the interfaces held as `any`", set(cx, names, ifaces)),
        ("the types it freezes", set(cx, names, frozen)),
        ("the types it spreads", set(cx, names, spreads)),
        ("the types it assigns from", set(cx, names, assigned)),
        ("the types it compares", set(cx, names, compared)),
        ("the types it casts records to", set(cx, names, records)),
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
            Ok(kept) => self.by_kept(kept, &other, &Names::of(rules.types())),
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
            // (Each its own: the same type has another number in the two, once one of them made it.)
            let names = || Names::of(rules.types());
            let (a, b) = (told(self, &found, &names()), told(&twin, &whole, &names()));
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
        let now = timings::pass("views: kept, tables", || tables(self, names));
        let another = kept.tables.iter().zip(&now).find(|(a, b)| a != b);
        if let Some((what, _)) = another {
            return Err(what.0);
        }
        let is = kept.answer.mapped(&mut |t| kept.made.here(self, t));
        let news = timings::pass("views: kept, said", || {
            let says = Says::of(self, &is.lists, names);
            let own = other.iter().filter(|d| !std_def(self, **d));
            let now: Vec<_> = own.map(|d| (*d, says.said(self, *d))).collect();
            kept.said.news(&now)
        });
        if news {
            return Err("what a function writes or converts");
        }
        let casts = self.with_types_kept(|cx| cx.written_casts());
        if in_order(&casts) != in_order(&is.noted.casts) {
            return Err("the records it casts, or what generic code does");
        }
        let (mut unseen, mut copies) = (UnseenCasts::default(), vec![]);
        for (t, seen, none) in &is.noted.seen {
            let found = timings::pass("views: kept, who sees", || {
                self.casts_unseen(*t, &is.noted.writes, &mut unseen)
            });
            if (found.seen, found.unseen.is_empty()) != (*seen, *none) {
                return Err("who sees an object it casts");
            }
            if is.noted.copies.contains(t) {
                copies.extend(found.unseen);
            }
        }
        is.noted.placed.iter().for_each(|t| self.place_given(*t));
        let views = &mut self.object_impls.views;
        views.casts.retain(|at| !copies.contains(at));
        views.stopped = is.stopped;
        views.tested = is.tested;
        views.unkept = is.unkept;
        views.unfit = is.unfit;
        views.walked = is.walked;
        views.newly = is.newly;
        Ok(is.accepted)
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
        ("the pairs", names.set(cx, pairs)),
        ("every pair", u64::from(*all)),
        ("the types with an added field", names.set(cx, extended)),
        ("stopped", u64::from(views.stopped)),
        ("tested", names.set(cx, &views.tested)),
        ("unkept", names.set(cx, &views.unkept)),
        ("unfit", names.set(cx, &views.unfit)),
        ("walked", names.set(cx, &views.walked)),
        ("casts", names.set(cx, &casts)),
    ];
    out.extend(of_views(cx, names));
    out
}
