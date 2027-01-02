//! A build by units whose lowering meets what its check left out: by units, the std functions
//! the check's walk didn't reach are std's unit's stubs, and where the walk misses one lowering
//! needs, lowering refuses (`velt_vir::refusing`). Such a program is checked and lowered again
//! whole-program, never an internal compiler error. So is one whose lowering reports errors: only
//! those that a whole-program build of it reports too are the program's.

use super::units_background::Lacks;
use super::{all_std, units_pay, BuildError, BuildOptions, CheckScope, Session, VirFor};

/// `f`, a lowering: with `refusing`, one whose internal errors are its refusal.
pub(super) fn lower<T>(refusing: bool, f: impl FnOnce() -> T) -> Result<T, velt_vir::Refusal> {
    match refusing {
        true => velt_vir::refusing(f),
        false => Ok(f()),
    }
}

/// What a lowering ends with that isn't refused: the program, or the errors it reports.
type Lowered = Result<velt_vir::vir::Program, Vec<velt_common::Diagnostic>>;

/// What a [`lower`] gave: a refusal, or an error it reports, sets `refused` to why where the caller
/// asked for it (and gives no program); else a refusal is the internal error it was.
pub(super) fn refused(
    lowered: Result<Result<Lowered, BuildError>, velt_vir::Refusal>,
    refused: Option<&mut Option<String>>,
) -> Result<Lowered, BuildError> {
    let (why, slot) = match (lowered, refused) {
        (Ok(Ok(Err(errors))), Some(slot)) => match errors.first() {
            Some(first) => (format!("lowering reports `{}`", first.message), slot),
            None => return Ok(Err(errors)),
        },
        (Ok(lowered), _) => return lowered,
        (Err(refusal), Some(slot)) => (refusal.0, slot),
        (Err(refusal), None) => return Err(BuildError::Ice(refusal.0)),
    };
    *slot = Some(why);
    Err(BuildError::Ice("lowering refused".into()))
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

/// What a load is given beside its options ([`Session::next_load`]).
#[derive(Default)]
pub(crate) struct NextLoad {
    /// The program was loaded before, by loads that parsed so many files of it.
    pub(super) before: Option<usize>,
    /// What that load, which was thrown away, parsed of the program.
    pub(super) parsed: velt_loader::ParsedFiles,
    /// It ends once it has so much of the program's source (`velt_loader::LoadOptions::stop_above`).
    pub(super) stop_above: Option<usize>,
}

impl Session {
    /// The program is loaded again in place of `loaded`, whose files are those of the session from `files` on:
    /// the next load has what this one parsed of the program.
    pub(super) fn load_again(&mut self, loaded: &mut velt_loader::Loaded, files: usize) {
        self.next_load.before = Some(loaded.state.parses);
        self.next_load.parsed = loaded.parsed(&self.sm);
        self.sm.truncate(files);
    }
}

/// Load the program of a build in `scope`, which becomes the scope of a build by units when every
/// build goes by units (`all_std::by_units`), and with a unit of std on disk where that pays
/// ([`load_where_it_pays`]): a debug build unless `VELT_UNITS` says otherwise, and so a release build
/// of a toolchain that carries a unit.
///
/// A build by units lowers what a check by units checks (`all_std`). With a unit on disk a debug
/// build calls what std's prebuilt objects define (`velt_sema::entries`); one that every build is
/// asked for compiles std with the program.
pub(super) fn load(
    sess: &mut Session,
    opts: &BuildOptions,
    dest: VirFor,
    scope: &mut CheckScope,
) -> Result<velt_loader::Loaded, BuildError> {
    super::units_key::for_release(opts, opts.release && !sess.generator_build);
    if sess.generator_build {
        // The executable host always brings the generator protocol, even when its short
        // root has none of the signs of a large build in `units_pay`. Use a prepared unit
        // directly, with the usual whole-program fallback. Never make one inside a check.
        // Std's own virtual host is an extra std module the unit doesn't contain. The
        // JIT host and the separate worlds that make prebuilt objects stay whole too.
        if dest == VirFor::Link
            && all_std::auto(opts.release)
            && opts
                .input
                .parent()
                .zip(velt_loader::std_root())
                .is_some_and(|(dir, std)| !velt_loader::in_std(dir, &std))
        {
            // `check_generator_host` must see every call in the VIR to check purity.
            scope.prebuilt = false;
            *scope = all_std::auto_units(scope.clone());
        }
        return super::load_stage(sess, opts, scope);
    }
    // A library's start is std's and no part of std's unit.
    if opts.emit.library() || !(all_std::by_units() || all_std::auto(opts.release)) {
        return super::load_stage(sess, opts, scope);
    }
    // `velt dev`'s check has a unit of its own, by its key, which nothing makes ([`lacks`]).
    if scope.jit && !all_std::by_units() && !all_std::always() {
        return super::load_stage(sess, opts, scope);
    }
    if all_std::by_units() {
        *scope = all_std::for_units(scope.clone(), opts)?;
        scope.prebuilt = false;
        return super::load_stage(sess, opts, scope);
    }
    let mut by_units = all_std::auto_units(scope.clone());
    // A build calls what std's prebuilt objects define, as a whole-program build does.
    by_units.prebuilt = scope.prebuilt && !scope.jit;
    load_where_it_pays(sess, opts, scope, by_units, super::load_stage)
}

/// Load the program of a `velt check` in `scope`, which becomes the scope of a check by units with
/// a unit of std on disk where that pays ([`load_where_it_pays`]).
pub(super) fn load_check(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &mut CheckScope,
) -> Result<velt_loader::Loaded, BuildError> {
    let whole = sess.generator_build || scope.modules_read;
    if whole || scope.units || !all_std::auto(false) || all_std::wanted() {
        return super::load_modules(sess, opts, scope);
    }
    let by_units = all_std::auto_units(scope.clone());
    load_where_it_pays(sess, opts, scope, by_units, super::load_modules)
}

/// Load the program with `load`, in the scope `by_units` where std's unit on disk pays
/// ([`units_pay::pays`]), which `scope` then is. Only the program's own load tells; its root file's
/// text tells it of most programs before ([`units_pay::loads_for_unit`]). One that nothing is known of
/// goes on by the unit it was loaded for: loading it again costs more than the unit can.
fn load_where_it_pays(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &mut CheckScope,
    mut by_units: CheckScope,
    load: impl Fn(&mut Session, &BuildOptions, &CheckScope) -> Result<velt_loader::Loaded, BuildError>,
) -> Result<velt_loader::Loaded, BuildError> {
    // None is on disk.
    if !by_units.units {
        let loaded = load(sess, opts, scope)?;
        if sess.has_errors() {
            return Ok(loaded);
        }
        let large = units_pay::is_large(sess, opts, &loaded);
        let mut note = units_pay::Note::of(opts, scope).for_size(large);
        let mut why = units_pay::none_wanted(scope, &note, &loaded);
        if why.is_none() {
            by_units.units = true;
            let key = super::units_key::units_std_key(sess, &by_units, &loaded);
            if scope.check_only {
                note = note.of_std(key);
            }
            why = units_pay::none_wanted_by_rounds(scope, &note);
            if why.is_none() {
                lacks(opts, scope, key, Lacks::Facts);
            }
        }
        if let Some(why) = why {
            velt_sema::units_say(format_args!(
                "no unit is there, and none is made for this program: {why}"
            ));
        }
        return Ok(loaded);
    }
    let before = (sess.sm.files().count(), sess.diagnostics.len());
    let again = |sess: &mut Session, mut loaded: velt_loader::Loaded, scope: &CheckScope| {
        sess.load_again(&mut loaded, before.0);
        drop(loaded);
        sess.diagnostics.truncate(before.1);
        sess.stubbed = false;
        sess.units_unserved = None;
        load(sess, opts, scope)
    };
    let note = units_pay::Note::of(opts, scope);
    let for_unit = units_pay::loads_for_unit(opts, scope, &note);
    let pays = |sess: &mut Session, scope: &CheckScope, loaded: &velt_loader::Loaded| {
        let mut note = note.clone();
        // What a check's note tells of rounds is of one unit, whose key only a load tells.
        if units_pay::asks_rounds(scope, &note, loaded, for_unit) {
            note = note.of_std(super::units_key::units_std_key(sess, &by_units, loaded));
        }
        units_pay::pays(sess, opts, scope, &note, loaded, for_unit)
    };
    if for_unit {
        sess.std_file_list.begin();
        // Loaded for the unit at once. What it reports it reports again below, as the load of a
        // whole-program check does. A large program that is to go whole is told by its size, and
        // the load ends there.
        sess.next_load.stop_above = units_pay::stops_above(&note);
        let loaded = match load(sess, opts, &by_units) {
            Ok(loaded) => loaded,
            Err(_) => {
                sess.sm.truncate(before.0);
                sess.diagnostics.truncate(before.1);
                (sess.stubbed, sess.units_unserved) = (false, None);
                return load(sess, opts, scope);
            }
        };
        match (pays(sess, scope, &loaded), sess.units_unserved) {
            (true, None) => {
                *scope = by_units;
                return Ok(loaded);
            }
            (true, Some(_)) => {
                super::units_key::say_unusable(opts);
                lacks(opts, scope, sess.units_key, Lacks::Facts);
            }
            (false, _) => {}
        }
        return again(sess, loaded, scope);
    }
    let loaded = load(sess, opts, scope)?;
    // One with syntax errors ends at them: nothing of it is checked.
    if sess.has_errors() || !pays(sess, scope, &loaded) {
        return Ok(loaded);
    }
    if !served(sess, &by_units, &loaded) {
        all_std::say_unserved();
        super::units_key::say_unusable(opts);
        lacks(opts, scope, sess.units_key, Lacks::Facts);
        return Ok(loaded);
    }
    *scope = by_units;
    again(sess, loaded, scope)
}

/// A build or check of `opts` in `scope` lacks the unit of the std of `key`: one is made in the
/// background, for a later one. Not for those that no such unit serves.
pub(super) fn lacks(opts: &BuildOptions, scope: &CheckScope, key: Option<u64>, what: Lacks) {
    let release = opts.release && !scope.check_only;
    let alone = super::units_key::by_the_toolchain();
    if all_std::auto(release) && !alone && opts.target.is_none() && !scope.jit {
        super::units_background::want_std(key, what);
    }
}

/// Is a unit on disk for the std that `loaded` has, a load of a whole-program build?
fn served(sess: &mut Session, by_units: &CheckScope, loaded: &velt_loader::Loaded) -> bool {
    let key = super::units_key::units_std_key(sess, by_units, loaded);
    key.is_some_and(|k| velt_sema::units_std_modules(k).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::{Diagnostic, Span};

    fn error() -> Lowered {
        Err(vec![Diagnostic::error("no such value", Span::DUMMY)])
    }

    /// An error of a lowering by units may be of what its check left out, so it is shown only when
    /// the whole-program build that follows has it too.
    #[test]
    fn an_error_of_a_lowering_by_units_is_asked_of_a_whole_build() {
        let mut why = None;
        assert!(refused(Ok(Ok(error())), Some(&mut why)).is_err());
        assert_eq!(why.as_deref(), Some("lowering reports `no such value`"));
        // That build's own are the program's.
        assert!(matches!(refused(Ok(Ok(error())), None), Ok(Err(e)) if e.len() == 1));
    }

    #[test]
    fn a_refusal_is_asked_of_a_whole_build_and_else_an_internal_error() {
        let refusal = || Err(velt_vir::Refusal("a stub".into()));
        let mut why = None;
        assert!(refused(refusal(), Some(&mut why)).is_err());
        assert_eq!(why.as_deref(), Some("a stub"));
        assert!(matches!(refused(refusal(), None), Err(BuildError::Ice(e)) if e == "a stub"));
    }
}
