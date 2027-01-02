//! Whether a build or a `velt check` costs less from std's unit on disk than whole. It is told
//! before anything is checked, from the program's load and from how the last build of the same
//! program went: a check that began one way is never begun again the other way for it.
//!
//! - What the unit saves is the check of the std the program reaches: less than reading the unit
//!   takes in a program that uses few of std's functions and loads few of its modules
//!   ([`MANY_STD_MODULES`], and those that a whole check loads on the way, [`Used::executor`]). How many functions it uses the last build or check of it tells
//!   ([`bodies`]), and before the first its load: how many modules of std it has, and for a build
//!   whether it has `async` code ([`runs_tasks`]). And it saves nothing in one it can't
//!   serve. ([`little`])
//! - A check that starts over reads the unit again each time, while a whole check keeps what it
//!   knows of std's bodies. From [`MOST_ROUNDS`] rounds on it costs more by the unit, whatever the
//!   program's size, and only a check tells how many it takes: a build leaves a [`Note`] in the
//!   build cache for the next one.
//!   A `velt check` keeps to the unit while it takes up to twice the rounds of a whole one
//!   ([`checks`]).
//! - A large program ([`LARGE_PROGRAM`]) has the most to lose: a build or check of it goes by the
//!   unit only while it takes no more rounds by the unit than whole, and few of them. The first, of which
//!   nothing is known ([`Note::untried`]), goes by it unless the program asks objects of any type what
//!   they have (`Proxy`, `Reflect`), as those of many rounds do. One that took a single round stays; one
//!   that took more is followed by a whole one, which tells. First builds by the clock, whole and by the
//!   unit in ms: the service of `bench/compile/scale/app.py 5000` 772 and 596, `examples/apps/redis-clone`
//!   553 and 335, `chat` 1,662 and 948, `packages/velt-cli` 6,181 and 3,965, each of one round; and of
//!   `bench/compile/scale/ui.py 24`, which makes a `Proxy`, 9.6 and 11.2 G instructions.
//!
//! The two ways load std differently, so which it is to be is guessed before the load: by the note,
//! else by the text of the root file and of those it imports ([`texts`]). A program nothing is known of that was loaded for the
//! unit goes on by it, however little of std its load has: loading it again costs more than the unit
//! can. First builds of small programs with tasks, by the clock, against whole: loaded again 26 to 66
//! ms more, by the unit from 98 ms less to 37 more; first checks 47 to 67 more, and from 74 less to 3
//! more. The note tells the next one. One loaded whole that turns out to have much of std is loaded
//! again, once.
//!
//! A note is of the program in one place, its file's path. A large program that has none there goes by its
//! last one anywhere ([`BuildOptions::program_name`]): another checkout of its repository learned already
//! that the unit takes a round more, and a try costs it seconds. Only a large one: a small program of the
//! same name would be held to what isn't so of it ([`Note::for_size`]).
//!
//! Measured on #7066. `VELT_UNITS=always` and `VELT_UNITS=2` ask none of it.

use std::sync::Mutex;

use velt_loader::Loaded;

use super::{all_std, BuildOptions, CheckScope, Session};

mod bodies;
mod checks;
pub(super) mod packages;
mod places;
mod texts;
use bodies::Used;
use checks::Checks;
use packages::own_size;
pub(super) use texts::Texts;

/// A first build that discovers async code in an import has only the load to go by.
/// Keep a plain async function (192 std modules on Linux) below the limit and a file
/// read (229) above it. The next build has the executor and function counts.
const FEW_STD_MODULES: usize = 210;

/// From how many on a program costs less from the unit, however few of their functions it uses, as a
/// whole build or check loads them all: a build, and a check. Whole and by the unit in ms: a check
/// with 341 modules 89 and 76, 357: 76 and 73, 538: 111 and 78, 630: 131 and 77; a build with 341: 247
/// and 259, 357: 174 and 189, 538: 306 and 248, 630 (`console.log(typeof fetch)`): 339 and 254.
const MANY_STD_MODULES: (usize, usize) = (450, 320);

/// Does a build or a check alone of `loaded` load that many?
fn many_modules(check_only: bool, loaded: &Loaded) -> bool {
    let many = match check_only {
        true => MANY_STD_MODULES.1,
        false => MANY_STD_MODULES.0,
    };
    std_loaded(loaded) >= many
}

/// The most rounds the check of a build takes by the unit for less than whole. More careful than it
/// need be: a build after an edit of `bench/compile/scale/ui.py --settled` (6 rounds both ways) costs
/// 0.8 % more by the unit with 24 components, 2.4 % less with 12 and 6.7 % less with 3.
const MOST_ROUNDS: usize = 3;

/// How many whole builds after one by the unit that took too many rounds the unit is tried again. Not
/// for a large program, whose functions are compiled anew each time it changes its way (1.8 MB of
/// source: 14.1 s for a build after an edit in place of 7.6): it is tried again when the rounds of a
/// whole one say that it is another, and by another compiler ([`Note::of_compiler`]).
const TRY_AGAIN: usize = 20;

/// The bytes of a program's source, with its packages' ([`own_size`]), above which it doesn't go by the
/// unit where it takes more rounds so than whole, or more than [`MOST_ROUNDS`] whole, or where nothing is
/// known of them and its code is of a kind that takes many: each looks at all of that source, which soon
/// costs more than the unit saves.
/// Checks after an edit, whole and by the unit, in seconds: of 1.8 MB in 1 and 2 rounds 3.84 and 5.08; of
/// 220 KB in 1 round either way 0.44 and 0.38, of 62 KB 0.25 and 0.21.
const LARGE_PROGRAM: usize = 40_000;

/// Does a build or check of `loaded` in `scope` cost less from std's unit than whole (module docs)?
/// `for_unit`: it was loaded for the unit. `VELT_UNITS_SAY` tells why not.
pub(super) fn pays(
    sess: &Session,
    opts: &BuildOptions,
    scope: &CheckScope,
    note: &Note,
    loaded: &Loaded,
    for_unit: bool,
) -> bool {
    if all_std::always() {
        return true;
    }
    let std = std_loaded(loaded);
    let size = own_size(sess, opts, loaded);
    let note = &note.for_size(loaded.stopped || size > LARGE_PROGRAM);
    if let (true, Some(why)) = (loaded.stopped, note.not_for_large()) {
        velt_sema::units_say(format_args!(
            "checked whole, which costs less: it has over {LARGE_PROGRAM} bytes of source and {why}"
        ));
        return false;
    }
    let not_for_large = || {
        let note = match scope.check_only {
            true => note.clone(),
            false => note.clone().asking_checks(opts),
        };
        match note.untried() && !bodies::own_uses(loaded).reflects {
            true => None,
            false => note.not_for_large(),
        }
    };
    let why = if let Some(why) = little(scope, note, loaded, for_unit) {
        why
    } else if let Some(why) = note.many_rounds(scope.check_only) {
        why
    } else if let Some(why) = (size > LARGE_PROGRAM).then(not_for_large).flatten() {
        format!("it has {size} bytes of source and {why}")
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
/// would not start from one. `None` where nobody asks what the unit costs. `for_unit`: its text tells that it
/// would be loaded for one ([`loads_for_unit`]).
pub(super) fn none_wanted(
    scope: &CheckScope,
    note: &Note,
    loaded: &Loaded,
    for_unit: bool,
) -> Option<String> {
    match all_std::always() {
        true => None,
        false => little(scope, note, loaded, for_unit),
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

/// Do the rounds tell which way the check of `loaded` goes, so that its note is asked? `for_unit`: as
/// for [`pays`].
pub(super) fn asks_rounds(
    scope: &CheckScope,
    note: &Note,
    loaded: &Loaded,
    for_unit: bool,
) -> bool {
    scope.check_only && little(scope, note, loaded, for_unit).is_none()
}

/// Why the unit saves less of `loaded` than reading it takes, or can't serve it and it would be
/// checked again, if so. By how much of std the program used the last time, where the `note` has it,
/// else by its load, but for one that was loaded `for_unit` already.
fn little(scope: &CheckScope, note: &Note, loaded: &Loaded, for_unit: bool) -> Option<String> {
    let much = |u: &Used| u.much.0 == bodies::uses_much(scope.check_only, loaded);
    not_served(loaded).or_else(|| match note.used.filter(much) {
        _ if many_modules(scope.check_only, loaded) => None,
        Some(used) => used.why_whole(scope.check_only),
        None if for_unit => None,
        None => little_by_load(scope, loaded),
    })
}

/// Why the unit can't serve `loaded`, if so.
fn not_served(loaded: &Loaded) -> Option<String> {
    let getters = || velt_sema::may_have_error_message_getters(&loaded.modules);
    let any = bodies::own_uses(loaded).message_getter;
    (any && *loaded.own.error_getters.get_or_init(getters))
        .then(|| "it has `get message()` on a class extending `Error`".to_string())
}

/// [`little`] of a program nothing is known of but its load.
fn little_by_load(scope: &CheckScope, loaded: &Loaded) -> Option<String> {
    let much = || bodies::uses_much(scope.check_only, loaded);
    let std = std_loaded(loaded);
    if many_modules(scope.check_only, loaded) {
        return None;
    }
    if !scope.check_only && !runs_tasks(loaded) {
        return (!much()).then(|| {
            format!("it has no async code, regular expression or JSON, and {std} modules of std")
        });
    }
    let few = match scope.check_only {
        true => MANY_STD_MODULES.1,
        false => FEW_STD_MODULES,
    };
    (std < few && !much()).then(|| format!("it loads {std} modules of std, fewer than {few}"))
}

/// Is the program to be loaded for std's unit first, or for a whole build (module docs)?
/// (The texts it read are `sess`'s, for [`Rounds::count`].)
pub(super) fn loads_for_unit(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
    note: &Note,
) -> bool {
    // How large the program is only its load tells, so another place's note may not be for it.
    let none = Note::default();
    let note = if note.elsewhere { &none } else { note };
    if all_std::always() || note.many_rounds(scope.check_only).is_some() {
        return all_std::always();
    }
    let texts = sess.texts.insert(Texts::read(opts));
    let much = |u: &Used| u.much.1 == texts.name_much(scope.check_only);
    match note.first {
        Some(first) if note.used.as_ref().is_none_or(much) => first,
        _ => guess(scope, note, texts),
    }
}

/// Do the `texts` tell that the unit pays? A build's in all but the smallest programs ([`bodies::names_some`]).
fn wants_unit(scope: &CheckScope, texts: &Texts) -> bool {
    names_much(scope, &texts.root)
        || texts.name_much(scope.check_only)
        || !scope.check_only && texts.name_some()
}

/// The load a program wants by its `texts`. Where nothing is known of a large one, a `Proxy` or
/// `Reflect` in them tells that it goes whole ([`pays`]).
fn guess(scope: &CheckScope, note: &Note, texts: &Texts) -> bool {
    wants_unit(scope, texts) && !(note.untried() && texts.size() > LARGE_PROGRAM && texts.reflect())
}

/// Does the text of the program's root file have what brings much of std ([`bodies::names_much`]), or
/// the word `async` or `await` and something that brings more of std than every program has: an
/// import or a request, and for a build, which wants less of it, JSON or a `catch`? A server's root
/// file starts it, so it has them. For a check also what prints a dynamic value
/// ([`bodies::prints_dynamic`]).
fn names_much(scope: &CheckScope, text: &str) -> bool {
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let much = has(&["import", "fetch("]) || !scope.check_only && has(&["JSON", "catch"]);
    let prints = || scope.check_only && bodies::prints_dynamic(text);
    (has(&["async", "await"]) && much || bodies::names_much(scope.check_only, text) || prints())
        && !has(&["get message("])
}

/// How much of the program's source tells that it goes whole, where that is told by nothing else: a load for
/// the unit needs no more of it.
pub(super) fn stops_above(note: &Note) -> Option<usize> {
    let whole = !all_std::always() && !note.untried() && note.not_for_large().is_some();
    whole.then_some(LARGE_PROGRAM)
}

/// Is it more than [`LARGE_PROGRAM`]?
pub(super) fn is_large(sess: &Session, opts: &BuildOptions, loaded: &Loaded) -> bool {
    own_size(sess, opts, loaded) > LARGE_PROGRAM
}

/// The build cache's kind for the notes.
const KIND: &str = "rounds";

/// What the builds of a program leave for its next one, where that tells it something: a file for
/// each root file, one for its builds and one for its checks, `<rounds by the unit> <rounds whole>
/// <whole checks> <first load> <rounds of the last whole one> <std used>` with `-` for what isn't
/// known, for checks the key of std's unit and what [`Checks`] has, and for a large program `by=<compiler>`. Another edit reads an old
/// one, and one cut short tells something wrong: either costs one build the dearer way. A check of
/// another compiler, or with another std, takes none of [`Checks`] ([`Note::of_std`]).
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
    /// How many rounds the last whole check took, whatever went by the unit since.
    last: Option<usize>,
    /// How much of std the last check used, whichever way it went. A whole one's of any std: a rough
    /// number is enough, and each renews it. One by the unit hands on what a whole one before it counted
    /// ([`Used::whole`]), so another std or compiler forgets it.
    used: Option<Used>,
    /// The key of the unit `checks` tells of.
    std: Option<u64>,
    /// Of the program's checks, which use none of the first three.
    checks: Checks,
    /// Of a large program: the compiler that took the rounds `unit` and `checks` have by the unit.
    by: Option<u64>,
    /// Of a build, not in its file: the rounds by the unit that keep the program's `velt check`s from it.
    checked: Option<usize>,
    /// Not in its file: it is the program's by its name, noted in another place.
    elsewhere: bool,
}

impl Note {
    /// The note of the program `opts` builds in `scope`; one that says nothing where there is none.
    pub(super) fn of(opts: &BuildOptions, scope: &CheckScope) -> Note {
        let read = || {
            let cache = crate::build_cache::cache()?;
            Note::read(cache, opts, scope.check_only)
        };
        let note = read().unwrap_or_default();
        match scope.check_only {
            true => note,
            false => note.of_compiler(compiler()),
        }
    }

    /// The note of a large program's builds with what its `velt check`s know, whatever std they were of.
    fn asking_checks(self, opts: &BuildOptions) -> Note {
        let read = |cache| Note::read(cache, opts, true);
        let checks = crate::build_cache::cache().and_then(read);
        self.with_checks(&checks.unwrap_or_default(), compiler())
    }

    fn with_checks(mut self, checks: &Note, now: u64) -> Note {
        self.checked = checks.checks.too_many().filter(|_| checks.by == Some(now));
        self
    }

    fn parse(text: &str) -> Option<Note> {
        let mut words: Vec<&str> = text.split_whitespace().collect();
        let by = match words.last().and_then(|w| w.strip_prefix("by=")) {
            Some(by) => Some(by.parse().ok()?),
            None => None,
        };
        words.truncate(words.len() - usize::from(by.is_some()));
        let (&[unit, whole, since, first, last, used], checks) = words.split_first_chunk()?;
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
            last: rounds(last)?,
            used: match used {
                "-" => None,
                used => Some(Used::parse(used)?),
            },
            std,
            checks,
            by,
            checked: None,
            elsewhere: false,
        })
    }

    /// The note for checks from the unit of key `std`: what others left of their rounds isn't theirs.
    pub(super) fn of_std(mut self, std: Option<u64>) -> Note {
        if self.std != std {
            (self.std, self.checks, self.last) = (std, Checks::default(), None);
            self.used = self.used.filter(|u| !u.by_unit);
        }
        self
    }

    /// The note for builds by the compiler `now`: how many rounds the unit took another, which a large
    /// program would keep to, isn't its.
    fn of_compiler(mut self, now: u64) -> Note {
        if self.by.is_some_and(|by| by != now) {
            (self.unit, self.whole, self.since, self.by) = (None, None, 0, None);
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
        let (unit, whole, last) = (rounds(self.unit), rounds(self.whole), rounds(self.last));
        let used = self.used.map_or("-".to_string(), |u| u.text());
        let checks = match self.std {
            Some(std) if self.checks.tells() || self.used.is_some_and(|u| u.by_unit) => {
                format!(" {std} {}", self.checks.text())
            }
            _ => String::new(),
        };
        format!(
            "{unit} {whole} {} {first} {last} {used}{checks}{}\n",
            self.since,
            self.by.map_or(String::new(), |by| format!(" by={by}")),
        )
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

    /// Is nothing known of how many rounds a large program takes, whole or by the unit?
    fn untried(&self) -> bool {
        self.last.is_none() && self.by_unit().is_none()
    }

    /// The rounds a large program is known to take by the unit, of its builds or its checks.
    fn by_unit(&self) -> Option<usize> {
        self.unit.filter(|_| self.by.is_some()).or(self.checked)
    }

    /// Why a large program doesn't go by the unit for what is known of its whole checks, if so.
    /// (Whether a `velt check` takes more rounds by the unit [`Checks`] tells, and a build that hasn't
    /// tried it takes that for its own. An older velt noted no compiler with its rounds: they are another's.)
    fn not_for_large(&self) -> Option<String> {
        match (self.last, self.by_unit()) {
            (None, _) => Some("no whole build or check before".to_string()),
            (Some(r), _) if r > MOST_ROUNDS => Some(format!(
                "its last whole check took {r} rounds, more than {MOST_ROUNDS}"
            )),
            (Some(r), Some(unit)) if unit > r => Some(format!(
                "its last check by the unit took {unit} rounds, more than the {r} of a whole one"
            )),
            (Some(_), _) => None,
        }
    }

    /// The note after a build whose check took `rounds`, `by_unit` or whole. The two ways may take
    /// different numbers for one program, so a whole check takes back what one by the unit said only
    /// when it takes fewer than the first whole check after it did: the program is another then. One
    /// whose whole check takes a single round can't show that, so after [`TRY_AGAIN`] whole checks
    /// the unit is asked once more. Not for a large program, of which `large` is the compiler at work: it keeps
    /// to what the unit took this compiler, and to nothing an older velt left.
    fn after(&self, by_unit: bool, rounds: usize, large: Option<u64>) -> Note {
        let since = self.since + 1;
        let known = self.unit.filter(|_| large.is_none() || self.by.is_some());
        let (unit, whole, since) = match (by_unit, known, self.whole) {
            (true, ..) => (Some(rounds), None, 0),
            (false, Some(_), _) if since >= TRY_AGAIN && large.is_none() => (None, None, 0),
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
            by: large.filter(|_| unit.is_some()),
            checked: self.checked,
            ..Note::default()
        }
    }
}

/// The compiler at work, as a note has it.
fn compiler() -> u64 {
    let [a, b, c, d, e, f, g, h, ..] = crate::build_cache::compiler_identity().0;
    u64::from_le_bytes([a, b, c, d, e, f, g, h])
}

/// What this process's checks have counted: rounds, and bodies of std's functions looked at.
#[derive(Clone, Copy, Default)]
struct Counts {
    rounds: usize,
    bodies: usize,
}

impl Counts {
    const ZERO: Counts = Counts {
        rounds: 0,
        bodies: 0,
    };

    /// Those of all its checks so far.
    fn all() -> Counts {
        Counts {
            rounds: velt_sema::check_rounds(),
            bodies: velt_sema::std_bodies(),
        }
    }

    fn since(self, before: Counts) -> Counts {
        Counts {
            rounds: self.rounds.saturating_sub(before.rounds),
            bodies: self.bodies.saturating_sub(before.bodies),
        }
    }

    /// Those of its checks so far, but those [`apart`].
    fn own() -> Counts {
        Counts::all().since(of(&APART))
    }
}

/// The counts of the checks [`apart`] ran.
static APART: Mutex<Counts> = Mutex::new(Counts::ZERO);

/// [`Counts::own`] when the last check started.
static START: Mutex<Counts> = Mutex::new(Counts::ZERO);

fn of(counts: &Mutex<Counts>) -> Counts {
    *counts.lock().unwrap_or_else(|e| e.into_inner())
}

fn set(counts: &Mutex<Counts>, to: Counts) {
    *counts.lock().unwrap_or_else(|e| e.into_inner()) = to;
}

/// A check starts. A build may check its program again from the start, when it needs modules of std
/// or generated code its load had not: the counts of the last check are the program's.
pub(crate) fn check_starts() {
    set(&START, Counts::own());
    velt_sema::forget_std_bodies_left();
}

/// `f`, a build of another program inside a program's check (a source generator's host), whose
/// counts are not the program's.
pub(crate) fn apart<T>(f: impl FnOnce() -> T) -> T {
    let (before, apart, start) = (Counts::all(), of(&APART), of(&START));
    let made = f();
    set(&START, start);
    let its = Counts::all().since(before);
    let sum = Counts {
        rounds: apart.rounds + its.rounds,
        bodies: apart.bodies + its.bodies,
    };
    set(&APART, sum);
    made
}

/// Counts the rounds of a check, for the note.
pub(super) struct Rounds {
    check_only: bool,
    note: Note,
    by_unit: bool,
    /// The program goes whole whatever its rounds.
    little: bool,
    /// The unit can't serve it.
    not_served: bool,
    /// It loads so much of std that it goes by the unit however little of it it uses.
    many_modules: bool,
    /// The load alone would tell that it goes whole.
    little_by_load: bool,
    /// The program's text tells the load for the unit ([`guess`]).
    guessed: bool,
    /// What the load and that text tell of what brings much of std ([`Used::much`]).
    much: (bool, bool),
    /// The program is large, and noted however many rounds it takes.
    large: bool,
}

impl Rounds {
    /// Before the check of `loaded` in `scope`: `None` where nothing asked whether the unit pays.
    pub(super) fn count(
        sess: &mut Session,
        opts: &BuildOptions,
        scope: &CheckScope,
        loaded: &Loaded,
    ) -> Option<Rounds> {
        let read = sess.texts.take();
        let sess = &*sess;
        let asked = all_std::auto(opts.release) && super::units_key::kept_any();
        let note = || match scope.check_only {
            true => Note::of(opts, scope).of_std(sess.units_key),
            false => Note::of(opts, scope),
        };
        (asked && !sess.generator_build).then(|| {
            let texts = read.unwrap_or_else(|| Texts::read(opts));
            let note = note();
            let large = is_large(sess, opts, loaded);
            let note = note.for_size(large);
            let note = match large && !scope.check_only {
                true => note.asking_checks(opts),
                false => note,
            };
            Rounds {
                check_only: scope.check_only,
                by_unit: scope.units,
                little: little(scope, &note, loaded, scope.units).is_some(),
                not_served: not_served(loaded).is_some(),
                many_modules: many_modules(scope.check_only, loaded),
                little_by_load: little_by_load(scope, loaded).is_some(),
                note,
                // (The next build knows something of it.)
                guessed: wants_unit(scope, &texts),
                much: (
                    bodies::uses_much(scope.check_only, loaded),
                    texts.name_much(scope.check_only),
                ),
                large,
            }
        })
    }

    /// The rounds of the last whole check after this one of `rounds`, which `ended` without errors or
    /// not: errors may have cut its rounds short, so few of them tell nothing. A large program that took a
    /// single one by the unit before any whole check takes no fewer whole, so that is its number.
    fn last_whole(&self, rounds: usize, ended: bool) -> Option<usize> {
        let first = self.by_unit && self.large && self.note.last.is_none();
        match (self.by_unit, first) {
            (false, _) if ended || rounds > MOST_ROUNDS => Some(rounds),
            (_, true) if ended && rounds == 1 => Some(rounds),
            _ => self.note.last,
        }
    }

    /// How much of std the program used in this check, which looked at the bodies of `looked_at`
    /// functions, left `left` to the unit and had the executor's own modules or not (`None` for one
    /// that can't tell: what is known stays); what is known from before where its errors may have ended
    /// it early.
    fn used(
        &self,
        looked_at: usize,
        left: Option<usize>,
        executor: Option<bool>,
        ended: bool,
    ) -> Option<Used> {
        // Where the unit was gone or couldn't serve it, it was a whole one after all. (One by the unit
        // of a program that uses nothing of std doesn't ask what it uses.)
        let by_unit = self.by_unit && (left.is_some() || looked_at == 0);
        let functions = if by_unit {
            left.unwrap_or(0)
        } else {
            looked_at
        };
        match ended {
            true => {
                let used = Used {
                    functions,
                    by_unit,
                    executor: executor.unwrap_or(self.note.used.is_some_and(|u| u.executor)),
                    much: self.much,
                    whole: None,
                };
                Some(used.after(self.note.used))
            }
            false => self.note.used,
        }
    }

    /// Notes the rounds since, where the note tells the next build something: too many for the unit,
    /// those of a large program, more or fewer functions of std than its load lets expect, or a load
    /// the root file's text doesn't tell. Another note goes. One that can't be written is no matter:
    /// the next build goes by its load alone.
    ///
    /// `ended`: the check of `sess` found no errors.
    pub(super) fn note(self, sess: &Session, opts: &BuildOptions, ended: bool) {
        let Counts { rounds, bodies } = Counts::own().since(of(&START));
        let rounds = rounds + if self.by_unit { more_rounds() } else { 0 };
        let left = velt_sema::std_bodies_left();
        velt_sema::units_say(format_args!("the check took {rounds} rounds"));
        velt_sema::units_say(format_args!(
            "it looked at {bodies} functions of std and left {} to its unit",
            left.unwrap_or(0)
        ));
        // Every release build with `async` code has the executor's code, so it tells nothing.
        let executor = (!opts.release).then(|| match left {
            Some(_) => velt_sema::executor_reached(),
            None => bodies::executor_loaded(sess),
        });
        if executor == Some(true) {
            velt_sema::units_say(format_args!("it has the executor's own modules"));
        }
        if all_std::always() {
            return;
        }
        let Some(cache) = crate::build_cache::cache() else {
            return;
        };
        let Some(path) = Note::path(cache, opts, self.check_only) else {
            return;
        };
        let named = || Note::path_by_name(cache, opts, self.check_only).filter(|_| self.large);
        let large = self.large.then(compiler);
        let mut note = match self.check_only {
            false => self.note.after(self.by_unit, rounds, large),
            // The unit isn't asked, so the check tells nothing of the two ways.
            true if self.little => Note {
                elsewhere: false,
                ..self.note.clone()
            },
            true => Note {
                std: self.note.std,
                checks: self.note.checks.after(self.by_unit, rounds, self.large),
                by: large,
                ..Note::default()
            },
        };
        note.last = self.last_whole(rounds, ended);
        note.used = self.used(bodies, left, executor, ended);
        // Does the program go whole the next time, whatever its rounds?
        let little = match note.used {
            Some(used) => {
                let few = || !self.many_modules && used.why_whole(self.check_only).is_some();
                self.not_served || few()
            }
            None => self.little,
        };
        // The load the next one wants.
        let next = !little && (!self.large || note.not_for_large().is_none());
        note.first = (next != self.guessed).then_some(next);
        if note == self.note {
            return;
        }
        let tells = match self.check_only {
            true => note.checks.tells() && note.std.is_some(),
            false => note.many_rounds(false).is_some() || self.large && !little,
        };
        // What a whole one looked at isn't what the unit is left: without it the next would be judged by the
        // smaller number alone, and go to and fro.
        let whole = |u: Used| !u.by_unit || u.whole.is_some();
        let tells =
            tells || little != self.little_by_load || !little && note.used.is_some_and(whole);
        if !tells && note.first.is_none() {
            let _ = std::fs::remove_file(&path);
            // What another place noted isn't so any more.
            let _ = named().map(std::fs::remove_file);
        } else if cache.own_dir_for_write(KIND).is_ok() {
            let _ = std::fs::write(&path, note.text());
            let _ = named().map(|path| std::fs::write(path, note.text()));
        }
    }
}

/// `VELT_UNITS_MORE_ROUNDS`: how many rounds more a check by the unit counts than it took. For the
/// tests of the ways a program goes: which ones take many more by the unit than whole changes with
/// each round one is spared. A release compiler counts as it is.
fn more_rounds() -> usize {
    if !cfg!(debug_assertions) {
        return 0;
    }
    let more = std::env::var("VELT_UNITS_MORE_ROUNDS").ok();
    more.and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// Does code outside std have an `async` function? (An `await` is in one: a module with a top-level
/// `await` is parsed into an `async` main.) Such a program runs on the executor, whose part of std
/// is most of what a build saves by the unit. One without reaches less of std, unless something else
/// tells that it does not ([`bodies`]).
pub(super) fn runs_tasks(loaded: &Loaded) -> bool {
    bodies::own_uses(loaded).tasks
}

#[cfg(test)]
#[path = "units_pay/tests.rs"]
mod tests;
