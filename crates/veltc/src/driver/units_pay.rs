//! Whether a build or a `velt check` costs less from std's unit on disk than whole. It is told
//! before anything is checked, from the program's load and from how the last builds of the same
//! program went: a check that began one way is never begun again the other way for it.
//!
//! - What the unit saves is the check of the std the program reaches: less than reading the unit
//!   takes in a program that loads little of std. A build lowers too, and one without `async` code
//!   ([`runs_tasks`]) costs less whole however large it is (#5249). And nothing in one it can't
//!   serve. ([`little`])
//! - A round of a check costs less by the unit than whole, but in some programs a check by the unit
//!   starts over more often, and one with twice the rounds costs more. Only checks tell how many
//!   each way takes: a build leaves a [`Note`] in the build cache for the next one, and a program of
//!   more than [`FEW_ROUNDS`] by the unit is built whole once to compare them.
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

/// Up to how many rounds a check by the unit takes that aren't compared with a whole check's. Of
/// fifteen programs, those of 2 rounds for 1 and 3 for 2 cost 1 to 17 % less by the unit, those of
/// as many both ways, up to 7, 26 to 40 %, those of 4 and 5 for 2 from 4 % less to 14 % more.
const FEW_ROUNDS: usize = 3;

/// How many whole checks after one by the unit that took too many rounds the unit is tried again.
const TRY_AGAIN: usize = 20;

/// Does a build of `loaded` cost less from std's unit than whole (module docs)? `VELT_UNITS_SAY`
/// tells why not.
pub(super) fn pays(scope: &CheckScope, note: &Note, loaded: &Loaded) -> bool {
    if all_std::always() {
        return true;
    }
    let Some(why) = little(scope, loaded).or_else(|| note.many_rounds()) else {
        velt_sema::units_say(format_args!(
            "std's unit costs less for a program with {} modules of std",
            std_loaded(loaded)
        ));
        return true;
    };
    velt_sema::units_say(format_args!("checked whole, which costs less: {why}"));
    false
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
        || note.many_rounds().is_none() && note.first.unwrap_or_else(|| names_much(opts, scope))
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

/// The build cache's kind for the notes.
const KIND: &str = "rounds";

/// What the builds of a program leave for its next one, where that tells it something: a file for
/// each root file, one for its builds and one for its checks, `<rounds by the unit> <rounds whole> <whole checks> <first load>` with `-` for what isn't known.
/// Another edit or compiler reads an old one, and one cut short tells something wrong: either costs
/// one build the dearer way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Note {
    /// How many rounds the last check by the unit took.
    unit: Option<usize>,
    /// How many rounds the last whole check took, of a program that was once compared: it is built
    /// whole for that no second time.
    whole: Option<usize>,
    /// How many whole checks of it there were since the one by the unit.
    since: usize,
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
        let [unit, whole, since, first] = text.split_whitespace().collect::<Vec<_>>()[..] else {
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
        format!("{unit} {whole} {} {first}\n", self.since)
    }

    /// Does the program's check take too many rounds by the unit, or is it to be told? Then why.
    fn many_rounds(&self) -> Option<String> {
        let unit = self.unit.filter(|&u| u > FEW_ROUNDS)?;
        match self.whole {
            None => Some(format!(
                "its check by the unit took {unit} rounds, to compare"
            )),
            Some(whole) if unit >= 2 * whole => Some(format!(
                "its check took {unit} rounds by the unit for {whole}"
            )),
            Some(_) => None,
        }
    }

    /// The note after a check that took `rounds`, `by_unit` or whole. A whole check that takes fewer
    /// than the last tells that the program is another now, which the unit is asked of again. One
    /// whose whole check takes a single round can't show that: it is after [`TRY_AGAIN`] whole
    /// checks.
    fn after(&self, by_unit: bool, rounds: usize) -> Note {
        let fewer = self.whole.is_some_and(|before| rounds < before);
        let (unit, whole, since) = match by_unit {
            true => (Some(rounds), self.whole, 0),
            // Whole for another reason than its rounds.
            false if self.unit.is_none() => (None, self.whole.and(Some(rounds)), 0),
            // The count stays, for the next check by the unit to be compared with at once.
            false if fewer || self.since + 1 >= TRY_AGAIN => (None, Some(rounds), 0),
            false => (self.unit, Some(rounds), self.since + 1),
        };
        Note {
            unit,
            whole,
            since,
            first: None,
        }
    }
}

/// The rounds of the checks [`apart`] ran.
static APART: AtomicUsize = AtomicUsize::new(0);

/// `f`, a build of another program inside a program's check (a source generator's host), whose
/// rounds are not the program's.
pub(crate) fn apart<T>(f: impl FnOnce() -> T) -> T {
    let before = (velt_sema::check_rounds(), APART.load(Ordering::Relaxed));
    let made = f();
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
    before: usize,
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
            before: own_rounds(),
        })
    }

    /// Notes the rounds since, where the note tells the next build something: more rounds by the unit
    /// than a few, or a load the root file's text doesn't tell. Another note goes. One that can't be
    /// written is no matter: the next build goes by its load alone.
    pub(super) fn note(self, opts: &BuildOptions) {
        let rounds = own_rounds().saturating_sub(self.before);
        velt_sema::units_say(format_args!("the check took {rounds} rounds"));
        let Some(cache) = crate::build_cache::cache() else {
            return;
        };
        let Some(path) = Note::path(cache, opts, self.check_only) else {
            return;
        };
        let mut note = self.note.after(self.by_unit, rounds);
        if (self.by_unit || self.little) && self.guessed != self.by_unit {
            note.first = Some(self.by_unit);
        }
        if note == self.note {
            return;
        }
        let rounds = note.unit.is_some_and(|u| u > FEW_ROUNDS) || note.whole.is_some();
        if !rounds && note.first.is_none() {
            let _ = std::fs::remove_file(&path);
        } else if cache.own_dir_for_write(KIND).is_ok() {
            let _ = std::fs::write(&path, note.text());
        }
    }
}

/// Does code outside std have an `async` function? (An `await` is in one: a module with a
/// top-level `await` is parsed into an `async` main.) Such a program runs on the
/// executor, whose part of std is what a build saves by the unit. One without is built sooner with only the std it reaches checked, however
/// large it is (measured on #5249).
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
    use super::{Note, TRY_AGAIN};

    fn after(steps: &[(bool, usize)]) -> Note {
        let start = Note::default();
        (steps.iter()).fold(start, |n, &(by_unit, rounds)| n.after(by_unit, rounds))
    }

    fn goes_by_unit(steps: &[(bool, usize)]) -> bool {
        after(steps).many_rounds().is_none()
    }

    #[test]
    fn a_program_of_many_rounds_is_built_whole_once_to_compare_them() {
        assert!(goes_by_unit(&[(true, 3)]));
        assert!(!goes_by_unit(&[(true, 7)]));
        // As many whole: by the unit from then on, also when an edit gives a round more.
        assert!(goes_by_unit(&[(true, 7), (false, 7)]));
        assert!(goes_by_unit(&[(true, 7), (false, 7), (true, 7), (true, 8)]));
        // Twice as many as whole: whole from then on.
        assert!(!goes_by_unit(&[(true, 4), (false, 2)]));
        assert!(!goes_by_unit(&[(true, 4), (false, 2), (false, 2)]));
        // An edit takes the rounds away, or gives the whole check as many.
        assert!(goes_by_unit(&[(true, 4), (false, 2), (false, 1)]));
        assert!(goes_by_unit(&[(true, 4), (false, 2), (false, 3)]));
    }

    #[test]
    fn the_unit_is_tried_again_after_some_whole_checks() {
        let steps = |whole: usize| [vec![(true, 4)], vec![(false, 1); whole]].concat();
        assert!(!goes_by_unit(&steps(TRY_AGAIN - 1)));
        let again = after(&steps(TRY_AGAIN));
        assert!(again.many_rounds().is_none());
        // Still as many: whole at once, without another check to compare.
        let many = again.after(true, 4);
        assert_eq!((many.unit, many.whole), (Some(4), Some(1)));
        assert!(many.many_rounds().is_some());
    }

    #[test]
    fn a_note_reads_back_and_a_damaged_one_is_none() {
        for first in [None, Some(true), Some(false)] {
            let note = Note {
                unit: Some(12),
                whole: None,
                since: 3,
                first,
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
        ] {
            assert_eq!(Note::parse(text), None, "{text}");
        }
    }
}
