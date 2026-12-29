//! A git package without `c-headers.json`: nobody published it, so its declarations are checked where it
//! is used, against the headers of its commit. (A registry package's error is in the unit tests of
//! `native::headers`.)

use super::*;

#[test]
fn a_git_package_without_a_record_is_checked_against_its_headers() {
    let Some(zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = dir.path().join("home");
    let files = [("native/own.h", OWN_H)];
    // Of another type than the header's.
    let right = format!("{DECLS}{LEN}");
    let wrong = right.replace("thing_free(t: Ptr<thing>)", "thing_free(t: Ptr<u8>)");
    assert_ne!(wrong, right);
    project(dir.path(), NATIVE, &wrong, &files, ALLOW);
    let bind = dir.path().join("bind");
    git(&bind, &["init", "-q", "-b", "main"]);
    git(&bind, &["add", "-A"]);
    git(&bind, &["commit", "-q", "-m", "wrong"]);
    depend_by_git(dir.path());
    let out = output(&check_from_git_with(dir.path(), &home, &zig));
    assert!(
        out.contains("error: parameter 1 of C function `thing_free` is `thing *` in own.h:4, not the declaration's `Ptr<u8>`"),
        "{out}"
    );
    assert_eq!(out.matches("error:").count(), 1, "{out}");

    std::fs::write(bind.join("src/lib.velt"), right).unwrap();
    git(&bind, &["commit", "-q", "-am", "right"]);
    let o = check_from_git_with(dir.path(), &home, &zig);
    assert!(o.status.success(), "{}", output(&o));
    assert!(output(&o).contains("headers checked"), "{}", output(&o));
}
