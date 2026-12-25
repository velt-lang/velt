//! A build by units whose lowering meets what its check left out: by units, the std functions
//! the check's walk didn't reach are std's unit's stubs, and where the walk misses one lowering
//! needs, lowering refuses (`velt_vir::refusing`). Such a program is checked and lowered again
//! whole-program, never an internal compiler error.

use super::{all_std, units_pay, BuildError, BuildOptions, CheckScope, Session, VirFor};

/// `f`, a lowering: with `refusing`, one whose internal errors are its refusal.
pub(super) fn lower<T>(refusing: bool, f: impl FnOnce() -> T) -> Result<T, velt_vir::Refusal> {
    match refusing {
        true => velt_vir::refusing(f),
        false => Ok(f()),
    }
}

/// What a [`lower`] gave: a refusal sets `refused` to why where the caller asked for it (and
/// gives no program), else it is the internal error it was.
pub(super) fn refused<T>(
    lowered: Result<Result<T, BuildError>, velt_vir::Refusal>,
    refused: Option<&mut Option<String>>,
) -> Result<T, BuildError> {
    match (lowered, refused) {
        (Ok(lowered), _) => lowered,
        (Err(refusal), Some(slot)) => {
            *slot = Some(refusal.0);
            Err(BuildError::Ice("lowering refused".into()))
        }
        (Err(refusal), None) => Err(BuildError::Ice(refusal.0)),
    }
}

/// The program checked and lowered again with `whole`, the scope of a whole-program build, after
/// a lowering by units refused for `why`. `before`: the session's files and diagnostics from
/// before the check by units, which the check again starts from.
pub(super) fn whole_again(
    sess: &mut Session,
    opts: &BuildOptions,
    dest: VirFor,
    whole: &CheckScope,
    before: (usize, usize),
    why: &str,
) -> Result<velt_vir::vir::Program, BuildError> {
    velt_sema::units_say(format_args!("built whole-program: {why}"));
    sess.sm.truncate(before.0);
    sess.diagnostics.truncate(before.1);
    sess.stubbed = false;
    sess.pending_kept = None;
    let checked = super::sema_stage::check_program(sess, opts, whole)?;
    super::lower_checked(sess, opts, dest, checked, None)
}

/// Load the program of a build in `scope`, which becomes the scope of a build by units when every
/// build goes by units (`all_std::by_units`), and a debug build (`all_std::by_default`; every
/// build with `VELT_UNITS=auto`) with a unit of std on disk where that pays ([`units_pay::pays`]).
/// Only the program's own load tells whether it pays; its root file's text tells it of most
/// programs before ([`names_much`]), and only one guessed wrong is loaded twice.
///
/// A build by units lowers what a check by units checks (`all_std`). With a unit on disk a debug
/// build calls what std's prebuilt objects define (`velt_sema::entries`); one that every build is
/// asked for compiles std with the program. A source generator's host is built apart, as a check by
/// units builds it.
pub(super) fn load(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &mut CheckScope,
) -> Result<velt_loader::Loaded, BuildError> {
    let where_it_pays = all_std::auto() || all_std::by_default(opts, scope);
    if sess.generator_build || !(all_std::by_units() || where_it_pays) {
        return super::load_stage(sess, opts, scope);
    }
    if all_std::by_units() {
        *scope = all_std::for_units(scope.clone(), opts)?;
        scope.prebuilt = false;
        return super::load_stage(sess, opts, scope);
    }
    let mut by_units = all_std::auto_units(scope.clone());
    if !by_units.units {
        return super::load_stage(sess, opts, scope);
    }
    // A debug build calls what std's prebuilt objects define, as a whole-program build does.
    by_units.prebuilt = scope.prebuilt && !scope.jit && !opts.release;
    let before = (sess.sm.files().count(), sess.diagnostics.len());
    let again = |sess: &mut Session| {
        sess.sm.truncate(before.0);
        sess.diagnostics.truncate(before.1);
        sess.stubbed = false;
        sess.units_unserved = None;
    };
    if all_std::always() || (!units_pay::known_not(opts) && names_much(opts)) {
        // Loaded for the unit at once. What it reports it reports again below, as the load of a
        // whole-program build does.
        let loaded = super::load_stage(sess, opts, &by_units);
        if let (Ok(loaded), None) = (loaded, sess.units_unserved) {
            if units_pay::pays(sess, opts, &loaded) {
                *scope = by_units;
                return Ok(loaded);
            }
        }
        again(sess);
        return super::load_stage(sess, opts, scope);
    }
    let loaded = super::load_stage(sess, opts, scope)?;
    if !units_pay::pays(sess, opts, &loaded) || !served(sess, &by_units, &loaded) {
        return Ok(loaded);
    }
    again(sess);
    *scope = by_units;
    super::load_stage(sess, opts, scope)
}

/// Is a unit on disk for the std that `loaded` has, a load of a whole-program build?
fn served(sess: &mut Session, by_units: &CheckScope, loaded: &velt_loader::Loaded) -> bool {
    let key = super::units_key::units_std_key(sess, by_units, loaded);
    key.is_some_and(|k| velt_sema::units_std_modules(k).is_some())
}

/// Does the text of the program's root file have the word `async` or `await`, and something that
/// brings more of std than every program has: an import, a request, JSON or a `catch`, and no `get
/// message()`, which std's unit can't serve? A guess at
/// [`units_pay::pays`] before the program is loaded, which tells whether to load it for std's unit
/// or for a whole-program build: the two load std differently, and a wrong guess costs a second
/// load, a seventh of the build of the smallest programs. A server's root file starts it, so it has
/// them.
fn names_much(opts: &BuildOptions) -> bool {
    let read = || std::fs::read_to_string(&opts.input).ok();
    let text = opts.root_source.clone().or_else(read).unwrap_or_default();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    has(&["async", "await"])
        && has(&["import", "fetch(", "JSON", "catch"])
        && !has(&["get message("])
}
