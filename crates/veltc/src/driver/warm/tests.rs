//! The warm build's own tests: what it does with an internal error.

use super::*;

/// An internal error on the warm path (a VIR verification failure) is the warm path's: the
/// save is built cold, and the reason given is its first line, not the program it dumps.
#[test]
fn an_internal_error_on_the_warm_path_builds_cold() {
    let mut sess = Session::new();
    let failed = Err(BuildError::Ice(
        "VIR verification failed: fn#2 _V3run bb1\nfn#0 …\nfn#1 …".into(),
    ));
    assert!(matches!(warm_lowered(&mut sess, failed), Ok(None)));
    let why = sess.warm_refused.take().unwrap_or_default();
    assert!(why.contains("VIR verification failed"), "{why}");
    assert!(!why.contains('\n'), "{why}");
}
