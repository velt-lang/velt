//! The passes over the whole program in a kept check's reload (`crate::kept`), and the answers of
//! theirs that still hold.
//!
//! A reload always starts from the kept check, never from the last edit: what is kept here is the kept
//! check's own, and no series of edits makes it stale. It is made when nobody waits, on a copy of the
//! context from before the passes, with the very passes a reload runs ([`Asked::Keep`]). A reload runs
//! the passes before the ones that keep answers over the whole program; where they leave every other
//! function as they left it for the kept check, the edited ones are asked about alone, in the kept
//! check's finished surroundings (`ownership::again`), and all others are as they were then.
//!
//! A debug compiler, or one with `VELT_RELOAD_CHECK` set, runs the whole pass beside it and compares
//! everything there is.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::{Ctx, DefTable};
use crate::hir::DefId;
use crate::kept_checks::{Callbacks, Kept as Checks, LockDraft, Locks};
use crate::ownership::again::Kept;
use crate::ownership::WeakCrossings;
use crate::units::codec::{content_of, contents_of_all, Codec};

thread_local! {
    /// Why this thread's last check with kept answers didn't go by them; `None`: it did.
    static LEFT: RefCell<Option<Cow<'static, str>>> = RefCell::new(Some("no answers are kept".into()));
}

/// Why this thread's last check went over the whole program, once: `None`, it didn't.
pub(crate) fn left() -> Option<String> {
    LEFT.replace(Some("no answers are kept".into()))
        .map(Cow::into_owned)
}

thread_local! {
    /// This thread's check found its kept check to be of another program.
    static MISTRUSTED: Cell<bool> = const { Cell::new(false) };
}

/// Why nothing of this thread's last reload is to be gone by, once, if so: its kept check is of another program.
/// All its answers are in doubt, those of the modes too, so the program is checked cold.
pub(crate) fn mistrusted() -> Option<&'static str> {
    MISTRUSTED.take().then_some(crate::facts::MIXED_UP)
}

/// Before the reason where the modes went by their answers and a check after them didn't.
pub(crate) const CHECKS: &str = "checks: ";

/// A check after the modes goes over the whole program, though they didn't.
fn checks_left(why: &str) {
    LEFT.with_borrow_mut(|left| {
        left.get_or_insert_with(|| format!("{CHECKS}{why}").into());
    });
}

/// What the check at hand is to do with the answers of its passes.
#[derive(Clone, Default)]
pub(crate) enum Asked<'m> {
    #[default]
    Nothing,
    /// Keep them, and stop after the last pass that does. How many types the kept context has.
    Keep(usize),
    /// Those up to here are kept: on to the checks.
    On(Rc<Rules<'m>>, usize),
    /// They were kept; `None` where no reload can go by them.
    Kept(Option<Rc<Rules<'m>>>),
    /// The functions were edited since: go by the answers where they hold.
    By(Rc<Rules<'m>>, Vec<DefId>),
    /// They held for the modes: go by those of the checks. The functions that are other than in the
    /// kept check where these begin, once that is known (`crate::kept_checks`). Those the modes were asked
    /// of again: all others are as in the kept check after them.
    ByToo(Rc<Rules<'m>>, Option<Vec<DefId>>, Rc<[DefId]>),
}

/// Set when somebody waits for the thread that makes the answers: a save came.
pub type Waiting = Arc<AtomicBool>;

impl Asked<'_> {
    /// Is the check over: it was for the answers, and they are kept? Asked between passes.
    pub(crate) fn over(&self) -> bool {
        matches!(self, Asked::Kept(_))
    }

    /// Is this check to keep what the checks after the modes find?
    pub(crate) fn keeps_checks(&self) -> bool {
        matches!(self, Asked::On(..))
    }

    /// Is this check to keep the graph of the libraries' functions: how many types the kept context has.
    pub(crate) fn keeps_libraries(&self) -> Option<usize> {
        match self {
            Asked::Keep(types) => Some(*types),
            _ => None,
        }
    }

    /// The graph of the libraries' functions that is kept.
    pub(crate) fn libraries(&self) -> Option<&crate::ownership::Libraries> {
        match self {
            Asked::By(rules, _) => rules.libraries.as_deref(),
            _ => None,
        }
    }

    /// Notes the callbacks of locks `ownership::check_locked` found.
    pub(crate) fn note_callbacks(&self, found: Callbacks) {
        if let Asked::On(rules, ..) = self {
            rules.callbacks.replace(found);
        }
    }

    /// Notes what `module_state::check_locked_access` found below the callbacks of locks.
    pub(crate) fn note_below_locks(&self, below: FxHashSet<DefId>) {
        if let Asked::On(rules, ..) = self {
            rules.below_locks.replace(below);
        }
    }

    /// What was found of the lock checks goes by more than is kept of them: no reload goes by it.
    pub(crate) fn forget_locks(&self) {
        if let Asked::On(rules, ..) = self {
            rules.draft.take();
        }
    }

    /// Notes whether the program converts an `any` to a type parameter somewhere.
    pub(crate) fn note_generic_conversions(&self, has: bool) {
        if let Asked::On(rules, ..) = self {
            rules.generic_conversions.set(has);
        }
    }
}

/// The answers of a kept check's passes.
pub(crate) struct Rules<'m> {
    /// What the passes before had written of the definitions' bodies and records.
    before: (Written, Written),
    /// The tables as the inference found them, where the short ways are compared ([`checks`]).
    tables: Vec<(&'static str, u64)>,
    modes: Kept<'m>,
    /// The graph of the libraries' functions (`ownership::infer_local_async`).
    libraries: Option<Rc<crate::ownership::Libraries>>,
    /// Of the passes that look at one body at a time (`crate::kept_block`).
    block: Option<crate::kept_block::Block<'m>>,
    checks: OnceCell<Checks>,
    locks: OnceCell<Locks>,
    /// Of `ownership::record_changed_captures`.
    captures: OnceCell<crate::ownership::KeptCaptures>,
    /// On the way: what is below the callbacks of locks, and what else is kept of the lock checks.
    below_locks: RefCell<FxHashSet<DefId>>,
    /// Of the checks that go down the calls (`crate::kept_calls`), and how many types the kept context has.
    calls: OnceCell<crate::kept_calls::Kept>,
    /// Which views of objects the program may make (`crate::view_refusal::kept`); `None`: it isn't asked.
    views: OnceCell<Result<crate::view_refusal::kept::Kept, &'static str>>,
    types: usize,
    /// It may convert an `any` to a type parameter: so until a check looked.
    generic_conversions: Cell<bool>,
    callbacks: RefCell<Callbacks>,
    draft: RefCell<Option<LockDraft>>,
    /// The context at the end of the passes (`crate::kept_within`); `None`: no edit goes by it.
    ended: OnceCell<Option<crate::kept_within::Ended>>,
}

/// The entries of a table that were written, each as a number for what it holds.
pub(crate) type Written = FxHashMap<u32, u64>;

/// The entries of `table` written since the kept context, which shares it, but for those `leave` says.
pub(crate) fn written<T: Codec>(table: &DefTable<T>, leave: impl Fn(u32) -> bool) -> Written {
    let own = table.shared_len() as u32..table.len() as u32;
    (table.wrote().0.iter().copied().chain(own))
        .filter(|i| !leave(*i))
        .map(|i| (i, content_of(&table[i as usize])))
        .collect()
}

/// The entries of `table` that aren't in `now` as they were in `was`; one that is in one of them alone
/// is in the other as the kept context has it.
pub(crate) fn differing<T: Codec>(
    table: &DefTable<T>,
    (was, now): (&Written, &Written),
) -> Vec<DefId> {
    let as_kept = |i: &u32| table.shared(*i as usize).map(content_of);
    let differs = |i: &&u32| {
        let of = |w: &Written| w.get(*i).copied().or_else(|| as_kept(i));
        of(was) != of(now)
    };
    let all = was
        .keys()
        .chain(now.keys().filter(|i| !was.contains_key(i)));
    all.filter(differs).map(|i| DefId(*i)).collect()
}

/// The answers of the passes over `cx`, a copy of a kept context: `None` where no reload can go by them.
pub(crate) fn of(
    mut cx: Ctx<'static>,
    assumed: &crate::body::lazy_std::Assumed,
) -> Option<Rc<Rules<'static>>> {
    cx.stack_base = crate::stack_address();
    let types = cx.ty.table.len();
    let (before, had) = (cx.diags.len(), [cx.defs.len(), types]);
    let said = crate::timings::pass("kept: said in all", || crate::kept_within::in_all(&cx));
    // As a reload begins (`kept_reload::reanalyze`).
    let kept = cx.for_reload.kept_demand.take();
    if kept.is_some_and(|k| k != crate::demanded(&mut cx)) {
        return None;
    }
    cx.for_reload.past_bodies = true;
    if crate::analysis::before_generated_differs(&mut cx) {
        return None;
    }
    cx.rules = Asked::Keep(types);
    crate::analyze_after_phase(&mut cx);
    match std::mem::take(&mut cx.rules) {
        Asked::Kept(rules) => {
            if let Some(rules) = &rules {
                _ = rules
                    .views
                    .set(crate::view_refusal::kept::keep(&mut cx, types));
                let ended = crate::kept_within::keep(cx, said, before, assumed, had);
                _ = rules.ended.set(ended);
            }
            rules
        }
        _ => None,
    }
}

fn holds(cx: &Ctx, d: u32) -> (u64, u64) {
    let i = d as usize;
    (content_of(&cx.defs[i]), content_of(&cx.info[i]))
}

/// `ownership::infer_modes`, by the answers kept where they hold.
pub(crate) fn infer_modes(cx: &mut Ctx) {
    match std::mem::take(&mut cx.rules) {
        Asked::Keep(types) => {
            let before = (written(&cx.defs, |_| false), written(&cx.info, |_| false));
            let tables = tables(cx);
            cx.rules = match Kept::of(cx, types) {
                None => Asked::Kept(None),
                Some(modes) => {
                    modes.finished(cx);
                    let rules = Rules {
                        before,
                        tables,
                        modes,
                        libraries: cx.for_reload.libraries.take(),
                        block: None,
                        checks: OnceCell::new(),
                        locks: OnceCell::new(),
                        captures: OnceCell::new(),
                        below_locks: RefCell::default(),
                        calls: OnceCell::new(),
                        views: OnceCell::new(),
                        types,
                        generic_conversions: Cell::new(true),
                        callbacks: RefCell::default(),
                        draft: RefCell::default(),
                        ended: OnceCell::new(),
                    };
                    Asked::On(Rc::new(rules), types)
                }
            };
        }
        // (A program with errors is no program a reload takes, and code left out of it has closures still.)
        Asked::By(..) if crate::error_count(cx) > 0 => crate::ownership::infer_modes(cx),
        Asked::By(rules, edited) => {
            let twin = checks().then(|| cx.clone());
            let found = tables(cx);
            let done = crate::timings::pass("kept: others as before", || {
                rules.others_as_before(cx, &edited)
            });
            let done = done.and_then(|()| {
                crate::timings::pass("kept: modes again", || rules.modes.again(cx, &edited))
                    .map_err(String::from)
            });
            let left = done.as_ref().err().cloned();
            LEFT.set(left.map(Cow::from));
            let asked = match done {
                Ok(asked) => asked,
                Err(why) => {
                    crate::timings::whole_again(&why);
                    return crate::ownership::infer_modes(cx);
                }
            };
            for (_, now) in rules.tables.iter().zip(&found).filter(|(a, b)| a != b) {
                crate::timings::say(|| format!("kept: another table before: {}", now.0));
                assert!(
                    UNREAD.contains(&now.0),
                    "ICE: the edit changes `{}` before the modes are inferred: compare it in \
                     `again::surroundings`, or name it in `UNREAD` if the inference never reads it",
                    now.0
                );
            }
            if let Some(mut twin) = twin {
                crate::ownership::infer_modes(&mut twin);
                if let Some(what) = differs(cx, &twin) {
                    panic!(
                        "ICE: the modes of the edited functions alone gave another program: {what}"
                    );
                }
            }
            cx.rules = Asked::ByToo(rules, None, asked.into());
        }
        _ => crate::ownership::infer_modes(cx),
    }
}

/// `ownership::check_exclusive`, by the answers kept where they hold.
pub(crate) fn check_exclusive(cx: &mut Ctx) {
    match std::mem::take(&mut cx.rules) {
        Asked::On(rules, types) => {
            let found = crate::timings::pass("kept: checks", || Checks::of(cx, types));
            cx.rules = match found {
                Some(found) => {
                    _ = rules.checks.set(found);
                    Asked::On(rules, types)
                }
                None => Asked::Kept(Some(rules)),
            };
        }
        Asked::ByToo(rules, _, asked) => {
            let twin = checks().then(|| cx.clone());
            let other = match rules.checks.get() {
                Some(checks) => checks.other(cx),
                None => Err("none kept".into()),
            };
            let done = match (&other, rules.checks.get()) {
                (Ok(other), Some(checks)) => checks.check_exclusive(cx, other),
                (Err(why), _) => Err(why.clone()),
                _ => Err("none kept".into()),
            };
            cx.rules = Asked::ByToo(rules, other.ok(), asked);
            if let Err(why) = done {
                crate::timings::say(|| format!("check_exclusive over the whole program: {why}"));
                checks_left(&why);
                return crate::ownership::check_exclusive(cx);
            }
            if let Some(mut twin) = twin {
                crate::ownership::check_exclusive(&mut twin);
                if let Some(what) = differs(cx, &twin) {
                    panic!("ICE: check_exclusive of those that reach an edited function alone gave another program: {what}");
                }
            }
        }
        _ => crate::ownership::check_exclusive(cx),
    }
}

/// `ownership::check_locked`, by the answers kept where they hold.
pub(crate) fn check_locked(cx: &mut Ctx) -> WeakCrossings {
    let rules = match &cx.rules {
        Asked::On(rules, ..) => {
            let rules = rules.clone();
            let known = rules.calls.get().map(|c| c.known()).unwrap_or_default();
            let (weak, draft) = LockDraft::of(cx, known);
            rules.draft.replace(Some(draft));
            return weak;
        }
        Asked::ByToo(rules, Some(other), _) => Some((rules.clone(), other.clone())),
        _ => None,
    };
    let kept = match rules {
        Some((rules, other)) => match (rules.locks.get(), rules.checks.get()) {
            (Some(locks), Some(checks)) => match locks.refused(cx, checks, &other) {
                None => Ok(rules),
                Some(why) => Err(why),
            },
            _ => Err("none kept"),
        },
        None => Err("other than functions"),
    };
    let rules = match kept {
        Ok(rules) => rules,
        Err(why) => {
            // Neither check goes by them.
            if let Asked::ByToo(..) = cx.rules {
                MISTRUSTED.set(why == crate::facts::MIXED_UP);
                crate::timings::say(|| format!("the lock checks over the whole program: {why}"));
                checks_left(why);
                cx.rules = Asked::Nothing;
            }
            return crate::ownership::check_locked(cx);
        }
    };
    let twin = checks().then(|| cx.clone());
    let locks = rules.locks.get().expect("ICE: kept lock checks");
    let weak = locks.check_locked(cx);
    if let Some(mut twin) = twin {
        let whole = crate::ownership::check_locked(&mut twin);
        let other = (whole != weak).then(|| "what crosses a lock weakly".into());
        if let Some(what) = other.or_else(|| differs(cx, &twin)) {
            panic!("ICE: check_locked left out gave another program: {what}");
        }
    }
    weak
}

/// `module_state::check_locked_access`, by the answers kept where they hold: where
/// [`check_locked`] went by them.
pub(crate) fn check_locked_access(cx: &mut Ctx) {
    let whole = |cx: &mut Ctx| {
        // Over the std code the program has, in one context too (`lazy_std::program_walk`, #5128).
        crate::body::lazy_std::program_walk(cx, crate::module_state::check_locked_access)
    };
    match &cx.rules {
        Asked::On(rules, ..) => {
            let rules = rules.clone();
            let refused = cx.state_refused.len();
            let reported = cx.diags.len();
            whole(cx);
            let draft = rules.draft.take();
            if let (Some(draft), true) = (draft, cx.diags.len() == reported) {
                if let Some(locks) = draft.done(
                    cx,
                    (rules.callbacks.take(), rules.below_locks.take()),
                    rules.generic_conversions.get(),
                    refused,
                ) {
                    _ = rules.locks.set(locks);
                }
            }
            cx.rules = Asked::Kept(Some(rules));
        }
        Asked::ByToo(rules, Some(_), _) => {
            let rules = rules.clone();
            let twin = checks().then(|| cx.clone());
            let locks = rules.locks.get().expect("ICE: kept lock checks");
            locks.check_locked_access(cx);
            if let Some(mut twin) = twin {
                twin.rules = Asked::Nothing;
                whole(&mut twin);
                if let Some(what) = differs(cx, &twin) {
                    panic!("ICE: check_locked_access left out gave another program: {what}");
                }
            }
        }
        _ => whole(cx),
    }
}

/// Is every short way compared with the whole one (module docs)?
pub(crate) fn checks() -> bool {
    cfg!(debug_assertions) || std::env::var_os("VELT_RELOAD_CHECK").is_some()
}

/// The tables an edit was seen to change before the inference, which goes by none of them: not what
/// they hold, or only for the functions edited (`fn_values`, whose functions are compared, and
/// `fn_defs`, which no edit adds to that makes no definition), or only to add to them (`diags`, and
/// `aliases` and `type_defaults`, where a new one comes last), or
/// what is in the definitions by then (`union_views`), or of them only what an edit doesn't change (`any`,
/// whose types it reads, and an edit may turn on a flag: members read by name), or what other tables say by
/// then (`refusal_and_catch`, which `Ctx::settle_refusals` reads after the bodies), or read by the passes that
/// make copies of objects (`whole`), or by the bodies' check alone (`widening_values`), or by lowering
/// (`super_calls`, `refusals_caught`), or as the program is given out (`delegate_closes`). Of `scopes`, which an
/// import's names change (`crate::kept_imports`), it asks whether a module is std's.
const UNREAD: [&str; 38] = [
    "adapter_uses",
    "aliases",
    "any",
    "any_thread_callbacks",
    "c_thunks",
    "closure_changes",
    "closure_counts",
    "def_spans",
    "delegate_closes",
    "diags",
    "fn_defs",
    "fn_shapes",
    "fn_sites",
    "fn_values",
    "generic_called",
    "generic_fns",
    "held_borrows_used",
    "hidden_throws",
    "iface_writes",
    "key_orders",
    "lazy",
    "literal_orders",
    "method_facts",
    "native_callbacks",
    "object_copies",
    "object_impls",
    "objects",
    "refusal_and_catch",
    "refusals_caught",
    "scopes",
    "super_calls",
    "tested_reads",
    "throwing_ops",
    "type_defaults",
    "union_views",
    "union_written",
    "whole",
    "widening_values",
];

/// Every table beside the definitions, by name, as a number for what it holds; none where nothing is
/// compared.
fn tables(cx: &Ctx) -> Vec<(&'static str, u64)> {
    match checks() {
        true => contents_of_all(cx),
        false => vec![],
    }
}

impl<'m> Rules<'m> {
    pub(crate) fn keep_block(&mut self, kept: crate::kept_block::Block<'m>) {
        self.block = Some(kept);
    }

    pub(crate) fn block(&self) -> Option<&crate::kept_block::Block<'m>> {
        self.block.as_ref()
    }

    pub(crate) fn keep_calls(&self, kept: crate::kept_calls::Kept) {
        _ = self.calls.set(kept);
    }

    pub(crate) fn calls_kept(&self) -> Option<&crate::kept_calls::Kept> {
        self.calls.get()
    }

    pub(crate) fn views_kept(&self) -> Result<&crate::view_refusal::kept::Kept, &'static str> {
        let kept = self.views.get().map(|v| v.as_ref().map_err(|why| *why));
        kept.unwrap_or(Err(crate::view_refusal::kept::NONE_KEPT))
    }

    pub(crate) fn keep_captures(&self, kept: crate::ownership::KeptCaptures) {
        _ = self.captures.set(kept);
    }

    pub(crate) fn captures(&self) -> Option<&crate::ownership::KeptCaptures> {
        self.captures.get()
    }

    /// The functions outside every other that reach one of `other`, those that are other.
    pub(crate) fn reached(&self, cx: &Ctx, other: &[DefId]) -> Option<FxHashSet<DefId>> {
        self.checks.get().map(|c| c.reached(cx, other))
    }

    /// They stay: see [`crate::kept_within::Ended::settle`].
    pub(crate) fn settle(&mut self) {
        if let Some(Some(ended)) = self.ended.get_mut() {
            ended.settle();
        }
    }

    /// The kept check at its end, where an edit may go by that.
    pub(crate) fn ended(&self) -> Option<&crate::kept_within::Ended> {
        self.ended.get()?.as_ref()
    }

    /// The modes of the edited functions in `cx`, which are as checked ([`Kept::alone`]).
    pub(crate) fn modes_alone(
        &self,
        cx: &mut Ctx<'m>,
        edited: &[DefId],
    ) -> Result<Vec<(DefId, u64)>, &'static str> {
        self.modes.alone(cx, edited)
    }

    /// `ownership::check_exclusive` for the functions `all` alone, which the passes before left so in `cx`.
    pub(crate) fn exclusive_alone(
        &self,
        cx: &mut Ctx<'m>,
        all: &[DefId],
    ) -> Result<(), &'static str> {
        let locks = self.locks.get().ok_or("no answers of locks are kept")?;
        if locks.concern(cx, all) {
            return Err("what runs under a lock");
        }
        let checks = self
            .checks
            .get()
            .ok_or("no answers of the checks are kept")?;
        checks.exclusive_alone(cx, all)
    }

    /// How many types the kept context has.
    pub(crate) fn types(&self) -> usize {
        self.types
    }

    /// Function `d` as the kept check's modes left it.
    pub(crate) fn body(&self, d: DefId) -> &Option<crate::hir::Def> {
        self.modes.body(d)
    }

    /// Did the passes before leave every function but the `edited` ones as they left it for the kept
    /// check?
    fn others_as_before(&self, cx: &Ctx<'m>, edited: &[DefId]) -> Result<(), String> {
        if !self.modes.as_many(cx) {
            return Err("other definitions or types".into());
        }
        let edited = self.modes.edited(cx, edited);
        let leave = |d: u32| self.modes.within(DefId(d), &edited);
        let now = (written(&cx.defs, leave), written(&cx.info, leave));
        let others = |of: Vec<DefId>| of.into_iter().find(|d| !leave(d.0));
        let other = others(differing(&cx.defs, (&self.before.0, &now.0)))
            .or_else(|| others(differing(&cx.info, (&self.before.1, &now.1))));
        match other {
            None => Ok(()),
            Some(d) => Err(format!(
                "a pass before changes `{}`",
                name(cx, d.0 as usize)
            )),
        }
    }
}

/// What definition `i` is called.
pub(crate) fn name(cx: &Ctx, i: usize) -> String {
    named(&cx.info[i]).to_string()
}

/// [`name`], of the record itself.
pub(crate) fn named<'i>(info: &'i crate::defs::DefInfo) -> &'i str {
    match info {
        crate::defs::DefInfo::Fn(f) => &f.name,
        crate::defs::DefInfo::Global(g) => &g.name,
        crate::defs::DefInfo::Adt(a) => &a.name,
        crate::defs::DefInfo::Enum(e) => &e.name,
        crate::defs::DefInfo::Iface(f) => &f.name,
    }
}

/// What differs between two contexts after the same passes: the first definition or table.
pub(crate) fn differs(a: &Ctx, b: &Ctx) -> Option<String> {
    if a.defs.len() != b.defs.len() {
        return Some("how many definitions there are".into());
    }
    let def = (0..a.defs.len()).find(|&i| holds(a, i as u32) != holds(b, i as u32));
    if let Some(i) = def {
        let text = |cx: &Ctx| match (&cx.defs[i], &cx.info[i]) {
            (Some(crate::hir::Def::Fn(f)), crate::defs::DefInfo::Fn(info)) => {
                format!("{f:?} {:?} {:?}", info.params, info.soft_moves)
            }
            _ => String::new(),
        };
        let (x, y) = (text(a), text(b));
        let (x, y) = crate::program::around_difference(&x, &y);
        return Some(format!("`{}`: …{x}… and …{y}…", name(a, i)));
    }
    let tables = contents_of_all(a).into_iter().zip(contents_of_all(b));
    let table = tables
        .filter(|(x, _)| x.0 != "kept_fns")
        .find(|(x, y)| x != y);
    if let Some((x, _)) = table {
        return Some(format!("`{}`", x.0));
    }
    let (x, y) = (&a.kept_fns, &b.kept_fns);
    let same = x.on == y.on
        && x.forced == y.forced
        && x.parents == y.parents
        && x.closure_free == y.closure_free;
    (!same).then(|| "`kept_fns`".into())
}
