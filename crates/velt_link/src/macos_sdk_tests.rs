use super::*;

/// A stub as the macOS 27 SDK writes them.
const STUB: &str = "--- !tapi-tbd
tbd-version:     4
targets:         [ x86_64-macos, x86_64-maccatalyst, arm64e-macos, arm64e-maccatalyst, 
                   arm64e.x1-macos, arm64e.x1-maccatalyst ]
install-name:    '/usr/lib/libz.1.dylib'
reexported-libraries:
  - targets:         [ arm64e-macos, arm64e.x1-macos ]
    libraries:       [ '/usr/lib/libobjc.A.dylib', 
                       '/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation' ]
exports:
  - targets:         [ arm64e.x1-macos ]
    symbols:         [ _x1 ]
  - targets:         [ arm64e-macos ]
    symbols:         [ _zlibVersion, '_a[b]' ]
...
";

#[test]
fn unknown_targets_are_left_out_and_the_rest_stays() {
    let known = known_targets(STUB);
    assert!(!known.contains("x1-mac"), "{known}");
    assert!(known.contains(
        "targets:         [ x86_64-macos, x86_64-maccatalyst, arm64e-macos, arm64e-maccatalyst ]\ninstall-name:"
    ));
    assert!(known.contains("- targets:         [  ]\n    symbols:         [ _x1 ]"));
    assert!(known.contains("[ _zlibVersion, '_a[b]' ]\n...\n"));
    // Nothing to leave out: the file as it is.
    assert!(matches!(known_targets(&known), Cow::Borrowed(_)));
}

#[test]
fn re_exported_libraries_are_followed() {
    let framework = "System/Library/Frameworks/CoreFoundation.framework/Versions/A";
    assert_eq!(
        re_exported(STUB),
        [
            PathBuf::from("usr/lib/libobjc.A.tbd"),
            Path::new(framework).join("CoreFoundation.tbd"),
        ]
    );
    assert!(re_exported("--- !tapi-tbd\nexports:\n").is_empty());
}

#[test]
fn only_the_stubs_a_program_needs_are_copied_and_removed_again() {
    let dir = std::env::temp_dir().join(format!("velt-macos-sdk-{}", std::process::id()));
    let (sdk, copies) = (dir.join("sdk"), dir.join("copies"));
    std::fs::create_dir_all(sdk.join("usr/lib")).unwrap();
    for name in ["libz", "libobjc.A", "libother"] {
        std::fs::write(sdk.join(format!("usr/lib/{name}.tbd")), STUB).unwrap();
    }
    let root = |r: &Path| [OsString::from("-syslibroot"), r.into()];
    let roots = Roots::new(sdk.clone(), &["-lz".into()], copies.clone()).unwrap();
    assert_eq!(roots.args(), [root(&copies), root(&sdk)].concat());
    assert!(copies.join("usr/lib/libz.tbd").is_file());
    assert!(copies.join("usr/lib/libobjc.A.tbd").is_file());
    assert!(!copies.join("usr/lib/libother.tbd").exists());
    drop(roots);
    assert!(!copies.exists());
    // An older SDK's stubs are used where they are.
    std::fs::write(sdk.join("usr/lib/libz.tbd"), known_targets(STUB).as_ref()).unwrap();
    std::fs::write(sdk.join("usr/lib/libobjc.A.tbd"), "--- !tapi-tbd\n").unwrap();
    let roots = Roots::new(sdk.clone(), &["-lz".into()], copies.clone()).unwrap();
    assert_eq!(roots.args(), root(&sdk));
    assert!(!copies.exists());
    drop(roots);
    std::fs::remove_dir_all(&dir).unwrap();
}
