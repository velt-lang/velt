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
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::ctx::{Ctx, DefTable};
use crate::hir::DefId;
use crate::ownership::again::Kept;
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

/// What the check at hand is to do with the answers of its passes.
#[derive(Clone, Default)]
pub(crate) enum Asked<'m> {
    #[default]
    Nothing,
    /// Keep them, and stop after the last pass that does, or as soon as somebody waits. How many types
    /// the kept context has.
    Keep(usize, Waiting),
    /// Somebody waited.
    Stopped,
    /// They were kept; `None` where no reload can go by them.
    Kept(Option<Rc<Rules<'m>>>),
    /// The functions were edited since: go by the answers where they hold.
    By(Rc<Rules<'m>>, Vec<DefId>),
}

/// Set when somebody waits for the thread that makes the answers: a save came.
pub type Waiting = Arc<AtomicBool>;

impl Asked<'_> {
    /// Is the check over: it was for the answers, and they are kept, or somebody waits? Asked between
    /// passes.
    pub(crate) fn over(&mut self) -> bool {
        if matches!(self, Asked::Keep(_, waiting) if waiting.load(Ordering::Relaxed)) {
            *self = Asked::Stopped;
        }
        matches!(self, Asked::Kept(_) | Asked::Stopped)
    }
}

/// The answers of a kept check's passes.
pub(crate) struct Rules<'m> {
    /// What the passes before had written of the definitions' bodies and records.
    before: (Written, Written),
    /// The tables as the inference found them, where the short ways are compared ([`checks`]).
    tables: Vec<(&'static str, u64)>,
    modes: Kept<'m>,
}

/// The entries of a table that were written, each as a number for what it holds.
type Written = FxHashMap<u32, u64>;

/// The entries of `table` written since the kept context, which shares it, but for those `leave` says.
fn written<T: Codec>(table: &DefTable<T>, leave: impl Fn(u32) -> bool) -> Written {
    let own = table.shared_len() as u32..table.len() as u32;
    (table.wrote().0.iter().copied().chain(own))
        .filter(|i| !leave(*i))
        .map(|i| (i, content_of(&table[i as usize])))
        .collect()
}

/// The first entry of `table` that isn't in `now` as it was in `was`, but for those `leave` says; one
/// that is in one of them alone is in the other as the kept context has it.
fn other<T: Codec>(
    table: &DefTable<T>,
    (was, now): (&Written, &Written),
    leave: impl Fn(u32) -> bool,
) -> Option<u32> {
    let as_kept = |i: &u32| table.shared(*i as usize).map(content_of);
    let differs = |i: &&u32| {
        let of = |w: &Written| w.get(*i).copied().or_else(|| as_kept(i));
        !leave(**i) && of(was) != of(now)
    };
    was.keys().chain(now.keys()).find(differs).copied()
}

/// The answers of the passes over `cx`, a copy of a kept context: `Some(None)` where no reload can go
/// by them, `None` where somebody came to wait.
pub(crate) fn of(mut cx: Ctx<'static>, waiting: &Waiting) -> Option<Option<Rc<Rules<'static>>>> {
    cx.stack_base = crate::stack_address();
    let types = cx.ty.table.len();
    // As a reload begins (`kept_reload::reanalyze`).
    let kept = cx.for_reload.kept_demand.take();
    if kept.is_some_and(|k| k != crate::demanded(&mut cx)) {
        return Some(None);
    }
    if crate::analysis::before_generated_differs(&mut cx) {
        return Some(None);
    }
    cx.rules = Asked::Keep(types, waiting.clone());
    if !cx.rules.over() {
        crate::analyze_after_phase(&mut cx);
    }
    match std::mem::take(&mut cx.rules) {
        Asked::Kept(rules) => Some(rules),
        Asked::Stopped => None,
        _ => Some(None),
    }
}

fn holds(cx: &Ctx, d: u32) -> (u64, u64) {
    let i = d as usize;
    (content_of(&cx.defs[i]), content_of(&cx.info[i]))
}

/// `ownership::infer_modes`, by the answers kept where they hold.
pub(crate) fn infer_modes(cx: &mut Ctx) {
    match std::mem::take(&mut cx.rules) {
        Asked::Keep(types, waiting) => {
            let before = (written(&cx.defs, |_| false), written(&cx.info, |_| false));
            let tables = tables(cx);
            let waits = || waiting.load(Ordering::Relaxed);
            let kept = Kept::of(cx, types, &waits);
            cx.rules = match waits() {
                true => Asked::Stopped,
                false => Asked::Kept(kept.map(|modes| {
                    Rc::new(Rules {
                        before,
                        tables,
                        modes,
                    })
                })),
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
            if let Err(why) = done {
                crate::timings::whole_again(&why);
                return crate::ownership::infer_modes(cx);
            }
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
        }
        Asked::Nothing | Asked::Kept(_) | Asked::Stopped => crate::ownership::infer_modes(cx),
    }
}

/// Is every short way compared with the whole one (module docs)?
fn checks() -> bool {
    cfg!(debug_assertions) || std::env::var_os("VELT_RELOAD_CHECK").is_some()
}

/// The tables an edit was seen to change before the inference, which goes by none of them: not what
/// they hold, or only for the functions edited (`fn_values`, whose functions are compared, and
/// `fn_defs`, which no edit adds to that makes no definition), or only to add to them (`diags`). Of `scopes`,
/// which an import's names change (`crate::kept_imports`), it asks whether a module is std's.
const UNREAD: [&str; 25] = [
    "adapter_uses",
    "any_thread_callbacks",
    "c_thunks",
    "closure_changes",
    "closure_counts",
    "def_spans",
    "diags",
    "fn_defs",
    "fn_shapes",
    "fn_sites",
    "fn_values",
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
    "scopes",
    "tested_reads",
    "throwing_ops",
    "union_written",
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
    /// Did the passes before leave every function but the `edited` ones as they left it for the kept
    /// check?
    fn others_as_before(&self, cx: &Ctx<'m>, edited: &[DefId]) -> Result<(), String> {
        if !self.modes.as_many(cx) {
            return Err("other definitions or types".into());
        }
        let edited = self.modes.edited(cx, edited);
        let leave = |d: u32| self.modes.within(DefId(d), &edited);
        let now = (written(&cx.defs, leave), written(&cx.info, leave));
        let other = other(&cx.defs, (&self.before.0, &now.0), leave)
            .or_else(|| other(&cx.info, (&self.before.1, &now.1), leave));
        match other {
            None => Ok(()),
            Some(d) => Err(format!("a pass before changes `{}`", name(cx, d as usize))),
        }
    }
}

/// What definition `i` is called.
fn name(cx: &Ctx, i: usize) -> String {
    match &cx.info[i] {
        crate::defs::DefInfo::Fn(f) => f.name.clone(),
        crate::defs::DefInfo::Global(g) => g.name.clone(),
        crate::defs::DefInfo::Adt(a) => a.name.clone(),
        crate::defs::DefInfo::Enum(e) => e.name.clone(),
        crate::defs::DefInfo::Iface(f) => f.name.clone(),
    }
}

/// What differs between two contexts after the same passes: the first definition or table.
fn differs(a: &Ctx, b: &Ctx) -> Option<String> {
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
