//! Test-only checks of the same parsed input. Like generator rounds, these share the
//! loader's append-only std batches and source map. Each gets fresh generated code,
//! diagnostics and checking state. The outer command returns the normal check.
use super::{rounds, CheckOptions, Rounds, Session, SourceModule, StdLoad};
use velt_sema::body_order::{report_path, with, Order};

#[allow(clippy::too_many_arguments)]
pub(super) fn compare(
    sess: &mut Session,
    modules: &[SourceModule],
    root: usize,
    options: (CheckOptions, Option<&vpm::PackageGraph>),
    more: &mut Option<&mut StdLoad>,
    kept: &velt_sema::StdLoads,
    (before, ok): (usize, bool),
) {
    report(sess, before, ok);
    for name in std::env::var("VELT_BODY_ORDERS")
        .unwrap_or_default()
        .split(',')
    {
        let Some(order) = Order::parse(name) else {
            continue;
        };
        with(order, || {
            let mut other = Session::new();
            other.sm = std::mem::take(&mut sess.sm);
            other.later_globals = sess.later_globals.clone();
            other.unit_objects = sess.unit_objects.clone();
            other.stubbed = sess.stubbed;
            let program = rounds(
                &mut other,
                modules,
                root,
                options,
                &mut Rounds::default(),
                (more, kept),
            );
            report(&other, 0, program.is_some());
            sess.sm = other.sm;
        });
    }
}

fn report(sess: &Session, before: usize, ok: bool) {
    let Some(path) = report_path("reports") else {
        return;
    };
    let mut text = format!("{ok}\n");
    for d in &sess.diagnostics[before..] {
        text.push_str(&d.render(&sess.sm));
        text.push('\n');
    }
    if let Err(e) = std::fs::write(&path, text) {
        eprintln!("velt: cannot write {}: {e}", path.display());
    }
}
