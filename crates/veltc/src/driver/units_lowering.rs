//! A build by units whose lowering meets what its check left out: by units, the std functions
//! the check's walk didn't reach are std's unit's stubs, and where the walk misses one lowering
//! needs, lowering refuses (`velt_vir::refusing`). Such a program is checked and lowered again
//! whole-program, never an internal compiler error.

use super::{all_std, BuildError, BuildOptions, CheckScope, Session, VirFor};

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
    // A debug build calls what std's prebuilt objects define, as a whole-program build does.
    by_units.prebuilt = scope.prebuilt && !scope.jit && !opts.release;
    load_where_it_pays(sess, opts, scope, by_units, super::load_stage)
}

/// Load the program of a `velt check` in `scope`, which becomes the scope of a check by units with
/// a unit of std on disk where that pays (`all_std::check_by_default`, [`load_where_it_pays`]).
pub(super) fn load_check(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &mut CheckScope,
) -> Result<velt_loader::Loaded, BuildError> {
    let where_it_pays = all_std::auto() || all_std::check_by_default(opts, scope);
    if sess.generator_build || scope.units || !where_it_pays || all_std::wanted() {
        return super::load_modules(sess, opts, scope);
    }
    let by_units = all_std::auto_units(scope.clone());
    load_where_it_pays(sess, opts, scope, by_units, super::load_modules)
}

/// Load the program with `load`, in the scope `by_units` where std's unit on disk pays ([`pays`]),
/// which `scope` then is. Only the program's own load tells; its root file's text tells it of most
/// programs before ([`names_tasks`]), and only one guessed wrong is loaded twice.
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
        sess.sm.truncate(before.0);
        sess.diagnostics.truncate(before.1);
        sess.stubbed = false;
        sess.units_unserved = None;
    };
    if names_tasks(opts, scope) {
        // Loaded for the unit at once. What it reports it reports again below, as the load of a
        // whole-program check does.
        let loaded = load(sess, opts, &by_units);
        if let (Ok(loaded), None) = (loaded, sess.units_unserved) {
            if pays(&loaded, scope) {
                *scope = by_units;
                return Ok(loaded);
            }
        }
        again(sess);
        return load(sess, opts, scope);
    }
    let loaded = load(sess, opts, scope)?;
    if !pays(&loaded, scope) || !served(sess, &by_units, &loaded) {
        return Ok(loaded);
    }
    again(sess);
    *scope = by_units;
    load(sess, opts, scope)
}

/// Does `loaded`, the program's load in `scope`, take less to check from std's unit than whole? The one place that decides it, from the program's modules alone, before
/// anything is checked.
///
/// Reading the unit costs the same whatever the program is, about 80 M instructions, and what it
/// saves is the check of the std the program reaches. A check is sooner from it when the program
/// loads much of std ([`LOADS_MUCH`]): a server does, and one that only sleeps doesn't. A build
/// lowers too: one of a program with `async` code reaches the executor at the least
/// ([`runs_tasks`]), and one without is built sooner whole however large it is (#5249).
fn pays(loaded: &velt_loader::Loaded, scope: &CheckScope) -> bool {
    let much = || {
        let std = loaded
            .modules
            .iter()
            .filter(|m| m.is_std && !m.ast.items.is_empty());
        std.count() >= LOADS_MUCH
    };
    let sooner = match scope.check_only {
        true => much(),
        false => runs_tasks(loaded),
    };
    if !sooner {
        return false;
    }
    // One the unit can't serve would be checked again.
    let refused = velt_sema::may_have_error_message_getters(&loaded.modules);
    if refused {
        velt_sema::units_say(format_args!(
            "whole-program: `get message()` on a class extending `Error`"
        ));
    }
    !refused
}

/// How many modules of std a program loads from which on its check costs less from std's unit
/// (#7066): of fifteen programs without `async` code with 183 (what every one loads) to 716, those
/// with up to 299 cost up to 1.9 times as much from it, and those with 331 and more the same or
/// less. Those with `async` code are no different.
const LOADS_MUCH: usize = 320;

/// Is a unit on disk for the std that `loaded` has, a load of a whole-program build?
fn served(sess: &mut Session, by_units: &CheckScope, loaded: &velt_loader::Loaded) -> bool {
    let key = super::units_key::units_std_key(sess, by_units, loaded);
    key.is_some_and(|k| velt_sema::units_std_modules(k).is_some())
}

/// Does the text of the program's root file have the word `async` or `await`, no `get message()`,
/// and for a check something that brings more of std than a program has by itself, an import or a
/// `fetch`? A guess at [`pays`] before the program is loaded, which tells whether to load it for
/// std's unit or for a whole-program build: the two load std differently, and a wrong guess costs
/// a second load. A server's root file starts it, so it has them.
fn names_tasks(opts: &BuildOptions, scope: &CheckScope) -> bool {
    let read = || std::fs::read_to_string(&opts.input).ok();
    let text = opts.root_source.clone().or_else(read).unwrap_or_default();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    has(&["async", "await"])
        && !has(&["get message("])
        && (!scope.check_only || has(&["import", "fetch("]))
}

/// Does code outside std have an `async` function? (An `await` is in one: a module with a
/// top-level `await` is parsed into an `async` main.) Such a program runs on the
/// executor, whose part of std costs more to check than reading std's unit does, however small the
/// program is (measured on #5249).
fn runs_tasks(loaded: &velt_loader::Loaded) -> bool {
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
