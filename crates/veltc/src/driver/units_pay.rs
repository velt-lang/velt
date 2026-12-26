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
//!   A `velt check` keeps to the unit only while it takes one ([`MOST_CHECK_ROUNDS`]), and asks
//!   the unit again after a while, as its whole checks don't tell when it would ([`TRY_AGAIN`]).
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

/// How many of std's modules a program with `async` code loads at least for the unit to save a build
/// more than reading it takes.
const FEW_STD_MODULES: usize = 230;

/// The same for a check of any program. Of fifteen with 183 modules (what every one loads) to 716,
/// those with up to 299 cost up to 1.9 times as much from the unit, those with 331 and more the same
/// or less.
const FEW_FOR_CHECK: usize = 320;

/// The most rounds a check takes by the unit for less than whole. More careful than it need be since
/// the element flow and the constructors' check ask less of the unit: a build after an edit of a user
/// interface (`bench/compile/scale/ui.py --settled`, 6 rounds both ways) costs 0.8 % more by the
/// unit with 24 components, 2.4 % less with 12 and 6.7 % less with 3.
const MOST_ROUNDS: usize = 3;

/// The same for a `velt check`, whose whole one knows what std's functions throw from a table. Of
/// twelve programs with that table made, those whose check by the unit takes a round more than whole,
/// or several, cost 20 to 180 % more by it; those of as many, 3 to 7, cost 5 to 8 % less, for half
/// as much memory again.
const MOST_CHECK_ROUNDS: usize = 1;

/// How many whole builds after one by the unit that took too many rounds the unit is tried again.
/// For checks the most: the first try comes after [`TRY_CHECK_AGAIN`], and each that takes too many
/// rounds again makes the pause to the next twice as long.
const TRY_AGAIN: usize = 20;

/// The same for the first try of a `velt check`. One that an edit takes from one round to two and
/// the next edit back costs 1,167 M instructions whole and 525 M by the unit; a fixed pause as short
/// would cost one that always takes more a try in every fourth check.
const TRY_CHECK_AGAIN: usize = 3;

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
    } else if let Some(rounds) = note.many_rounds(scope.check_only) {
        let most = most_rounds(scope.check_only);
        format!("its last check took {rounds} rounds, more than {most}")
    } else if note.rounds().is_none() && !note.try_again() && size > LARGE_PROGRAM {
        format!("it has {size} bytes of source and no build before")
    } else {
        velt_sema::units_say(format_args!(
            "std's unit costs less for a program with {std} modules of std"
        ));
        return true;
    };
    velt_sema::units_say(format_args!("checked whole, which costs less: {why}"));
    false
}

/// The most rounds by the unit for a check alone, or for a build.
fn most_rounds(check_only: bool) -> usize {
    match check_only {
        true => MOST_CHECK_ROUNDS,
        false => MOST_ROUNDS,
    }
}

/// How many of std's modules `loaded` has. One the program doesn't load is a stub in a load for the
/// unit.
fn std_loaded(loaded: &Loaded) -> usize {
    (loaded.modules.iter())
        .filter(|m| m.is_std && !m.extra)
        .count()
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
/// <whole checks> <pause> <first load>` with `-` for what isn't known. Another edit or compiler reads an
/// old one, and one cut short tells something wrong: either costs one build the dearer way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Note {
    /// How many rounds the last check by the unit took, while the program is no other since.
    unit: Option<usize>,
    /// How many rounds a whole check of that program took.
    whole: Option<usize>,
    /// How many whole checks of it there were since the one by the unit.
    since: usize,
    /// How many there are to be before the unit is tried again; 0 while its last check by the unit
    /// took few enough rounds, or none was made.
    pause: usize,
    /// The load the program wants, for the unit or not, where its text doesn't tell.
    first: Option<bool>,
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
        let [unit, whole, since, pause, first] = text.split_whitespace().collect::<Vec<_>>()[..]
        else {
            return None;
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
            pause: pause.parse().ok()?,
            first,
        })
    }

    fn text(&self) -> String {
        let rounds = |r: Option<usize>| r.map_or("-".to_string(), |r| r.to_string());
        let first = match self.first {
            None => "-",
            Some(true) => "unit",
            Some(false) => "whole",
        };
        let (unit, whole) = (rounds(self.unit), rounds(self.whole));
        format!("{unit} {whole} {} {} {first}\n", self.since, self.pause)
    }

    /// The rounds the unit would take: what it took, else what a whole check did.
    fn rounds(&self) -> Option<usize> {
        self.unit.or(self.whole)
    }

    /// [`Self::rounds`], when they are too many for the unit.
    fn many_rounds(&self, check_only: bool) -> Option<usize> {
        self.rounds().filter(|&r| r > most_rounds(check_only))
    }

    /// Is the unit to be tried, as there were enough whole checks since the last time?
    fn try_again(&self) -> bool {
        self.pause > 0 && self.rounds().is_none()
    }

    /// The note after a check that took `rounds`, `by_unit` or whole. The two ways may take
    /// different numbers for one program, so a whole check takes back what one by the unit said only
    /// when it takes fewer than the first whole check after it did: the program is another then. One
    /// whose whole check takes no fewer, as it took a single round before, can't show that, so after
    /// a pause the unit is asked once more. A check asks it too when only whole checks tell of the
    /// rounds, since one by the unit may take fewer.
    fn after(&self, check_only: bool, by_unit: bool, rounds: usize) -> Note {
        let many = rounds > most_rounds(check_only);
        if by_unit {
            return Note {
                unit: Some(rounds),
                whole: None,
                since: 0,
                pause: if many { self.longer(check_only) } else { 0 },
                first: None,
            };
        }
        let since = self.since + 1;
        let known = self.unit.is_some_and(|r| r > most_rounds(check_only));
        let pause = match self.pause {
            0 => first_pause(check_only),
            p => p,
        };
        let (unit, whole, since) = match (self.unit, self.whole) {
            (Some(_), Some(before)) if rounds < before => (None, Some(rounds), 0),
            (unit, _) if since >= pause && (known || check_only && unit.is_none() && many) => {
                return Note {
                    pause,
                    ..Note::default()
                };
            }
            (Some(unit), before) => (Some(unit), before.or(Some(rounds)), since),
            (None, _) => (None, Some(rounds), if many { since } else { 0 }),
        };
        Note {
            unit,
            whole,
            since,
            pause: self.pause,
            first: None,
        }
    }

    /// The pause after one more check by the unit that took too many rounds.
    fn longer(&self, check_only: bool) -> usize {
        match self.pause {
            0 => first_pause(check_only),
            p => (2 * p).min(TRY_AGAIN),
        }
    }
}

/// How many whole checks, or builds, there are before the unit is tried the first time again.
fn first_pause(check_only: bool) -> usize {
    match check_only {
        true => TRY_CHECK_AGAIN,
        false => TRY_AGAIN,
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
        (asked && !sess.generator_build).then(|| Rounds {
            check_only: scope.check_only,
            note: Note::of(opts, scope),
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
        let mut note = self.note.after(self.check_only, self.by_unit, rounds);
        if (self.by_unit || self.little) && self.guessed != self.by_unit {
            note.first = Some(self.by_unit);
        }
        if note == self.note {
            return;
        }
        let tells = note.many_rounds(self.check_only).is_some()
            || note.pause > 0
            || self.large && !self.little;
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
    use super::{most_rounds, Note, TRY_AGAIN};

    fn after(steps: &[(bool, usize)]) -> Note {
        let start = Note::default();
        (steps.iter()).fold(start, |n, &(by_unit, rounds)| {
            n.after(false, by_unit, rounds)
        })
    }

    /// After which of `n` checks of a program the unit is taken for the next one, when it takes
    /// `unit(k)` rounds by the unit in check `k` and one whole.
    fn by_unit(n: usize, unit: impl Fn(usize) -> usize) -> Vec<usize> {
        let mut note = Note::default();
        let mut taken = vec![];
        for k in 0..n {
            let goes = note.many_rounds(true).is_none();
            if goes {
                taken.push(k);
            }
            note = note.after(true, goes, if goes { unit(k) } else { 1 });
        }
        taken
    }

    #[test]
    fn a_whole_check_takes_back_what_the_unit_s_said_only_of_another_program() {
        // Four rounds by the unit, three whole: whole from then on.
        assert_eq!(after(&[(true, 4)]).many_rounds(false), Some(4));
        assert_eq!(after(&[(true, 4), (false, 3)]).many_rounds(false), Some(4));
        assert_eq!(
            after(&[(true, 4), (false, 3), (false, 3)]).many_rounds(false),
            Some(4)
        );
        // An edit takes the rounds away.
        assert_eq!(
            after(&[(true, 4), (false, 3), (false, 1)]).many_rounds(false),
            None
        );
        // Known from whole checks alone.
        assert_eq!(after(&[(false, 5)]).many_rounds(false), Some(5));
        assert_eq!(after(&[(false, 5), (false, 2)]).many_rounds(false), None);
        assert_eq!(
            after(&[(false, 5), (false, 2), (true, 6)]).many_rounds(false),
            Some(6)
        );
    }

    #[test]
    fn the_unit_is_tried_again_after_some_whole_checks() {
        let steps = |whole: usize| [vec![(true, 4)], vec![(false, 1); whole]].concat();
        assert_eq!(after(&steps(TRY_AGAIN - 1)).many_rounds(false), Some(4));
        let again = after(&steps(TRY_AGAIN));
        assert_eq!(again.rounds(), None);
        // As many again when nothing changed.
        assert_eq!(
            (again.after(false, true, 4).after(false, false, 1)).many_rounds(false),
            Some(4)
        );
    }

    #[test]
    fn a_check_of_many_rounds_tries_the_unit_after_a_pause_that_grows() {
        // Whole for 3 checks after the first, then 6, 12, 20 and 20 again.
        assert_eq!(by_unit(70, |_| 2), [0, 4, 11, 24, 45, 66]);
        // Two rounds in the first check alone: by the unit again after 3 whole ones.
        assert_eq!(by_unit(8, |k| if k == 0 { 2 } else { 1 }), [0, 4, 5, 6, 7]);
        // One round sets the pause back: two in checks 0 and 5.
        let twice = by_unit(12, |k| if k == 0 || k == 5 { 2 } else { 1 });
        assert_eq!(twice, [0, 4, 5, 9, 10, 11]);
    }

    /// Rounds that only whole checks told of say nothing of those by the unit.
    #[test]
    fn a_check_known_from_whole_ones_alone_tries_the_unit_too() {
        let whole = |n: usize| (0..n).fold(Note::default(), |note, _| note.after(true, false, 2));
        assert_eq!(whole(2).many_rounds(true), Some(2));
        assert_eq!(whole(3).many_rounds(true), None);
        // A large program too, whose first check is whole as nothing is known of it.
        assert!(whole(3).try_again() && !Note::default().try_again());
        // A build of as many rounds as the unit is taken for asks nothing.
        let built = (0..30).fold(Note::default(), |n, _| {
            n.after(false, false, most_rounds(false))
        });
        assert!(!built.try_again());
    }

    #[test]
    fn a_note_reads_back_and_a_damaged_one_is_none() {
        for first in [None, Some(true), Some(false)] {
            let note = Note {
                unit: Some(12),
                whole: None,
                since: 3,
                pause: 6,
                first,
            };
            assert_eq!(Note::parse(&note.text()), Some(note));
        }
        for text in [
            "",
            "4",
            "4 3",
            "4 3 0 -",
            "4 x 0 3 -",
            "4 3 0 3 later",
            "4 3 - 3 -",
            "4 3 0 - -",
            "4 3 0 3 - -",
        ] {
            assert_eq!(Note::parse(text), None, "{text}");
        }
    }
}
