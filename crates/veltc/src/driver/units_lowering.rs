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
/// build with `VELT_UNITS=auto`) with a unit of std on disk where that pays ([`runs_tasks`]). Only the program's own load tells whether it pays, so
/// such a program is loaded a second time, and one that would lose by the unit pays nothing for
/// the question.
///
/// A build by units lowers what a check by units checks (`all_std`); std's prebuilt objects are
/// built from the whole-program check's std, so such a build compiles std with the program. A
/// source generator's host is built apart, as a check by units builds it.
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
    } else {
        let before = (sess.sm.files().count(), sess.diagnostics.len());
        let loaded = super::load_stage(sess, opts, scope)?;
        if !runs_tasks(&loaded) {
            return Ok(loaded);
        }
        let by_units = all_std::auto_units(scope.clone());
        if !by_units.units {
            return Ok(loaded);
        }
        sess.sm.truncate(before.0);
        sess.diagnostics.truncate(before.1);
        *scope = by_units;
    }
    scope.prebuilt = false;
    super::load_stage(sess, opts, scope)
}

/// Does code outside std have an `async` function? (An `await` is in one: a module with a
/// top-level `await` is parsed into an `async` main.) Such a program runs on the
/// executor, whose part of std costs a build more to check than reading std's unit does, however
/// small the program is. One without is built sooner with only the std it reaches checked, however
/// large it is (measured on #5249).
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
