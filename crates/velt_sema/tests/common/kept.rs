//! A kept check, and edits of one function of it.

use super::programs::load_src;
use velt_sema::generated::GenInput;
use velt_sema::{check_generating_kept, CheckOptions, Checked, KeptCheck};

pub fn kept(src: &str) -> KeptCheck {
    let l = load_src(src);
    let modules = l.modules;
    let input = GenInput::default();
    let options = CheckOptions::default();
    let ((out, diags), pending) =
        check_generating_kept(&modules, l.root, options, &input, &[], None, None);
    assert!(
        matches!(out, Some(Checked::Program(_))),
        "the program checks: {diags:?}"
    );
    let pending = pending.expect("a kept check");
    // SAFETY: `modules` is the vector the check was given, alive and unchanged since.
    let kept = unsafe { pending.adopt(modules, vec![], None) };
    let kept = kept.ok().expect("the same modules");
    kept.prepare(&Default::default());
    kept
}

/// `code` as long as any other here: an edit that moves the definitions after it is shifted by the driver,
/// which these tests go without.
pub fn padded(code: &str) -> String {
    assert!(code.len() <= 48, "{code}");
    format!("{code:<48}")
}

/// A reload of `src` with `from` ([`padded`]) replaced in function `f`.
pub fn reload(
    kept: &KeptCheck,
    src: &str,
    f: &str,
    (from, to): (&str, &str),
) -> Result<(), String> {
    let from = padded(from);
    assert_eq!(src.matches(&from).count(), 1, "{from}");
    let l = load_src(&src.replacen(&from, &padded(to), 1));
    let names = [("main".to_string(), f.to_string())];
    kept.prepare(&Default::default());
    let r = kept.reload(&l.modules, l.root, &names, (CheckOptions::default(), &[]));
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// `why`, of a [`reload`] that goes by the kept modes.
pub fn asked_for(
    kept: &KeptCheck,
    src: &str,
    f: &str,
    (from, to): (&str, &str),
    why: impl Fn(&KeptCheck) -> Option<String>,
) -> Option<String> {
    reload(kept, src, f, (from, to)).unwrap_or_else(|e| panic!("{to}: {e}"));
    assert_eq!(kept.over_the_whole_program(), None, "{to}: the modes");
    why(kept)
}

/// Each of `edits` of function `far`: what replaces `HERE;`, and `why`, all of one kept check; and taken out again,
/// from a kept check that has it.
pub fn each_of(
    src: &str,
    edits: &[(&str, Option<&str>)],
    why: impl Fn(&KeptCheck) -> Option<String>,
) {
    let src = src.replace("HERE;", &padded("n += 1;"));
    let one = kept(&src);
    let told: Vec<_> = (edits.iter())
        .map(|(to, _)| asked_for(&one, &src, "far", ("n += 1;", to), &why))
        .collect();
    let expected: Vec<_> = (edits.iter())
        .map(|(_, why)| why.map(str::to_string))
        .collect();
    assert_eq!(told, expected);
    for (to, expected) in edits {
        let with = src.replacen(&padded("n += 1;"), &padded(to), 1);
        let back = asked_for(&kept(&with), &with, "far", (to, "n += 1;"), &why);
        assert_eq!(back.as_deref(), *expected, "{to} taken out");
    }
}
