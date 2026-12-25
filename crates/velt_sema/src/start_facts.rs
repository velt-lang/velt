//! A check that starts from what the check before it ended with (#7066, step A of the kept check):
//! the facts its last round began with, which the rounds before had found one after the other. Still
//! behind a switch: `VELT_START_SAVE=<file>` writes them, `VELT_START_FROM=<file>` starts with them
//! (`VELT_START_KINDS`: of some kinds only), and nothing asks yet whether this check would have
//! found each of them.
//!
//! The facts name places of the sources, and an edit moves every place after it in its file. So the
//! texts of the program's files are kept beside them, and each place is moved as it is read back
//! ([`moves`]). One that the edit changed is nowhere any more: what was found there is dropped, and
//! the check finds it again, by a round at most. Files go by the modules' paths.

mod moves;

use std::cell::RefCell;
use std::sync::Mutex;

use velt_common::FileId;

use crate::body::lazy_std::Assumed;
use crate::throws::FnTypeSeeds;
use crate::union_views::Families;
use crate::units::codec::{Codec, Reader, Writer};
use crate::SourceModule;

pub(crate) use moves::{Moves, GONE};

type Facts = (Assumed, FnTypeSeeds, Families);

/// The sources of the check on this thread: each file with its module's path, whether it is std's,
/// and its text (std's has none: the file is only read by the same std).
type Sources = Vec<(FileId, String, bool, String)>;

/// Those of the check about to run: the driver gives them, the check runs on a thread of its own.
static SOURCES: Mutex<Sources> = Mutex::new(Vec::new());

thread_local! {
    static LAST: RefCell<Option<Facts>> = const { RefCell::new(None) };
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

/// Writes what the last round started with.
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
    let (bytes, files) = w.finish();
    let mut head = Writer::new();
    let sources = sources();
    let table: Vec<(String, bool, String)> = (files.iter())
        .map(|f| match sources.iter().find(|s| s.0 == *f) {
            Some((_, path, std, text)) => (path.clone(), *std, text.clone()),
            // A file the check loaded itself: not found again, so what is in it is dropped.
            None => (String::new(), false, String::new()),
        })
        .collect();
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
    let facts = (
        Assumed::dec(&mut r),
        FnTypeSeeds::dec(&mut r),
        Families::dec(&mut r),
    );
    r.done().then_some(facts)
}

/// The facts to start with, of the kinds asked for.
pub(crate) fn load() -> Option<Facts> {
    let (a, s, v) = read()?;
    Some((
        a.only(&wants),
        if wants("throws") {
            s
        } else {
            Default::default()
        },
        if wants("unions") {
            v
        } else {
            Default::default()
        },
    ))
}
