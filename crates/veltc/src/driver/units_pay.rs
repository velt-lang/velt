//! Whether a build or a `velt check` costs less from std's unit on disk than whole. It is told
//! before anything is checked, from the program's load and from how the last build of the same
//! program went: a check that began one way is never begun again the other way for it.
//!
//! - What the unit saves is the check of the std the program reaches: less than reading the unit
//!   takes in a program that loads little of std. A build lowers too, and one without `async` code
//!   ([`runs_tasks`]) costs less whole however large it is (#5249). And nothing in one it can't
//!   serve. ([`little`])
//! - A check that starts over reads the unit again each time, while a whole check keeps what it
//!   knows of std's bodies. From [`MOST_ROUNDS`] rounds on it costs more by the unit, whatever the
//!   program's size, and only a check tells how many it takes: a build leaves a [`Note`] in the
//!   build cache for the next one.
//!   A `velt check` keeps to the unit while it takes up to twice the rounds of a whole one
//!   ([`checks`]).
//! - With no note, a large program ([`LARGE_PROGRAM`]) is built whole once, as it has the most to
//!   lose.
//!
//! The two ways load std differently, so which it is to be is guessed before the load: by the note,
//! else by the root file's text ([`names_much`]). A program guessed wrong is loaded twice, once: the
//! note tells the next build.
//!
//! Measured on #7066. `VELT_UNITS=always` and `VELT_UNITS=2` ask none of it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use velt_loader::Loaded;

use super::{all_std, BuildOptions, CheckScope, Session};

mod checks;
use checks::Checks;

/// How many of std's modules a program with `async` code loads at least for the unit to save a build
/// more than reading it takes.
const FEW_STD_MODULES: usize = 230;

/// The same for a check of any program. Of fifteen with 183 modules (what every one loads) to 716,
/// those with up to 299 cost up to 1.9 times as much from the unit, those with 331 and more the same
/// or less.
const FEW_FOR_CHECK: usize = 320;

/// The most rounds the check of a build takes by the unit for less than whole. More careful than it
/// need be: a build after an edit of `bench/compile/scale/ui.py --settled` (6 rounds both ways) costs
/// 0.8 % more by the unit with 24 components, 2.4 % less with 12 and 6.7 % less with 3.
const MOST_ROUNDS: usize = 3;

/// How many whole builds after one by the unit that took too many rounds the unit is tried again.
const TRY_AGAIN: usize = 20;

/// The bytes of a program's own source, without its packages', above which its first build is whole.
const LARGE_PROGRAM: usize = 40_000;

/// Does a build or check of `loaded` in `scope` cost less from std's unit than whole (module docs)?
/// `VELT_UNITS_SAY` tells why not.
pub(super) fn pays(sess: &Session, scope: &CheckScope, note: &Note, loaded: &Loaded) -> bool {
    if all_std::always() {
        return true;
    }
    let std = std_loaded(loaded);
    let size = own_size(sess, loaded);
    let why = if let Some(why) = little(scope, loaded) {
        why
    } else if let Some(why) = note.many_rounds(scope.check_only) {
        why
    } else if note.unknown(scope.check_only) && size > LARGE_PROGRAM {
        let what = if scope.check_only { "check" } else { "build" };
        format!("it has {size} bytes of source and no {what} before")
    } else {
        velt_sema::units_say(format_args!(
            "std's unit costs less for a program with {std} modules of std"
        ));
        return true;
    };
    velt_sema::units_say(format_args!("checked whole, which costs less: {why}"));
    false
}

/// Why a build or check of `loaded` in `scope` that found no unit of std wants none made, if so: it
/// would not start from one. `None` where nobody asks what the unit costs.
pub(super) fn none_wanted(scope: &CheckScope, loaded: &Loaded) -> Option<String> {
    match all_std::always() {
        true => None,
        false => little(scope, loaded),
    }
}

/// The same, by the rounds the `note` has.
pub(super) fn none_wanted_by_rounds(scope: &CheckScope, note: &Note) -> Option<String> {
    match all_std::always() {
        true => None,
        false => note.many_rounds(scope.check_only),
    }
}

/// How many of std's modules `loaded` has. One the program doesn't load is a stub in a load for the
/// unit.
fn std_loaded(loaded: &Loaded) -> usize {
    (loaded.modules.iter())
        .filter(|m| m.is_std && !m.extra)
        .count()
}

/// Do the rounds tell which way the check of `loaded` goes, so that its note is asked?
pub(super) fn asks_rounds(scope: &CheckScope, loaded: &Loaded) -> bool {
    scope.check_only && little(scope, loaded).is_none()
}

/// Why the unit saves less of `loaded` than reading it takes, or can't serve it and it would be
/// checked again, if so.
fn little(scope: &CheckScope, loaded: &Loaded) -> Option<String> {
    if !scope.check_only && !runs_tasks(loaded) {
        return Some("it has no async code".to_string());
    }
    if velt_sema::may_have_error_message_getters(&loaded.modules) {
        return Some("it has `get message()` on a class extending `Error`".to_string());
    }
    let few = match scope.check_only {
        true => FEW_FOR_CHECK,
        false => FEW_STD_MODULES,
    };
    let std = std_loaded(loaded);
    (std < few).then(|| format!("it loads {std} modules of std, fewer than {few}"))
}

/// Is the program to be loaded for std's unit first, or for a whole build (module docs)?
pub(super) fn loads_for_unit(opts: &BuildOptions, scope: &CheckScope, note: &Note) -> bool {
    all_std::always()
        || note.many_rounds(scope.check_only).is_none()
            && note.first.unwrap_or_else(|| names_much(opts, scope))
}

/// Does the text of the program's root file have the word `async` or `await`, and something that
/// brings more of std than every program has: an import or a request, and for a build, which wants
/// less of it, JSON or a `catch`? A server's root file starts it, so it has them.
fn names_much(opts: &BuildOptions, scope: &CheckScope) -> bool {
    let read = || std::fs::read_to_string(&opts.input).ok();
    let text = opts.root_source.clone().or_else(read).unwrap_or_default();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let much = has(&["import", "fetch("]) || !scope.check_only && has(&["JSON", "catch"]);
    has(&["async", "await"]) && much && !has(&["get message("])
}

/// The bytes of the program's own source files.
fn own_size(sess: &Session, loaded: &Loaded) -> usize {
    let own = (loaded.modules.iter()).filter(|m| !m.is_std && m.package.is_none());
    own.map(|m| sess.sm.get(m.file).text().len()).sum()
}

/// The build cache's kind for the notes.
const KIND: &str = "rounds";

/// What the builds of a program leave for its next one, where that tells it something: a file for
/// each root file, one for its builds and one for its checks, `<rounds by the unit> <rounds whole>
/// <whole checks> <first load>` with `-` for what isn't known, and for checks the key of std's unit
/// and what [`Checks`] has. Another edit reads an old one, and one cut short tells something wrong:
/// either costs one build the dearer way. A check of another compiler, or with another std, takes
/// none of [`Checks`] ([`Note::of_std`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Note {
    /// How many rounds the last check by the unit took, while the program is no other since.
    unit: Option<usize>,
    /// How many rounds a whole check of that program took.
    whole: Option<usize>,
    /// How many whole checks of it there were since the one by the unit.
    since: usize,
    /// The load the program wants, for the unit or not, where its text doesn't tell.
    first: Option<bool>,
    /// The key of the unit `checks` tells of.
    std: Option<u64>,
    /// Of the program's checks, which use none of the three first.
    checks: Checks,
}

impl Note {
    /// The note of the program `opts` builds in `scope`; one that says nothing where there is none.
    pub(super) fn of(opts: &BuildOptions, scope: &CheckScope) -> Note {
        let read = || {
            let cache = crate::build_cache::cache()?;
            let path = Note::path(cache, opts, scope.check_only)?;
            let note = Note::parse(&std::fs::read_to_string(&path).ok()?)?;
            cache.used_own(&path);
            Some(note)
        };
        read().unwrap_or_default()
    }

    fn path(
        cache: &velt_build_cache::Cache,
        opts: &BuildOptions,
        check_only: bool,
    ) -> Option<PathBuf> {
        let input = std::fs::canonicalize(&opts.input).ok()?;
        let mut name = velt_build_cache::KeyHasher::new();
        name.part(input.as_os_str().as_encoded_bytes());
        name.part(&[u8::from(check_only)]);
        Some(cache.own_dir(KIND).join(name.finish().hex()))
    }

    fn parse(text: &str) -> Option<Note> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let (&[unit, whole, since, first], checks) = words.split_first_chunk()?;
        let (std, checks) = match checks {
            [] => (None, Checks::default()),
            [std, checks @ ..] => (Some(std.parse().ok()?), Checks::parse(checks)?),
        };
        let rounds = |t: &str| match t {
            "-" => Some(None),
            t => t.parse().ok().map(Some),
        };
        let first = match first {
            "-" => None,
            "unit" => Some(true),
            "whole" => Some(false),
            _ => return None,
        };
        Some(Note {
            unit: rounds(unit)?,
            whole: rounds(whole)?,
            since: since.parse().ok()?,
            first,
            std,
            checks,
        })
    }

    /// The note for checks from the unit of key `std`: what others left of their rounds isn't theirs.
    pub(super) fn of_std(mut self, std: Option<u64>) -> Note {
        if self.std != std {
            (self.std, self.checks) = (std, Checks::default());
        }
        self
    }

    fn text(&self) -> String {
        let rounds = |r: Option<usize>| r.map_or("-".to_string(), |r| r.to_string());
        let first = match self.first {
            None => "-",
            Some(true) => "unit",
            Some(false) => "whole",
        };
        let (unit, whole) = (rounds(self.unit), rounds(self.whole));
        let checks = match self.std {
            Some(std) if self.checks.tells() => format!(" {std} {}", self.checks.text()),
            _ => String::new(),
        };
        format!("{unit} {whole} {} {first}{checks}\n", self.since)
    }

    /// The rounds the unit would take: what it took, else what a whole check did.
    fn rounds(&self) -> Option<usize> {
        self.unit.or(self.whole)
    }

    /// Why the unit takes too many rounds for a check alone, or for a build, if it does.
    fn many_rounds(&self, check_only: bool) -> Option<String> {
        if check_only {
            return self.checks.why_whole();
        }
        let rounds = self.rounds().filter(|&r| r > MOST_ROUNDS)?;
        Some(format!(
            "its last check took {rounds} rounds, more than {MOST_ROUNDS}"
        ))
    }

    /// Is nothing known of the rounds?
    fn unknown(&self, check_only: bool) -> bool {
        match check_only {
            true => self.checks.whole_unknown(),
            false => self.rounds().is_none(),
        }
    }

    /// The note after a build whose check took `rounds`, `by_unit` or whole. The two ways may take
    /// different numbers for one program, so a whole check takes back what one by the unit said only
    /// when it takes fewer than the first whole check after it did: the program is another then. One
    /// whose whole check takes a single round can't show that, so after [`TRY_AGAIN`] whole checks
    /// the unit is asked once more.
    fn after(&self, by_unit: bool, rounds: usize) -> Note {
        let since = self.since + 1;
        let (unit, whole, since) = match (by_unit, self.unit, self.whole) {
            (true, ..) => (Some(rounds), None, 0),
            (false, Some(_), _) if since >= TRY_AGAIN => (None, None, 0),
            (false, Some(unit), None) => (Some(unit), Some(rounds), since),
            (false, Some(unit), Some(before)) if rounds >= before => {
                (Some(unit), Some(before), since)
            }
            (false, ..) => (None, Some(rounds), 0),
        };
        Note {
            unit,
            whole,
            since,
            ..Note::default()
        }
    }
}

/// The rounds of the checks [`apart`] ran.
static APART: AtomicUsize = AtomicUsize::new(0);

/// [`own_rounds`] when the last check started.
static START: AtomicUsize = AtomicUsize::new(0);

/// A check starts. A build may check its program again from the start, when it needs modules of std
/// or generated code its load had not: the rounds of the last check are the program's.
pub(crate) fn check_starts() {
    START.store(own_rounds(), Ordering::Relaxed);
}

/// `f`, a build of another program inside a program's check (a source generator's host), whose
/// rounds are not the program's.
pub(crate) fn apart<T>(f: impl FnOnce() -> T) -> T {
    let before = (velt_sema::check_rounds(), APART.load(Ordering::Relaxed));
    let start = START.load(Ordering::Relaxed);
    let made = f();
    START.store(start, Ordering::Relaxed);
    let rounds = velt_sema::check_rounds() - before.0;
    APART.store(before.1 + rounds, Ordering::Relaxed);
    made
}

/// The rounds of this process's checks so far, but those [`apart`].
fn own_rounds() -> usize {
    velt_sema::check_rounds().saturating_sub(APART.load(Ordering::Relaxed))
}

/// Counts the rounds of a check, for the note.
pub(super) struct Rounds {
    check_only: bool,
    note: Note,
    by_unit: bool,
    /// The load alone tells that the program goes whole.
    little: bool,
    /// The root file's text tells the load for the unit.
    guessed: bool,
    /// The program is large, and noted however many rounds it takes.
    large: bool,
}

impl Rounds {
    /// Before the check of `loaded` in `scope`: `None` where nothing asked whether the unit pays.
    pub(super) fn count(
        sess: &Session,
        opts: &BuildOptions,
        scope: &CheckScope,
        loaded: &Loaded,
    ) -> Option<Rounds> {
        // As it was asked before the load.
        let whole = scope.whole.as_deref().unwrap_or(scope);
        let asked = all_std::auto()
            || all_std::by_default(opts, whole)
            || all_std::check_by_default(opts, whole);
        let asked = asked && !all_std::always() && velt_sema::units_kept_any();
        let note = || match scope.check_only {
            true => Note::of(opts, scope).of_std(sess.units_key),
            false => Note::of(opts, scope),
        };
        (asked && !sess.generator_build).then(|| Rounds {
            check_only: scope.check_only,
            note: note(),
            by_unit: scope.units,
            little: little(scope, loaded).is_some(),
            guessed: names_much(opts, scope),
            large: own_size(sess, loaded) > LARGE_PROGRAM,
        })
    }

    /// Notes the rounds since, where the note tells the next build something: too many for the unit,
    /// those of a large program, or a load the root file's text doesn't tell. Another note goes. One
    /// that can't be written is no matter: the next build goes by its load alone.
    pub(super) fn note(self, opts: &BuildOptions) {
        let rounds = own_rounds().saturating_sub(START.load(Ordering::Relaxed));
        velt_sema::units_say(format_args!("the check took {rounds} rounds"));
        let Some(cache) = crate::build_cache::cache() else {
            return;
        };
        let Some(path) = Note::path(cache, opts, self.check_only) else {
            return;
        };
        let mut note = match self.check_only {
            false => self.note.after(self.by_unit, rounds),
            // The unit isn't asked, so the check tells nothing of the two ways.
            true if self.little => Note {
                first: None,
                ..self.note.clone()
            },
            true => Note {
                std: self.note.std,
                checks: self.note.checks.after(self.by_unit, rounds),
                ..Note::default()
            },
        };
        if (self.by_unit || self.little) && self.guessed != self.by_unit {
            note.first = Some(self.by_unit);
        }
        if note == self.note {
            return;
        }
        let tells = match self.check_only {
            true => note.checks.tells() && note.std.is_some(),
            false => note.many_rounds(false).is_some() || self.large && !self.little,
        };
        if !tells && note.first.is_none() {
            let _ = std::fs::remove_file(&path);
        } else if cache.own_dir_for_write(KIND).is_ok() {
            let _ = std::fs::write(&path, note.text());
        }
    }
}

/// Does code outside std have an `async` function? (An `await` is in one: a module with a top-level
/// `await` is parsed into an `async` main.) Such a program runs on the executor, whose part of std
/// is what a build saves by the unit. One without is built sooner with only the std it reaches
/// checked, however large it is (measured on #5249).
pub(super) fn runs_tasks(loaded: &Loaded) -> bool {
    use velt_syntax::ast;
    struct Tasks(bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Tasks {
        fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
            self.0 |= sig.is_async;
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            self.0 |= matches!(e.kind, ast::ExprKind::Arrow { is_async: true, .. });
        }
    }
    (loaded.modules.iter().filter(|m| !m.is_std)).any(|m| {
        let mut tasks = Tasks(false);
        velt_syntax::visit::walk_module(&m.ast, &mut tasks);
        tasks.0
    })
}

#[cfg(test)]
mod tests {
    use super::{Checks, Note, MOST_ROUNDS, TRY_AGAIN};

    /// The rounds that keep the next build from the unit.
    fn over(note: Note) -> Option<usize> {
        let over = note.rounds().filter(|&r| r > MOST_ROUNDS);
        assert_eq!(over.is_some(), note.many_rounds(false).is_some());
        over
    }

    fn after(steps: &[(bool, usize)]) -> Note {
        let start = Note::default();
        (steps.iter()).fold(start, |n, &(by_unit, rounds)| n.after(by_unit, rounds))
    }

    #[test]
    fn a_whole_check_takes_back_what_the_unit_s_said_only_of_another_program() {
        // Four rounds by the unit, three whole: whole from then on.
        assert_eq!(over(after(&[(true, 4)])), Some(4));
        assert_eq!(over(after(&[(true, 4), (false, 3)])), Some(4));
        assert_eq!(over(after(&[(true, 4), (false, 3), (false, 3)])), Some(4));
        // An edit takes the rounds away.
        assert_eq!(over(after(&[(true, 4), (false, 3), (false, 1)])), None);
        // Known from whole checks alone.
        assert_eq!(over(after(&[(false, 5)])), Some(5));
        assert_eq!(over(after(&[(false, 5), (false, 2)])), None);
        assert_eq!(over(after(&[(false, 5), (false, 2), (true, 6)])), Some(6));
    }

    #[test]
    fn the_unit_is_tried_again_after_some_whole_checks() {
        let steps = |whole: usize| [vec![(true, 4)], vec![(false, 1); whole]].concat();
        assert_eq!(over(after(&steps(TRY_AGAIN - 1))), Some(4));
        let again = after(&steps(TRY_AGAIN));
        assert_eq!(again.rounds(), None);
        // As many again when nothing changed.
        assert_eq!(over(again.after(true, 4).after(false, 1)), Some(4));
    }

    /// Builds have a rule of their own: more than three rounds by the unit are too many whatever a
    /// whole check takes, and the unit is tried again after 20 whole ones, each time.
    #[test]
    fn which_way_a_build_goes_is_not_of_the_checks_rule() {
        let by_unit = |whole: usize, unit: usize| -> Vec<usize> {
            let mut note = Note::default();
            let goes = |k: &usize| {
                let goes = note.many_rounds(false).is_none();
                note = note.after(goes, if goes { unit } else { whole });
                assert_eq!((note.std, &note.checks), (None, &Checks::default()), "{k}");
                goes
            };
            (0..50).filter(goes).collect()
        };
        for few in [(1, 1), (1, 3), (3, 3)] {
            assert_eq!(by_unit(few.0, few.1).len(), 50, "{few:?}");
        }
        for many in [(1, 4), (3, 4), (6, 6), (4, 13)] {
            assert_eq!(by_unit(many.0, many.1), [0, 21, 42], "{many:?}");
        }
    }

    /// What a check left of its rounds is of one compiler and one std.
    #[test]
    fn a_check_of_another_std_takes_no_rounds_from_the_note() {
        let note = Note {
            std: Some(8),
            checks: Checks::default().after(true, 4),
            ..Note::default()
        };
        let read = Note::parse(&note.text()).unwrap();
        assert_eq!(read, note);
        assert!(read.clone().of_std(Some(8)).many_rounds(true).is_some());
        for other in [Some(9), None] {
            assert!(read.clone().of_std(other).many_rounds(true).is_none());
        }
    }

    #[test]
    fn a_note_reads_back_and_a_damaged_one_is_none() {
        for first in [None, Some(true), Some(false)] {
            let note = Note {
                unit: Some(12),
                whole: None,
                since: 3,
                first,
                ..Note::default()
            };
            assert_eq!(Note::parse(&note.text()), Some(note));
        }
        for text in [
            "",
            "4",
            "4 3",
            "4 x 0 -",
            "4 3 0 later",
            "4 3 - -",
            "4 3 0 - -",
            "4 3 0 - 7 1 2 3",
        ] {
            assert_eq!(Note::parse(text), None, "{text}");
        }
    }
}
