use super::*;

#[test]
fn finds_installed_and_checkout_programs() {
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("prefix");
    let warm = prefix.join("share/velt/warm");
    std::fs::create_dir_all(&warm).unwrap();
    std::fs::create_dir_all(prefix.join("std")).unwrap();
    assert_eq!(warm_dir_of_std(&prefix.join("std")), Some(warm));

    // A checkout: beside its std, whatever directory the executable is in.
    let repo = tmp.path().join("repo");
    let warm = repo.join("share/velt/warm");
    std::fs::create_dir_all(&warm).unwrap();
    assert_eq!(warm_dir_of_std(&repo.join("std")), Some(warm.clone()));
    assert_eq!(warm_dir_of_std(&tmp.path().join("other/std")), None);
    std::fs::write(warm.join("b.velt"), "").unwrap();
    std::fs::write(warm.join("a.velt"), "").unwrap();
    std::fs::write(warm.join("notes.md"), "").unwrap();
    std::fs::write(warm.join("d.velt"), "").unwrap();
    std::fs::write(warm.join(LIST), "# goldens\n\n../g/c.velt\nb.velt\n").unwrap();
    std::fs::write(warm.join(ALL_LIST), "d.velt\n../g/e.velt\n").unwrap();
    let named = |names: &[&str]| -> Vec<PathBuf> { names.iter().map(|n| warm.join(n)).collect() };
    let few = ["../g/c.velt", "b.velt", "a.velt"];
    assert_eq!(programs(&warm, false), named(&few));
    let all = [&few[..], &["d.velt", "../g/e.velt"]].concat();
    assert_eq!(programs(&warm, true), named(&all));
}

/// A warm-up in the background leaves half of the cores to the builds beside it, and has the
/// lowest priority; a `VELT_JOBS` of the user's stays.
#[test]
fn a_background_warm_up_takes_half_of_the_cores() {
    assert_eq!([1, 2, 3, 4, 16].map(background_jobs), [1, 1, 1, 2, 8]);
    let jobs = |set: Option<&std::ffi::OsStr>| {
        let cmd = background_command(Path::new("velt"), false, set);
        let jobs = cmd.get_envs().find(|(k, _)| *k == "VELT_JOBS");
        jobs.and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
    };
    assert_eq!(jobs(None), Some(background_jobs(cores()).to_string()));
    assert_eq!(jobs(Some("3".as_ref())), None);
}

#[cfg(unix)]
#[test]
fn a_background_warm_up_has_the_lowest_priority() {
    // (`nice` alone says it too, but not on macOS.)
    let mut shell = Command::new("sh");
    shell.args(["-c", "ps -o nice= -p $$"]);
    detach(&mut shell);
    let said = shell.output().unwrap().stdout;
    assert_eq!(String::from_utf8_lossy(&said).trim(), "19");
}

/// A failed program does not hide a failed prebuilt hook module.
#[test]
fn every_kind_of_failure_is_said() {
    let (p, h) = (["a.velt".to_string()], ["m (native): why".to_string()]);
    assert_eq!(failures(&[], &[]), None);
    let both = failures(&p, &h).unwrap_or_default();
    assert!(
        both.contains("a.velt") && both.contains("m (native): why"),
        "{both}"
    );
    assert!(failures(&[], &h).is_some_and(|s| s.contains("hook modules")));
    assert!(failures(&p, &[]).is_some_and(|s| s.contains("programs")));
}

#[test]
fn a_warm_up_of_one_kind_does_not_count_for_another() {
    let key = velt_build_cache::Key([1; 32]);
    let marker = |kind| velt_build_cache::warm_marker(Path::new("cache"), &key, kind);
    let (code, objects) = (marker(Warmed::Code), marker(Warmed::Objects));
    let all = marker(Warmed::All);
    assert!(code != objects && objects != all && code != all);
}

/// The checkout's list names programs that exist (a golden renamed or removed would make
/// every warm-up, and packaging, fail).
#[test]
fn the_listed_programs_exist() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../share/velt/warm");
    let (few, programs) = (programs(&dir, false), programs(&dir, true));
    assert!(
        few.len() >= 10 && programs.len() > few.len(),
        "{programs:?}"
    );
    for p in programs {
        assert!(p.is_file(), "{} is listed but missing", p.display());
    }
    let names = ["http.velt", "socket.velt", "text.velt"];
    assert_eq!(servers(&dir), names.map(|n| dir.join("server/src").join(n)));
    let package = std::fs::read_to_string(dir.join("server/package.velt")).unwrap();
    assert!(package.contains(&format!("{HTTP_SERVER:?}")), "{package}");
}

/// A toolchain without the package builds the other programs.
#[test]
fn servers_need_their_package() {
    let tmp = tempfile::tempdir().unwrap();
    let warm = tmp.path().join("share/velt/warm");
    std::fs::create_dir_all(warm.join("server/src")).unwrap();
    std::fs::write(warm.join("server/src/a.velt"), "").unwrap();
    assert!(servers(&warm).is_empty());
    let http = tmp.path().join("packages/http-server");
    std::fs::create_dir_all(&http).unwrap();
    std::fs::write(http.join("package.velt"), "").unwrap();
    assert_eq!(servers(&warm), [warm.join("server/src/a.velt")]);
}
