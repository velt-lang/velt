//! The compiler's pipeline thread: every stage runs on one thread with a large stack.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use velt_common::{give_up, ice, SourceMap, Span};

use super::{BuildError, Session};

/// Stack for the pipeline thread (reserved, not committed, until used). At least the parser's,
/// so the modules are parsed on it instead of each on a thread of its own.
pub(super) const PIPELINE_STACK_BYTES: usize = 256 << 20;

/// Run a pipeline stage on the dedicated large-stack thread. The build cache's small entries it
/// stores (compiled functions, parsed std modules) are written together when it ends
/// ([`velt_build_cache::Cache::batch`]), before `velt run` starts the program.
pub(super) fn on_pipeline_thread<T: Send>(
    sess: &mut Session,
    stage: impl FnOnce(&mut Session) -> Result<T, BuildError> + Send,
) -> Result<T, BuildError> {
    let _batch = crate::build_cache::batch();
    let stage = |sess: &mut Session| match sess.stop.clone() {
        None => located(sess, stage),
        Some(token) => {
            let done = give_up::until(&token, || located(sess, stage));
            done.unwrap_or_else(|| Err(stopped()))
        }
    };
    std::thread::scope(|s| {
        let parse_here = || velt_syntax::with_stack_of(PIPELINE_STACK_BYTES, || stage(sess));
        let spawned = std::thread::Builder::new()
            .name("velt-compile".into())
            .stack_size(PIPELINE_STACK_BYTES)
            .spawn_scoped(s, parse_here);
        match spawned {
            Ok(handle) => handle.join().unwrap_or_else(|panic| resume_unwind(panic)),
            Err(e) => Err(BuildError::Failed(format!(
                "cannot start the compiler thread: {e}"
            ))),
        }
    })
}

/// What a stage gives that was told to stop ([`Session::stop`]).
pub(super) fn stopped() -> BuildError {
    BuildError::Failed("the build was told to stop".into())
}

/// `stage` of `sess`: when it stops with an internal error, the panic's message is followed by the
/// part of the program it was at ([`whereabouts`]).
fn located<T>(sess: &mut Session, stage: impl FnOnce(&mut Session) -> T) -> T {
    let stage = || vpm::steady::while_files_stay(|| stage(sess));
    match catch_unwind(AssertUnwindSafe(stage)) {
        Ok(done) => done,
        Err(panic) => {
            print_whereabouts(&sess.sm);
            resume_unwind(panic)
        }
    }
}

/// What [`located`] does, for a stage that has the session's source map: from here to its end.
pub(super) struct Located<'a>(pub(super) &'a SourceMap);

impl Drop for Located<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            print_whereabouts(self.0);
        }
    }
}

/// Prints and forgets where the panic under way was, if anything noted it and it is one: work that was
/// told to stop unwinds too.
fn print_whereabouts(sm: &SourceMap) {
    if give_up::stopping() {
        return;
    }
    for line in whereabouts(&ice::take(), sm) {
        eprintln!("  = note: {line}");
    }
}

/// What the compiler was working on when a panic went through `places` (the innermost first): the
/// function and where in it, then, when that isn't in the program's own files, the innermost place
/// that is.
fn whereabouts(places: &[ice::Place], sm: &SourceMap) -> Vec<String> {
    let std = velt_loader::std_root();
    let own = |span: Span| {
        let path = &sm.get(span.file).path;
        !std.as_ref().is_some_and(|std| path.starts_with(std))
    };
    let known = |span: Span| span != Span::DUMMY;
    let line = |at: &[ice::Place]| {
        let function = at.iter().find(|p| !p.name.is_empty());
        let span = at.iter().map(|p| p.span).find(|s| known(*s));
        let doing = function.map(|p| format!("{} `{}`", p.doing, p.name));
        let place = span.map(|span| {
            let (line, col) = sm.line_col(span.file, span.lo);
            let path = sm.get(span.file).path.display();
            format!("{path}:{line}:{col}")
        });
        match (doing, place) {
            (Some(doing), Some(place)) => Some(format!("while {doing}, at {place}")),
            (Some(doing), None) => Some(format!("while {doing}")),
            (None, Some(place)) => Some(format!("at {place}")),
            (None, None) => None,
        }
    };
    let mut out: Vec<String> = line(places).into_iter().collect();
    let first = places.iter().position(|p| known(p.span));
    let mine = places.iter().position(|p| known(p.span) && own(p.span));
    if let Some(at) = mine.filter(|_| mine != first) {
        out.extend(line(&places[at..]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_internal_error_names_the_function_and_the_programs_own_line() {
        let mut sm = SourceMap::default();
        let main = sm.add("main.velt", "a\nbc\n".to_string());
        let std = velt_loader::std_root().expect("the repository's std");
        let lib = sm.add(std.join("x.velt"), "\n\nz".to_string());
        let place = |doing, name: &str, file, lo| ice::Place {
            doing,
            name: name.into(),
            span: Span::new(file, lo, lo + 1),
        };
        let user = [place("", "", main, 3), place("checking", "f", main, 0)];
        assert_eq!(
            whereabouts(&user, &sm),
            ["while checking `f`, at main.velt:2:2"]
        );
        let mut both = vec![place("lowering", "std/x::g", lib, 2)];
        both.extend(user);
        let notes = whereabouts(&both, &sm);
        assert!(
            notes[0].starts_with("while lowering `std/x::g`, at "),
            "{notes:?}"
        );
        assert!(notes[0].ends_with("x.velt:3:1"), "{notes:?}");
        assert_eq!(notes[1], "while checking `f`, at main.velt:2:2");
        let glue = ice::Place {
            doing: "optimizing",
            name: "f".into(),
            span: Span::DUMMY,
        };
        assert_eq!(whereabouts(&[glue], &sm), ["while optimizing `f`"]);
        assert!(whereabouts(&[], &sm).is_empty());
    }
}
