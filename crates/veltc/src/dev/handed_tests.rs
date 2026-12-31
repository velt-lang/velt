use velt_vir::vir::{Function, Linkage, Ty};

use super::*;

fn bytes(libraries: [Option<&HookLibrary>; 2]) -> Vec<u8> {
    starts();
    let mut program = Program::default();
    let main = Function::new("velt_main".into(), vec![], Ty::I32, Linkage::Export);
    program.funcs.push(main);
    let files = [
        ReadFile {
            path: "/a/ä b.velt".into(),
            contents: Some(u64::MAX),
        },
        PathBuf::from("/std/c.velt").into(),
    ];
    let own = vec![files[0].path.clone()];
    let (seed, closures) = (CountedSeed::default(), ClosureNames::default());
    written(
        &program,
        (&seed, &velt_opt::DevParams::default()),
        &closures,
        libraries,
        &files,
        own,
        [&["file a\tb".into()], &["sqlite3".into()], &["h".into()]],
    )
}

fn why(bytes: &[u8]) -> String {
    match read(bytes) {
        Ok(_) => "it is read".into(),
        Err(why) => why,
    }
}

#[test]
fn what_goes_with_a_version_comes_back() {
    let library = HookLibrary {
        key: "0a".into(),
        file: "/cache/lib.so".into(),
        symbols: vec!["x".into(), "y".into()],
        entries: vec!["file 1 2 3\t/std/c.velt".into()],
    };
    let other = HookLibrary {
        key: "other".into(),
        ..library.clone()
    };
    for libraries in [
        [None, None],
        [Some(&library), None],
        [None, Some(&other)],
        [Some(&library), Some(&other)],
    ] {
        let back = read(&bytes(libraries)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!([back.library.as_ref(), back.lasting.as_ref()], libraries);
        assert_eq!(back.files.len(), 2);
        assert_eq!(back.files[0].contents, Some(u64::MAX));
        assert_eq!(back.files[1].contents, None);
        assert_eq!(back.own, [back.files[0].path.clone()]);
        assert_eq!(back.own[0], PathBuf::from("/a/ä b.velt"));
        assert_eq!(back.generators, ["file a\tb"]);
        assert_eq!(
            (back.c_libs, back.c_inputs),
            (vec!["sqlite3".into()], vec!["h".into()])
        );
        assert_eq!(back.program.funcs[0].symbol, "velt_main");
    }
}

/// Cut anywhere, or with any one bit another way: it is refused before anything is made of it.
#[test]
fn a_version_that_is_not_whole_is_refused() {
    let mut bytes = bytes([None, None]);
    for n in 0..bytes.len() {
        assert_ne!(why(&bytes[..n]), "it is read", "{n}");
    }
    for n in 0..bytes.len() * 8 {
        bytes[n / 8] ^= 1 << (n % 8);
        assert_ne!(why(&bytes), "it is read", "bit {n}");
        bytes[n / 8] ^= 1 << (n % 8);
    }
    bytes.push(0);
    assert_eq!(why(&bytes), "it is damaged");
}

#[test]
fn a_version_of_another_compiler_is_refused() {
    let bytes = bytes([None, None]);
    let mut c = Chunks(&bytes);
    assert_eq!(c.text().as_deref(), Some(compiler()));
    let mut other = vec![];
    text(&mut other, &"0".repeat(compiler().len()));
    other.extend(c.0);
    assert_eq!(why(&other), "another `velt` built it");
}

#[test]
fn a_process_hands_over_only_what_it_answers_for() {
    starts();
    let mut then = Surroundings::now();
    assert!(then == Surroundings::now());
    then.dir = Some("/elsewhere".into());
    assert!(then != Surroundings::now());
}
