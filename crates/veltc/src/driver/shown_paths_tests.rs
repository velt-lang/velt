use std::collections::BTreeMap;
use std::path::Path;

use super::ShownPaths;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// What the files `rels` below `root` are called in the build of `input` with `graph`.
fn shown(
    (root, graph): (&Path, Option<&vpm::PackageGraph>),
    input: &str,
    rels: &[&str],
) -> Vec<String> {
    let shown = ShownPaths::new(graph, &root.join(input));
    let of = |rel: &&str| shown.of(&root.join(rel)).unwrap();
    rels.iter().map(of).collect()
}

fn temp() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    (tmp, root)
}

#[test]
fn packages_are_shown_from_their_workspace_or_by_name() {
    let (_tmp, root) = temp();
    let pkg = "import type { Package } from \"velt/package\";\n\
               export const pkg: Package = { name: \"x\", version: \"0.1.0\" };\n";
    let workspace = "import type { Workspace } from \"velt/package\";\n\
                     export const workspace: Workspace = { members: [\"levels\", \"apps/*\"] };\n";
    write(
        &root,
        &[
            ("ws/velt.workspace.velt", workspace),
            ("ws/levels/package.velt", pkg),
            ("ws/levels/src/lib.velt", ""),
            ("ws/apps/game/package.velt", pkg),
            ("ws/apps/game/src/main.velt", ""),
            ("beside/package.velt", pkg),
            ("beside/src/lib.velt", ""),
            ("cache/ui-1.2.0/package.velt", pkg),
            ("cache/ui-1.2.0/src/button.velt", ""),
        ],
    );
    let mut graph = vpm::PackageGraph::default();
    let mut add = |name: &str, dir: &str, fetched: bool| {
        graph.add(name, &root.join(dir), BTreeMap::new()).fetched = fetched;
    };
    add("game", "ws/apps/game", false);
    add("levels", "ws/levels", false);
    add("beside", "beside", false);
    add("@acme/ui", "cache/ui-1.2.0", true);
    let files = [
        "ws/apps/game/src/main.velt",
        "ws/levels/src/lib.velt",
        "beside/src/lib.velt",
        "cache/ui-1.2.0/src/button.velt",
    ];
    assert_eq!(
        shown((&root, Some(&graph)), files[0], &files),
        [
            "apps/game/src/main.velt",
            "levels/src/lib.velt",
            "beside/src/lib.velt",
            "@acme/ui/src/button.velt",
        ]
    );
    // A program of its own: from its package's folder.
    let mut graph = vpm::PackageGraph::default();
    graph.add("beside", &root.join("beside"), BTreeMap::new());
    let file = "beside/src/lib.velt";
    assert_eq!(
        shown((&root, Some(&graph)), file, &[file]),
        ["src/lib.velt"]
    );
}

#[test]
fn npm_packages_are_shown_by_name() {
    let (_tmp, root) = temp();
    write(
        &root,
        &[
            ("app/package.json", "{ \"name\": \"app\" }"),
            ("app/src/main.ts", ""),
            ("packages/core/package.json", "{ \"name\": \"@acme/core\" }"),
            ("packages/core/src/index.ts", ""),
        ],
    );
    let files = [
        "app/src/main.ts",
        "app/node_modules/ms/index.ts",
        "app/node_modules/.pnpm/@a+b@1.0.0/node_modules/@a/b/src/x.ts",
        "packages/core/src/index.ts",
    ];
    assert_eq!(
        shown((&root, None), files[0], &files),
        [
            "src/main.ts",
            "ms/index.ts",
            "@a/b/src/x.ts",
            "@acme/core/src/index.ts"
        ]
    );
}

#[test]
fn a_file_of_no_package_is_shown_from_the_root_file_and_a_relative_one_as_given() {
    let (_tmp, root) = temp();
    let files = ["job/main.velt", "job/lib/a.velt", "shared/b.velt"];
    assert_eq!(
        shown((&root, None), files[0], &files),
        ["main.velt", "lib/a.velt", "../shared/b.velt"]
    );
    let shown = ShownPaths::new(None, Path::new("src/main.velt"));
    assert_eq!(shown.of(Path::new("src/main.velt")), None);
    assert_eq!(
        shown.of(Path::new("<generated>/std/json/reader.velt")),
        None
    );
}

/// The way from the root file to a file of no package names no folder of the machine: where it leads
/// through the user's own folder or the disk's root, the file has its last folder and its name.
#[cfg(unix)]
#[test]
fn a_file_far_from_the_root_file_is_shown_by_its_folder_and_name() {
    let mut far = ShownPaths::new(None, Path::new("/srv/app/main.velt"));
    far.home = Some("/home/me".into());
    let of = |far: &ShownPaths, path: &str| far.of(Path::new(path)).unwrap();
    assert_eq!(of(&far, "/home/me/shared/b.velt"), "shared/b.velt");
    assert_eq!(of(&far, "/b.velt"), "b.velt");
    assert_eq!(of(&far, "/srv/shared/b.velt"), "../shared/b.velt");
    far.dir = "/home/me/work/app".into();
    far.known.borrow_mut().clear();
    assert_eq!(of(&far, "/home/me/shared/b.velt"), "shared/b.velt");
    assert_eq!(of(&far, "/home/you/shared/b.velt"), "shared/b.velt");
    assert_eq!(of(&far, "/home/me/work/shared/b.velt"), "../shared/b.velt");
    assert_eq!(of(&far, "/home/me/work/app/lib/b.velt"), "lib/b.velt");
    // Never the name of a user.
    assert_eq!(of(&far, "/home/me/b.velt"), "b.velt");
    assert_eq!(of(&far, "/home/you/b.velt"), "b.velt");
    assert_eq!(of(&far, "/home/b.velt"), "b.velt");
}

#[cfg(windows)]
#[test]
fn a_file_far_from_the_root_file_is_shown_by_its_folder_and_name() {
    let mut far = ShownPaths::new(None, Path::new("C:/Users/me/work/app/main.velt"));
    far.home = Some("C:/Users/me".into());
    let of = |path: &str| far.of(Path::new(path)).unwrap();
    assert_eq!(of(r"C:\Users\me\shared\b.velt"), "shared/b.velt");
    assert_eq!(of("C:/Users/you/shared/b.velt"), "shared/b.velt");
    assert_eq!(of("C:/Users/me/b.velt"), "b.velt");
    assert_eq!(of("C:/Users/you/b.velt"), "b.velt");
    assert_eq!(of("C:/Users/me/work/shared/b.velt"), "../shared/b.velt");
    assert_eq!(of("D:/shared/b.velt"), "b.velt");
}
