use super::*;
use crate::manifest::Manifest;

fn spec(url: &str, reference: GitRef, subdir: Option<&str>) -> GitSpec {
    GitSpec {
        url: url.into(),
        reference,
        subdir: subdir.map(str::to_string),
    }
}

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn urls_and_commits_are_checked() {
    for ok in [
        "https://github.com/a/b",
        "http://localhost:8080/a.git",
        "ssh://git@host/a/b",
        "git@github.com:a/b.git",
        "file:///srv/repo",
    ] {
        assert!(check_url(ok).is_ok(), "{ok}");
    }
    for bad in [
        "github.com/a/b",
        "-uhttps://x",
        "ext::sh -c id",
        "https://h/r#x",
        "https://h/a b",
        "/srv/repo",
    ] {
        assert!(check_url(bad).is_err(), "{bad}");
    }
    // Credentials would be printed and written to the lock.
    for secret in [
        "https://user:s3cretTOKEN@github.com/a/b",
        "https://ghp_TOKEN@github.com/a/b",
        "ssh://git:pw@host/a/b",
    ] {
        let err = check_url(secret).unwrap_err();
        assert!(err.contains("can't hold credentials"), "{secret}: {err}");
    }
    assert!(check_url("ssh://git@github.com/a/b").is_ok());
    assert!(is_commit(COMMIT));
    assert!(!is_commit("0123456"));
    assert!(!is_commit(&COMMIT.to_uppercase()));
}

#[test]
fn manifests_check_the_git_fields() {
    let read = |dep: &str| {
        Manifest::parse(&format!(
            "export const pkg: Package = {{ name: \"app\", version: \"0.1.0\", dependencies: {{ x: {dep} }} }};"
        ))
    };
    let ok = read(r#"{ git: "https://h/r", branch: "main", path: "packages/x" }"#).unwrap();
    assert_eq!(
        ok.dependencies["x"].git(),
        Some(spec(
            "https://h/r",
            GitRef::Branch("main".into()),
            Some("packages/x")
        ))
    );
    for (dep, message) in [
        (r#"{ branch: "main" }"#, "`branch` needs a `git` repository"),
        (
            r#"{ git: "https://h/r", branch: "a", tag: "b" }"#,
            "`branch` and `tag` both name a commit",
        ),
        (
            r#"{ git: "https://h/r", rev: "abc123" }"#,
            "`rev` must be a full commit hash",
        ),
        (
            r#"{ git: "https://h/r", path: "../x" }"#,
            "with `git`, `path` is a `/`-separated directory inside the repository",
        ),
        (
            r#"{ git: "https://h/r", path: "C:/x" }"#,
            "with `git`, `path` is a `/`-separated directory inside the repository",
        ),
        (
            r#"{ git: "https://h/r", rev: "0123456789ABCDEF0123456789abcdef01234567" }"#,
            "in lowercase hex (40 digits, or 64 for SHA-256)",
        ),
        (r#"{ git: "h/r" }"#, "is not a git repository URL"),
    ] {
        let err = read(dep).unwrap_err();
        assert!(err.contains(message), "{dep}: {err}");
    }
    // Written back as read, for `velt add` and `velt manifest --json`.
    let text = ok.to_velt();
    assert!(
        text.contains(r#"x: { git: "https://h/r", branch: "main", path: "packages/x" }"#),
        "{text}"
    );
    assert_eq!(ok.to_json()["dependencies"]["x"]["branch"], "main");
}

#[cfg(unix)]
#[test]
fn links_must_resolve_inside_the_checkout() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let tree = tmp.path().join("tree");
    std::fs::create_dir_all(tree.join("lib/src")).unwrap();
    std::fs::create_dir_all(tree.join("d")).unwrap();
    std::fs::write(tree.join("lib/src/real.velt"), "\n").unwrap();
    // Inside: a sibling, a parent's child, a link to a directory link, one that dangles inside.
    symlink("real.velt", tree.join("lib/src/same.velt")).unwrap();
    symlink("../lib", tree.join("d/lib")).unwrap();
    symlink("d/lib/src", tree.join("srclink")).unwrap();
    symlink("not-yet", tree.join("lib/dangling")).unwrap();
    assert_eq!(check_links(&tree), Ok(()));

    let refused = |name: &str, target: &str| {
        let link = tree.join(name);
        symlink(target, &link).unwrap();
        let err = check_links(&tree).unwrap_err();
        std::fs::remove_file(&link).unwrap();
        assert!(
            err.contains(&format!("`{name}` that points out of the repository")),
            "{err}"
        );
    };
    refused("lib/src/leak.velt", "/etc/passwd");
    refused("lib/src/up.velt", "../../../outside/lib.velt");
    // `d/up` is the checkout's root, so `../x` through it leaves the checkout, though its text
    // alone (`d/up/../x`) looks as if it stays inside.
    symlink("..", tree.join("d/up")).unwrap();
    refused("chain", "d/up/../x");
    // A loop never ends.
    symlink("loop2", tree.join("loop1")).unwrap();
    symlink("loop1", tree.join("loop2")).unwrap();
    let err = check_links(&tree).unwrap_err();
    assert!(err.contains("that loops"), "{err}");
}

/// Lockfiles must survive a change of SHA-256 implementation or CPU. These sums were
/// computed independently over the path, NUL, little-endian length and contents of each file.
#[test]
fn locked_tree_checksums_are_stable() {
    let tmp = tempfile::tempdir().unwrap();
    let tree = tmp.path();
    assert_eq!(
        tree_checksum(tree).unwrap(),
        "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    std::fs::write(tree.join("a"), b"abc").unwrap();
    assert_eq!(
        tree_checksum(tree).unwrap(),
        "sha256:1f39b54dfe7a8572bbf00ba52800d767064f4a12621ce317b491a7e03e47ca48"
    );
    std::fs::write(tree.join("b"), (0..=255u8).collect::<Vec<_>>()).unwrap();
    assert_eq!(
        tree_checksum(tree).unwrap(),
        "sha256:cd3f244b2b15686e198c93c1b403e30928c6c832a8ba5db9907c7d815132bf27"
    );
    std::fs::write(tree.join("c"), vec![0xa5; 3 * 1024 * 1024 + 1]).unwrap();
    assert_eq!(
        tree_checksum(tree).unwrap(),
        "sha256:9713e48c10f8db59f3bf9b6207cf3e7c82ff24261c66708ebdb87891e42c3b7f"
    );
}

/// A link's text is hashed as git stores it, and a file's bytes as they are.
#[test]
fn a_tree_hashes_like_the_package_managers() {
    let tmp = tempfile::tempdir().unwrap();
    let tree = tmp.path();
    std::fs::create_dir_all(tree.join("a")).unwrap();
    std::fs::write(tree.join("a/x"), "hi").unwrap();
    let mut hasher = Sha256::new();
    hasher.update(b"a/x\0\x02\0\0\0\0\0\0\0hi");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../a/x", tree.join("b")).unwrap();
        hasher.update(b"b\0\x06\0\0\0\0\0\0\0../a/x");
    }
    let expected: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(tree_checksum(tree).unwrap(), format!("sha256:{expected}"));
}
