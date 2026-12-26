//! A build by units whose lowering meets what its check left out: by units, the std functions
//! the check's walk didn't reach are std's unit's stubs, and where the walk misses one lowering
//! needs, lowering refuses (`velt_vir::refusing`). Such a program is checked and lowered again
//! whole-program, never an internal compiler error.

use super::units_background::Lacks;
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
/// build with `VELT_UNITS=auto`) with a unit of std on disk where that pays
/// ([`load_where_it_pays`]).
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
        let loaded = super::load_stage(sess, opts, scope)?;
        match units_pay::none_wanted(scope, &loaded) {
            Some(why) => velt_sema::units_say(format_args!(
                "no unit is there, and none is made for this program: {why}"
            )),
            None => {
                by_units.units = true;
                let key = super::units_key::units_std_key(sess, &by_units, &loaded);
                lacks(opts, scope, key, Lacks::Facts);
            }
        }
        return Ok(loaded);
    }
    // A debug build calls what std's prebuilt objects define, as a whole-program build does.
    by_units.prebuilt = scope.prebuilt && !scope.jit && !opts.release;
    load_where_it_pays(sess, opts, scope, by_units, super::load_stage)
}

/// Load the program of a `velt check` in `scope`, which becomes the scope of a check by units with
/// `VELT_UNITS=auto` and a unit of std on disk where that pays ([`load_where_it_pays`]).
pub(super) fn load_check(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &mut CheckScope,
) -> Result<velt_loader::Loaded, BuildError> {
    if sess.generator_build || scope.units || !all_std::auto() || all_std::wanted() {
        return super::load_modules(sess, opts, scope);
    }
    let by_units = all_std::auto_units(scope.clone());
    load_where_it_pays(sess, opts, scope, by_units, super::load_modules)
}

/// Load the program with `load`, in the scope `by_units` where std's unit on disk pays
/// ([`units_pay::pays`]),
/// which `scope` then is. Only the program's own load tells; its root file's text tells it of most
/// programs before ([`units_pay::loads_for_unit`]), and only one guessed wrong is loaded twice.
fn load_where_it_pays(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &mut CheckScope,
    by_units: CheckScope,
    load: impl Fn(&mut Session, &BuildOptions, &CheckScope) -> Result<velt_loader::Loaded, BuildError>,
) -> Result<velt_loader::Loaded, BuildError> {
    // None is on disk.
    if !by_units.units {
        return load(sess, opts, scope);
    }
    let before = (sess.sm.files().count(), sess.diagnostics.len());
    let again = |sess: &mut Session| {
        velt_sema::units_say(format_args!("loaded again"));
        sess.sm.truncate(before.0);
        sess.diagnostics.truncate(before.1);
        sess.stubbed = false;
        sess.units_unserved = None;
    };
    let note = units_pay::Note::of(opts, scope);
    if units_pay::loads_for_unit(opts, &note) {
        // Loaded for the unit at once. What it reports it reports again below, as the load of a
        // whole-program check does.
        let loaded = load(sess, opts, &by_units);
        if let Ok(loaded) = loaded {
            match (
                units_pay::pays(sess, scope, &note, &loaded),
                sess.units_unserved,
            ) {
                (true, None) => {
                    *scope = by_units;
                    return Ok(loaded);
                }
                (true, Some(_)) => lacks(opts, scope, sess.units_key, Lacks::Facts),
                (false, _) => {}
            }
        }
        again(sess);
        return load(sess, opts, scope);
    }
    let loaded = load(sess, opts, scope)?;
    // One with syntax errors ends at them: nothing of it is checked.
    if sess.has_errors() || !units_pay::pays(sess, scope, &note, &loaded) {
        return Ok(loaded);
    }
    if !served(sess, &by_units, &loaded) {
        velt_sema::units_say(format_args!("no std unit on disk for these std sources"));
        lacks(opts, scope, sess.units_key, Lacks::Facts);
        return Ok(loaded);
    }
    again(sess);
    *scope = by_units;
    load(sess, opts, scope)
}

/// A build of `opts` in `scope` lacks the unit of the std of `key`: one is made in the background, for
/// a later build. Not for builds that no such unit serves.
pub(super) fn lacks(opts: &BuildOptions, scope: &CheckScope, key: Option<u64>, what: Lacks) {
    let asked = all_std::auto() || all_std::by_default(opts, scope);
    if asked && opts.target.is_none() && !scope.jit {
        super::units_background::want_std(key, what);
    }
}

/// Is a unit on disk for the std that `loaded` has, a load of a whole-program build?
fn served(sess: &mut Session, by_units: &CheckScope, loaded: &velt_loader::Loaded) -> bool {
    let key = super::units_key::units_std_key(sess, by_units, loaded);
    key.is_some_and(|k| velt_sema::units_std_modules(k).is_some())
}
