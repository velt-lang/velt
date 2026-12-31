use super::*;

/// Cut anywhere, or with any one bit of the front another way: nothing is read of it. (`handed::read`
/// answers for the version, `handed_tests.rs`.)
#[test]
fn a_file_that_is_not_whole_is_none() {
    let mut bytes = whole("a stamp\n", "a warning\n", b"the version");
    let version = |bytes: &[u8]| Some(parts(bytes)?.2.to_vec());
    let (stamp, said, _) = parts(&bytes).expect("whole");
    assert_eq!((&*stamp, &*said), ("a stamp\n", "a warning\n"));
    assert_eq!(version(&bytes).as_deref(), Some(&b"the version"[..]));
    let front = bytes.len() - "the version".len();
    for n in 0..front {
        assert_eq!(version(&bytes[..n]), None, "cut at {n}");
    }
    for n in 0..front * 8 {
        bytes[n / 8] ^= 1 << (n % 8);
        assert_eq!(version(&bytes), None, "bit {n}");
        bytes[n / 8] ^= 1 << (n % 8);
    }
}

/// The oldest go first; the program's own is about to be replaced and doesn't count; what another process
/// writes at the moment stays, and what one left half written long ago doesn't.
#[test]
fn room_is_made_of_the_oldest() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, len: usize, age: u64| {
        let path = dir.path().join(name);
        std::fs::write(&path, vec![0; len]).unwrap();
        let time = SystemTime::now() - Duration::from_secs(age);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(time).unwrap();
        path
    };
    let own = file("own", 1000, 9000);
    let all = [
        (file("new", 40, 10), true),
        (file("old", 40, 100), true),
        (file("older", 40, 1000), false),
        (file("a.1.tmp", 10, 1), true),
        (file("a.2.tmp", 10, 7000), false),
    ];
    make_room(dir.path(), &own, 95);
    assert!(own.exists());
    for (path, stays) in all {
        assert_eq!(path.exists(), stays, "{}", path.display());
    }
}

/// The list of what a start called is there for the next one, though no version was kept before it was written.
#[test]
fn the_list_of_calls_needs_no_version() {
    let dir = tempfile::tempdir().unwrap();
    let place = Place {
        file: dir.path().join("dev-start").join("a-program"),
        key: velt_build_cache::KeyHasher::new().finish(),
    };
    place.put_calls(&[3, 5]).unwrap();
    assert_eq!(place.called(), HashSet::from([3, 5]));
}
