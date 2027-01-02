//! `VELT_DEV_REASONS=1`: every reason a save has to restart, not only the first found, which is the one
//! `velt dev` says. For measuring what a change of the rules frees; it compares the whole program once more.

use velt_codegen_cl::DevSession;
use velt_vir::vir::Program;
use velt_vir::CountedSeed;

/// Is this asked for?
pub(super) fn asked() -> bool {
    std::env::var_os("VELT_DEV_REASONS").is_some_and(|v| v == "1")
}

/// Says why `program`, which counts `next`, can't take the place of what `session` runs, which counts `running`.
pub(super) fn say(
    session: &DevSession,
    program: &Program,
    (running, next): (&CountedSeed, Option<&CountedSeed>),
) {
    let mut all = next.map_or(vec![], |next| running.representation_changes(next));
    all.extend(session.reasons(program));
    for why in all {
        crate::style::line(format_args!("velt dev: restarts, as {why}"));
    }
}
