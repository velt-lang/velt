//! A check that starts from what the check before it ended with (#7066, step A of the kept check):
//! the facts its last round began with, which the rounds before had found one after the other. Still
//! behind a switch: `VELT_START_SAVE=<file>` writes them, `VELT_START_FROM=<file>` starts with them
//! where the program is the one before but for places and texts ([`same`]): then a cold check finds
//! the same facts. Where only bodies changed ([`same::outside`]) it starts with them too, and stands
//! by them once the bodies are checked, if each says to the rest of the program what it said before
//! ([`says`]) and the check ends without an error ([`Doubt`]). After any other edit, and where it
//! doesn't, the check starts cold. `VELT_START_ANY=1` starts with them after any edit,
//! `VELT_START_KINDS` with some kinds only: to measure and to compare.
//!
//! The facts name places of the sources, and an edit moves every place after it in its file. So the
//! texts of the program's files are kept beside them, and each place is moved as it is read back
//! ([`moves`]). One that the edit changed is nowhere any more: what was found there is dropped, and
//! the check finds it again, by a round at most. Files go by the modules' paths.

mod compare;
mod moves;
mod same;
mod says;

use std::cell::RefCell;
use std::sync::Mutex;

use velt_common::{Diagnostic, FileId};

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::throws::any_missed::Missed;
use crate::throws::FnTypeSeeds;
use crate::union_views::Families;
use crate::units::codec::{Codec, Reader, Writer};
use crate::SourceModule;
use compare::{Now, Said};
use says::Says;

pub(crate) use moves::{Moves, GONE};

type Begun = (Assumed, FnTypeSeeds, Families);

/// What the rounds found on the way that the last one says in a warning (`rounds::run`): the `catch`
/// that misses errors no longer followed, and where the inference hit its limit.
type End = (Option<Missed>, Option<Diagnostic>);

/// The facts of a file.
#[derive(Clone)]
pub(crate) struct Facts {
    pub(crate) begun: Begun,
    pub(crate) end: End,
}

/// What else than was said may be.
#[derive(Clone, Copy, PartialEq, Eq)]
enum More {
    None,
    /// What only adds ([`Now::More`]).
    Adds,
    All,
}

impl More {
    /// With the facts `f` found before. Each of them stands while its reason does, but
    /// - a view of an object is refused for a write anywhere, and so on ([`Now::Against`]);
    /// - what follows the first use of something, or its place, may follow another then;
    /// - a check that gave something up did so for an error that came first.
    fn after(f: &Facts) -> More {
        match f.begun.0.stands_besides() {
            // The rounds that find families of union views are few (`rounds::VIEW_ROUNDS`).
            _ if !f.begun.2.is_empty() => More::None,
            None => More::None,
            Some(true) => More::All,
            Some(false) => More::Adds,
        }
    }
}

/// A check that started from the facts though bodies changed.
enum Doubt {
    /// The bodies aren't checked yet: what they said, and whether they may say more, with what may
    /// take away too.
    Open(Said, More),
    /// They say the same.
    Stands,
    /// They don't: the check is to start cold.
    Gone,
}

/// The sources of the check on this thread: each file with its module's path, whether it is std's,
/// and its text (std's has none: the file is only read by the same std).
type Sources = Vec<(FileId, String, bool, String)>;

/// Those of the check about to run: the driver gives them, the check runs on a thread of its own.
static SOURCES: Mutex<Sources> = Mutex::new(Vec::new());

thread_local! {
    static LAST: RefCell<Option<Begun>> = const { RefCell::new(None) };
    static END: RefCell<End> = const { RefCell::new((None, None)) };
    /// What the bodies of the round that runs say, and those of a check that ended without an error.
    static SAID: RefCell<(Option<Says>, Option<Said>)> = const { RefCell::new((None, None)) };
    static DOUBT: RefCell<Option<Doubt>> = const { RefCell::new(None) };
    /// The facts read for the check, until its rounds take them.
    static READ: RefCell<Option<Facts>> = const { RefCell::new(None) };
}

fn sources() -> std::sync::MutexGuard<'static, Sources> {
    SOURCES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Is a file of facts written or read?
pub fn wanted() -> bool {
    std::env::var_os("VELT_START_SAVE").is_some() || std::env::var_os("VELT_START_FROM").is_some()
}

/// A check of `modules` is about to run. `text`: a file's.
pub fn begin(modules: &[SourceModule], text: &dyn Fn(FileId) -> Option<String>) {
    let now = (modules.iter())
        .map(|m| {
            let text = if m.is_std { None } else { text(m.file) };
            (m.file, m.path.clone(), m.is_std, text.unwrap_or_default())
        })
        .collect();
    *sources() = now;
}

/// What the round about to run starts with.
pub(crate) fn note(a: &Assumed, s: &FnTypeSeeds, v: &Families) {
    if std::env::var_os("VELT_START_SAVE").is_some() {
        LAST.with(|l| *l.borrow_mut() = Some((a.clone(), s.clone(), v.clone())));
    }
}

/// The rounds ended: what they say in the end.
pub(crate) fn note_end(cx: &Ctx, missed: &Option<Missed>, at_limit: &Option<Diagnostic>) {
    if std::env::var_os("VELT_START_SAVE").is_some() {
        END.with(|l| *l.borrow_mut() = (missed.clone(), at_limit.clone()));
        // A check that hit a limit found less than there is: which, an edit may change.
        let whole = missed.is_none() && at_limit.is_none();
        SAID.with(|s| {
            let says = s.borrow_mut().0.take().filter(|_| whole);
            s.borrow_mut().1 = says.map(|s| s.done(cx));
        });
    }
}

/// The check ended without an error: writes what its last round started with.
pub(crate) fn save() {
    let Some(path) = std::env::var_os("VELT_START_SAVE") else {
        return;
    };
    let Some((a, s, v)) = LAST.with(|l| l.borrow_mut().take()) else {
        return;
    };
    let mut w = Writer::new();
    a.enc(&mut w);
    s.enc(&mut w);
    v.enc(&mut w);
    let (missed, at_limit) = END.with(|l| l.take());
    missed.enc(&mut w);
    at_limit.enc(&mut w);
    SAID.with(|s| s.take()).1.enc(&mut w);
    let (bytes, files) = w.finish();
    let mut head = Writer::new();
    let sources = sources();
    let entry = |s: &(FileId, String, bool, String)| (s.1.clone(), s.2, s.3.clone());
    let mut table: Vec<(String, bool, String)> = (files.iter())
        .map(|f| {
            // A file the check loaded itself: not found again, so what is in it is dropped.
            let none = (String::new(), false, String::new());
            sources.iter().find(|s| s.0 == *f).map_or(none, entry)
        })
        .collect();
    // The program's other files, for `same`.
    let rest = sources.iter().filter(|s| !s.2 && !files.contains(&s.0));
    table.extend(rest.map(entry));
    drop(sources);
    table.enc(&mut head);
    let (head, _) = head.finish();
    let mut out = (head.len() as u32).to_le_bytes().to_vec();
    out.extend(head);
    out.extend(bytes);
    let _ = std::fs::write(path, out);
}

fn wants(kind: &str) -> bool {
    std::env::var("VELT_START_KINDS").map_or(true, |k| k.split(',').any(|x| x == kind))
}

/// Are the program's files in `table` those of `sources`, their texts the same by `same`?
fn is_same(
    table: &[(String, bool, String)],
    sources: &Sources,
    same: fn(&[&str], &[&str]) -> bool,
) -> bool {
    let was: Vec<_> = table.iter().filter(|f| !f.1 && !f.0.is_empty()).collect();
    let now: Vec<_> = sources.iter().filter(|s| !s.2).collect();
    let texts: Option<Vec<(&str, &str)>> = (was.iter())
        .map(|w| {
            let n = now.iter().find(|n| n.1 == w.0)?;
            Some((w.2.as_str(), n.3.as_str()))
        })
        .collect();
    let (was_len, now_len) = (was.len(), now.len());
    texts.is_some_and(|t| {
        let (was, now): (Vec<_>, Vec<_>) = t.into_iter().unzip();
        was_len == now_len && same(&was, &now)
    })
}

/// The facts of the file asked for, their places moved to those of `sources`.
fn read() -> Option<Facts> {
    let sources = sources();
    let all = std::fs::read(std::env::var_os("VELT_START_FROM")?).ok()?;
    let n = u32::from_le_bytes(all.get(..4)?.try_into().ok()?) as usize;
    let mut head = Reader::new(all.get(4..4 + n)?, &[]);
    let table: Vec<(String, bool, String)> = Codec::dec(&mut head);
    if !head.done() {
        return None;
    }
    let any = std::env::var_os("VELT_START_ANY").is_some();
    let doubt = !any && !is_same(&table, &sources, same::same);
    let more = doubt && !is_same(&table, &sources, same::outside);
    if more && !is_same(&table, &sources, same::more_outside) {
        return None;
    }
    let (mut files, mut moved) = (vec![], vec![]);
    for (path, std, text) in &table {
        let now = sources.iter().find(|s| s.1 == *path && s.2 == *std);
        files.push(now.map_or(GONE, |s| s.0));
        // std's places stay.
        moved.push(match now {
            Some(_) if *std => None,
            Some(s) => Some(Moves::between(text, &s.3)),
            None => Some(Moves::default()),
        });
    }
    let mut r = Reader::new(all.get(4 + n..)?, &files).moving(moved);
    let begun = (
        Assumed::dec(&mut r),
        FnTypeSeeds::dec(&mut r),
        Families::dec(&mut r),
    );
    let end = (Codec::dec(&mut r), Codec::dec(&mut r));
    let said: Option<Said> = Codec::dec(&mut r);
    let facts = Facts { begun, end };
    if !r.done() {
        return None;
    }
    if doubt {
        let may = More::after(&facts);
        if more && may == More::None {
            return None;
        }
        let open = Doubt::Open(said?, may);
        DOUBT.with(|d| *d.borrow_mut() = Some(open));
    }
    crate::timings::mark("mark: started from kept facts");
    Some(facts)
}

/// The facts to start with, of the kinds asked for: for the check about to run.
pub(crate) fn load() -> Option<Facts> {
    DOUBT.with(|d| *d.borrow_mut() = None);
    let facts = read().map(|f| {
        let (a, s, v) = f.begun;
        let s = if wants("throws") {
            s
        } else {
            Default::default()
        };
        let v = if wants("unions") {
            v
        } else {
            Default::default()
        };
        let begun = (a.only(&wants), s, v);
        Facts { begun, end: f.end }
    });
    READ.with(|r| *r.borrow_mut() = facts.clone());
    facts
}

/// Those [`load`] gave, for the rounds of the check.
pub(crate) fn take() -> Option<Facts> {
    READ.with(|r| r.take())
}

fn says_of(cx: &mut Ctx, show: bool) -> (Says, Vec<String>) {
    let sources = sources();
    let texts = same::runs(sources.iter().filter(|s| !s.2).map(|s| s.3.as_str()));
    says::of(cx, &texts, show)
}

/// The bodies of a round are checked: what they say is noted, and compared where the check started
/// from facts in doubt. `VELT_START_SAYS=<file>` writes it, a line per body, to count which edits
/// change it, then the kind of each digest.
pub(crate) fn bodies_checked(cx: &mut Ctx) {
    let shown = std::env::var_os("VELT_START_SAYS");
    let open = DOUBT.with(|d| matches!(*d.borrow(), Some(Doubt::Open(..))));
    if shown.is_none() && !open && std::env::var_os("VELT_START_SAVE").is_none() {
        return;
    }
    let (says, kinds) = says_of(cx, shown.is_some());
    if let Some(path) = shown {
        let mut text = String::new();
        for (name, said) in &says.bodies {
            text.push_str(name);
            (said.iter()).for_each(|s| text.push_str(&format!(" {:x}", s.digest)));
            text.push('\n');
        }
        kinds
            .iter()
            .for_each(|k| text.push_str(&format!("= {k}\n")));
        let _ = std::fs::write(path, text);
    }
    if open {
        let error = cx.diags.iter().any(|d| d.is_error());
        DOUBT.with(|d| {
            let mut d = d.borrow_mut();
            let same = match &*d {
                Some(Doubt::Open(was, more)) => match says.now(was) {
                    Now::Same => true,
                    Now::More => *more != More::None,
                    Now::Against => *more == More::All,
                    Now::Less => false,
                },
                _ => false,
            };
            *d = Some(if same && !error {
                Doubt::Stands
            } else {
                Doubt::Gone
            });
        });
    }
    SAID.with(|s| s.borrow_mut().0 = Some(says));
}

/// Has the check to start cold, now that its bodies are checked? What follows them is left out.
pub(crate) fn gone() -> bool {
    DOUBT.with(|d| matches!(*d.borrow(), Some(Doubt::Gone)))
}

/// The check ended, with an error or not: has it to be made again, cold? With an error, and where
/// nobody asked what the bodies say, unless its facts were sure from the start.
pub(crate) fn ended(error: bool) -> bool {
    match DOUBT.with(|d| d.take()) {
        None => false,
        Some(Doubt::Stands) => error,
        Some(_) => true,
    }
}
