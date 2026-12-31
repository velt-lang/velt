//! What files are called (file_names.rs).

use std::collections::BTreeMap;

use super::*;

/// `C:/work` on Windows, `/work` elsewhere: no folder that exists.
fn at(path: &str) -> PathBuf {
    PathBuf::from(if cfg!(windows) { "C:" } else { "" }).join(format!("/no-such-folder/{path}"))
}

/// `ws/app` with a member, a fetched package and an npm package a git dependency brought.
fn graph() -> PackageGraph {
    let mut graph = PackageGraph::default();
    graph.add("app", &at("ws/app"), BTreeMap::new());
    graph.add("levels", &at("ws/levels"), BTreeMap::new());
    let picky = graph.add(
        "@a/picky",
        &at("home/cache/@a/picky-0.1.0"),
        BTreeMap::new(),
    );
    (picky.fetched, picky.version) = (true, "0.1.0".into());
    picky.npm = BTreeMap::from([("left".to_string(), at("home/git/npm/left"))]);
    graph
}

fn build(input: PathBuf, names_for: NamesFor, packages: Option<PackageGraph>) -> BuildOptions {
    BuildOptions {
        input,
        names_for,
        packages,
        ..Default::default()
    }
}

fn shown(opts: &BuildOptions, path: &Path) -> Option<String> {
    Some(FileNames::of(opts).name(path)?.shown)
}

const FILES: [&str; 5] = [
    "ws/app/src/main.velt",
    "ws/levels/src/lib.velt",
    "home/cache/@a/picky-0.1.0/src/lib.velt",
    "home/git/npm/left/i.ts",
    "ws/shared/x.velt",
];

#[test]
fn a_built_program_names_no_folder_of_the_machine() {
    let opts = build(at("ws/app/src/main.velt"), NamesFor::Anyone, Some(graph()));
    let names = FILES.map(|f| shown(&opts, &at(f)).unwrap());
    let want = [
        "src/main.velt",
        "levels/src/lib.velt",
        "@a/picky-0.1.0/src/lib.velt",
        "left/i.ts",
        "../shared/x.velt",
    ];
    assert_eq!(names, want);
    // Given by a path from here, and what a generator wrote: as they are.
    for path in ["src/main.velt", "<generated>/app/0.velt"] {
        assert_eq!(shown(&opts, Path::new(path)), None);
    }
}

#[test]
fn a_program_run_here_names_paths_that_open() {
    let here = |given| NamesFor::Here {
        dir: at("ws/app/tests"),
        given,
    };
    let opts = build(at("ws/app/src/main.velt"), here(false), Some(graph()));
    let names = FILES.map(|f| shown(&opts, &at(f)).unwrap());
    let whole = |f| at(f).display().to_string().replace('\\', "/");
    let want = [
        "../src/main.velt".to_string(),
        "../../levels/src/lib.velt".to_string(),
        whole(FILES[2]),
        whole(FILES[3]),
        "../../shared/x.velt".to_string(),
    ];
    assert_eq!(names, want);
    let given = build(at("ws/app/src/main.velt"), here(true), Some(graph()));
    assert_eq!(shown(&given, &at(FILES[0])).unwrap(), whole(FILES[0]));
}

#[test]
fn a_file_far_from_the_program_is_called_by_its_folder() {
    let opts = build(at("app/main.velt"), NamesFor::Anyone, None);
    assert_eq!(shown(&opts, &at("app/main.velt")).unwrap(), "main.velt");
    assert_eq!(shown(&opts, &at("lib/x.velt")).unwrap(), "../lib/x.velt");
    let far = at("app")
        .ancestors()
        .last()
        .unwrap()
        .join("other/me/lib/x.velt");
    assert_eq!(shown(&opts, &far).unwrap(), "lib/x.velt");
}

#[test]
fn a_file_of_a_fetched_package_is_not_edited() {
    let opts = build(at("ws/app/src/main.velt"), NamesFor::Anyone, Some(graph()));
    let names = FileNames::of(&opts);
    let edited = FILES.map(|f| names.is_edited(&at(f)));
    assert_eq!(edited, [true, true, false, false, true]);
}
