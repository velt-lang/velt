//! Whether a build costs less from std's unit on disk than whole. It is told before anything is
//! checked, from the program's load and from how the last build of the same program went: a check
//! that began one way is never begun again the other way for it.
//!
//! - What the unit saves is the check of the std the program reaches: much in one with `async` code
//!   ([`runs_tasks`]), and less than reading the unit takes in one that loads little of std
//!   ([`FEW_STD_MODULES`]).
//! - A check that starts over reads the unit again each time, while a whole check keeps what it
//!   knows of std's bodies. From [`MOST_ROUNDS`] rounds on it costs more by the unit, whatever the
//!   program's size, and only a check tells how many it takes: a build leaves a [`Note`] in the
//!   build cache for the next one.
//! - One with `get message()` on a class extending `Error` can't be checked by the unit: begun so, it
//!   would be checked again.
//! - With no note, a large program ([`LARGE_PROGRAM`]) is built whole once, as it has the most to
//!   lose.
//!
//! A `velt check` lowers nothing, so it costs less from the unit in more programs: in each with
//! `async` code, and in one without that loads much of std ([`LOADS_MUCH`]). It leaves no note.
//!
//! The two ways load std differently, so which it is to be is guessed before the load: by the note,
//! else by the root file's text ([`names_much`]). A program guessed wrong is loaded twice, once: the
//! note tells the next build.
//!
//! Measured on #7066. `VELT_UNITS=always` and `VELT_UNITS=2` ask none of it.

use std::path::PathBuf;

use velt_loader::Loaded;

use super::{all_std, BuildOptions, CheckScope, Session};

/// How many of std's modules a program with `async` code loads at least for the unit to save more
/// than reading it takes.
const FEW_STD_MODULES: usize = 230;

/// How many modules of std a program without `async` code loads from which on its check costs less
/// from std's unit (#7066): of fifteen programs with 183 (what every one loads) to 716, those with
/// up to 299 cost up to 1.9 times as much from it, and those with 331 and more the same or less.
const LOADS_MUCH: usize = 320;

/// The most rounds a check takes by the unit for less than whole.
const MOST_ROUNDS: usize = 3;

/// The bytes of a program's own source, without its packages', above which its first build is whole.
const LARGE_PROGRAM: usize = 40_000;

/// Does a build or check of `loaded` in `scope` cost less from std's unit than whole (module docs)? `VELT_UNITS_SAY`
/// tells why not.
pub(super) fn pays(sess: &Session, scope: &CheckScope, note: &Note, loaded: &Loaded) -> bool {
    if all_std::always() {
        return true;
    }
    let std = std_loaded(loaded);
    let size = own_size(sess, loaded);
    let why = if let Some(why) = little(scope, loaded) {
        why
    } else if let Some(rounds) = note.many_rounds() {
        format!("its last check took {rounds} rounds, more than {MOST_ROUNDS}")
    } else if !scope.check_only && note.rounds().is_none() && size > LARGE_PROGRAM {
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

/// Why a build of `loaded` in `scope` that found no unit of std wants none made, if so: it would not
/// start from one. `None` where nobody asks what the unit costs.
pub(super) fn none_wanted(scope: &CheckScope, loaded: &Loaded) -> Option<String> {
    (!all_std::always())
        .then(|| little(scope, loaded))
        .flatten()
}

/// Why the unit saves less of `loaded` than reading it takes, or can't serve it, if the load alone
/// tells so (module docs).
fn little(scope: &CheckScope, loaded: &Loaded) -> Option<String> {
    let std = std_loaded(loaded);
    if !runs_tasks(loaded) && !(scope.check_only && std >= LOADS_MUCH) {
        return Some("it has no async code".to_string());
    }
    if velt_sema::may_have_error_message_getters(&loaded.modules) {
        return Some("`get message()` on a class extending `Error`".to_string());
    }
    (!scope.check_only && std < FEW_STD_MODULES)
        .then(|| format!("it loads {std} modules of std, fewer than {FEW_STD_MODULES}"))
}

/// How many of std's modules `loaded` has. One the program doesn't load is a stub in a load for the
/// unit.
fn std_loaded(loaded: &Loaded) -> usize {
    (loaded.modules.iter())
        .filter(|m| m.is_std && !m.extra)
        .count()
}

/// Is the program to be loaded for std's unit first, or for a whole build (module docs)?
pub(super) fn loads_for_unit(opts: &BuildOptions, note: &Note) -> bool {
    all_std::always()
        || note.many_rounds().is_none() && note.first.unwrap_or_else(|| names_much(opts))
}

/// Does the text of the program's root file have the word `async` or `await`, and something that
/// brings more of std than every program has: an import, a request, JSON or a `catch`, but no `get
/// message()`? A server's root file starts it, so it has them.
fn names_much(opts: &BuildOptions) -> bool {
    let read = || std::fs::read_to_string(&opts.input).ok();
    let text = opts.root_source.clone().or_else(read).unwrap_or_default();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    has(&["async", "await"])
        && has(&["import", "fetch(", "JSON", "catch"])
        && !has(&["get message("])
}

/// The bytes of the program's own source files.
fn own_size(sess: &Session, loaded: &Loaded) -> usize {
    let own = (loaded.modules.iter()).filter(|m| !m.is_std && m.package.is_none());
    own.map(|m| sess.sm.get(m.file).text().len()).sum()
}

/// The build cache's kind for the notes.
const KIND: &str = "rounds";

/// What the builds of a program leave for its next one, where that tells it something: a file for
/// each root file, `<rounds by the unit> <rounds whole> <first load>` with `-` for what isn't known.
/// Another edit or compiler reads an old one, and one cut short tells something wrong: either costs
/// one build the dearer way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Note {
    /// How many rounds the last check by the unit took, while the program is no other since.
    unit: Option<usize>,
    /// How many rounds a whole check of that program took.
    whole: Option<usize>,
    /// The load the program wants, for the unit or not, where its text doesn't tell.
    first: Option<bool>,
}

impl Note {
    /// The note of the program `opts` builds; one that says nothing where there is none, and for a
    /// check in `scope` that nothing is lowered of.
    pub(super) fn of(opts: &BuildOptions, scope: &CheckScope) -> Note {
        if scope.check_only {
            return Note::default();
        }
        let read = || {
            let cache = crate::build_cache::cache()?;
            let path = Note::path(cache, opts)?;
            let note = Note::parse(&std::fs::read_to_string(&path).ok()?)?;
            cache.used_own(&path);
            Some(note)
        };
        read().unwrap_or_default()
    }

    fn path(cache: &velt_build_cache::Cache, opts: &BuildOptions) -> Option<PathBuf> {
        let input = std::fs::canonicalize(&opts.input).ok()?;
        let mut name = velt_build_cache::KeyHasher::new();
        name.part(input.as_os_str().as_encoded_bytes());
        Some(cache.own_dir(KIND).join(name.finish().hex()))
    }

    fn parse(text: &str) -> Option<Note> {
        let [unit, whole, first] = text.split_whitespace().collect::<Vec<_>>()[..] else {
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
        format!("{} {} {first}\n", rounds(self.unit), rounds(self.whole))
    }

    /// The rounds the unit would take: what it took, else what a whole check did.
    fn rounds(&self) -> Option<usize> {
        self.unit.or(self.whole)
    }

    /// [`Self::rounds`], when they are too many for the unit.
    fn many_rounds(&self) -> Option<usize> {
        self.rounds().filter(|&r| r > MOST_ROUNDS)
    }

    /// The note after a check that took `rounds`, `by_unit` or whole. The two ways may take
    /// different numbers for one program, so a whole check takes back what one by the unit said only
    /// when it takes fewer than the first whole check after it did: the program is another then.
    fn after(&self, by_unit: bool, rounds: usize) -> Note {
        let (unit, whole) = match (by_unit, self.unit, self.whole) {
            (true, ..) => (Some(rounds), None),
            (false, Some(unit), None) => (Some(unit), Some(rounds)),
            (false, Some(unit), Some(before)) if rounds >= before => (Some(unit), Some(before)),
            (false, ..) => (None, Some(rounds)),
        };
        Note {
            unit,
            whole,
            first: None,
        }
    }
}

/// Counts the rounds of a build's check, for the note.
pub(super) struct Rounds {
    note: Note,
    by_unit: bool,
    /// The load alone tells that the program is built whole.
    little: bool,
    /// The program is large, and noted however many rounds it takes.
    large: bool,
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
        let asked = all_std::auto() || all_std::by_default(opts, scope);
        let asked = asked && !all_std::always() && velt_sema::units_kept_any();
        (asked && !sess.generator_build).then(|| Rounds {
            note: Note::of(opts, scope),
            by_unit: scope.units,
            little: little(scope, loaded).is_some(),
            large: own_size(sess, loaded) > LARGE_PROGRAM,
            before: velt_sema::check_rounds(),
        })
    }

    /// Notes the rounds since, where the note tells the next build something: too many for the unit,
    /// those of a large program, or a load the root file's text doesn't tell. Another note goes. One
    /// that can't be written is no matter: the next build goes by its load alone.
    pub(super) fn note(self, opts: &BuildOptions) {
        let rounds = velt_sema::check_rounds().saturating_sub(self.before);
        let Some(cache) = crate::build_cache::cache() else {
            return;
        };
        let Some(path) = Note::path(cache, opts) else {
            return;
        };
        let mut note = self.note.after(self.by_unit, rounds);
        if (self.by_unit || self.little) && names_much(opts) != self.by_unit {
            note.first = Some(self.by_unit);
        }
        if note == self.note {
            return;
        }
        let tells = note.many_rounds().is_some() || self.large && !self.little;
        if !tells && note.first.is_none() {
            let _ = std::fs::remove_file(&path);
        } else if cache.own_dir_for_write(KIND).is_ok() {
            let _ = std::fs::write(&path, note.text());
        }
    }
}

/// Does code outside std have an `async` function? (An `await` is in one: a module with a
/// top-level `await` is parsed into an `async` main.) Such a program runs on the
/// executor, whose part of std is what a build saves by the unit. One without is built sooner with
/// only the std it reaches checked, however large it is (measured on #5249).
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
    use super::Note;

    fn after(steps: &[(bool, usize)]) -> Note {
        let start = Note::default();
        (steps.iter()).fold(start, |n, &(by_unit, rounds)| n.after(by_unit, rounds))
    }

    #[test]
    fn a_whole_check_takes_back_what_the_unit_s_said_only_of_another_program() {
        // Four rounds by the unit, three whole: whole from then on.
        assert_eq!(after(&[(true, 4)]).many_rounds(), Some(4));
        assert_eq!(after(&[(true, 4), (false, 3)]).many_rounds(), Some(4));
        assert_eq!(
            after(&[(true, 4), (false, 3), (false, 3)]).many_rounds(),
            Some(4)
        );
        // An edit takes the rounds away.
        assert_eq!(
            after(&[(true, 4), (false, 3), (false, 1)]).many_rounds(),
            None
        );
        // Known from whole checks alone.
        assert_eq!(after(&[(false, 5)]).many_rounds(), Some(5));
        assert_eq!(after(&[(false, 5), (false, 2)]).many_rounds(), None);
        assert_eq!(
            after(&[(false, 5), (false, 2), (true, 6)]).many_rounds(),
            Some(6)
        );
    }

    #[test]
    fn a_note_reads_back_and_a_damaged_one_is_none() {
        for first in [None, Some(true), Some(false)] {
            let note = Note {
                unit: Some(12),
                whole: None,
                first,
            };
            assert_eq!(Note::parse(&note.text()), Some(note));
        }
        for text in ["", "4", "4 3", "4 x -", "4 3 later", "4 3 - -"] {
            assert_eq!(Note::parse(text), None, "{text}");
        }
    }
}
