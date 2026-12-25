//! Whether a build costs less from std's unit on disk than whole. It is told before anything is
//! checked, from the program's load and from how the last build of the same program went: a check
//! that began one way is never begun again the other way for it.
//!
//! - What the unit saves is the check of the std the program reaches: much in one with `async` code
//!   ([`runs_tasks`]), and less than reading the unit takes in one that loads little of std
//!   ([`FEW_STD_MODULES`]).
//! - A check that starts over reads the unit again each time, while a whole check keeps what it
//!   knows of std's bodies. From [`MOST_ROUNDS`] rounds on it costs more by the unit, whatever the
//!   program's size, and only a check tells how many it takes: a build leaves a note in the build
//!   cache for the next one.
//! - One with `get message()` on a class extending `Error` can't be checked by the unit: begun so, it
//!   would be checked again.
//! - With no note, a large program ([`LARGE_PROGRAM`]) is built whole once, as it has the most to
//!   lose.
//!
//! Measured on #7066. `VELT_UNITS=always` and `VELT_UNITS=2` ask none of it.

use std::path::PathBuf;

use velt_loader::Loaded;

use super::{all_std, BuildOptions, CheckScope, Session};

/// How many of std's modules a program with `async` code loads at least for the unit to save more
/// than reading it takes.
const FEW_STD_MODULES: usize = 230;

/// The most rounds a check takes by the unit for less than whole.
const MOST_ROUNDS: usize = 3;

/// The bytes of a program's own source, without its packages', above which its first build is whole.
const LARGE_PROGRAM: usize = 40_000;

/// Does a build of `loaded` cost less from std's unit than whole (module docs)? `VELT_UNITS_SAY`
/// tells why not.
pub(super) fn pays(sess: &Session, opts: &BuildOptions, loaded: &Loaded) -> bool {
    if all_std::always() {
        return true;
    }
    // A module the program doesn't load is a stub in a load for the unit.
    let std = (loaded.modules.iter()).filter(|m| m.is_std && !m.extra);
    let std = std.count();
    let last = last_rounds(opts);
    let size = own_size(sess, loaded);
    let why = if !runs_tasks(loaded) {
        "it has no async code".to_string()
    } else if velt_sema::may_have_error_message_getters(&loaded.modules) {
        "`get message()` on a class extending `Error`".to_string()
    } else if std < FEW_STD_MODULES {
        format!("it loads {std} modules of std, fewer than {FEW_STD_MODULES}")
    } else if let Some(rounds) = last.filter(|&r| r > MOST_ROUNDS) {
        format!("its last check took {rounds} rounds, more than {MOST_ROUNDS}")
    } else if last.is_none() && size > LARGE_PROGRAM {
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

/// Did the last check of the program take too many rounds for the unit? Told before the program is
/// loaded, so that it is loaded once.
pub(super) fn known_not(opts: &BuildOptions) -> bool {
    last_rounds(opts).is_some_and(|r| r > MOST_ROUNDS)
}

/// The bytes of the program's own source files.
fn own_size(sess: &Session, loaded: &Loaded) -> usize {
    let own = (loaded.modules.iter()).filter(|m| !m.is_std && m.package.is_none());
    own.map(|m| sess.sm.get(m.file).text().len()).sum()
}

/// The build cache's kind for the notes of how many rounds a program's check took.
const KIND: &str = "rounds";

/// The note of the program `opts` builds.
fn note(cache: &velt_build_cache::Cache, opts: &BuildOptions) -> Option<PathBuf> {
    let input = std::fs::canonicalize(&opts.input).ok()?;
    let mut name = velt_build_cache::KeyHasher::new();
    name.part(input.as_os_str().as_encoded_bytes());
    Some(cache.own_dir(KIND).join(name.finish().hex()))
}

/// How many rounds the last check of the program took, if it was noted ([`Rounds::note`]).
fn last_rounds(opts: &BuildOptions) -> Option<usize> {
    let cache = crate::build_cache::cache()?;
    let path = note(cache, opts)?;
    let rounds = std::fs::read_to_string(&path).ok()?.trim().parse().ok()?;
    cache.used_own(&path);
    Some(rounds)
}

/// Counts the rounds of a build's check, for the next build of the program.
pub(super) struct Rounds {
    /// The program is large, and noted however many rounds it takes.
    large: bool,
    before: usize,
}

impl Rounds {
    /// Before the check of `loaded` in `scope`, a program for which the unit may pay: `None` for
    /// others.
    pub(super) fn count(
        sess: &Session,
        opts: &BuildOptions,
        scope: &CheckScope,
        loaded: &Loaded,
    ) -> Option<Rounds> {
        let asked = all_std::auto() || all_std::by_default(opts, scope);
        (asked && !sess.generator_build && runs_tasks(loaded)).then(|| Rounds {
            large: own_size(sess, loaded) > LARGE_PROGRAM,
            before: velt_sema::check_rounds(),
        })
    }

    /// Notes the rounds since, where they tell the next build something: too many for the unit, or
    /// of a large program. A note that no longer says that goes. One that can't be written is no
    /// matter: the next build goes by its load alone.
    pub(super) fn note(self, opts: &BuildOptions) {
        let rounds = velt_sema::check_rounds().saturating_sub(self.before);
        let Some(cache) = crate::build_cache::cache() else {
            return;
        };
        let Some(path) = note(cache, opts) else {
            return;
        };
        let known = std::fs::read_to_string(&path).ok();
        if rounds <= MOST_ROUNDS && !self.large {
            if known.is_some() {
                let _ = std::fs::remove_file(&path);
            }
            return;
        }
        let text = rounds.to_string();
        if known.as_deref() != Some(&text) && cache.own_dir_for_write(KIND).is_ok() {
            let _ = std::fs::write(&path, text);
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
