//! `http-server` from a directory is checked with std, in its unit, while its files are those of the
//! source tree the compiler was built from, and with the program as soon as one of them isn't (vpm
//! `with_std.rs`, `PackageGraph::stored`). `VELT_UNITS_PACKAGES=1` asks as an ordinary build does, which has
//! the unit made in the background.

mod no_window;
mod test_dir;
mod units_packages_ways;

use std::path::{Path, PathBuf};

use units_packages_ways::*;

const APP: &str = r#"import { contentType, serve } from "velt/net/http/server";

const server = await serve({ port: 0 }, (req: Request): Response => {
  return new Response(contentType(new URL(req.url).pathname));
});
const answer = await fetch(`http://127.0.0.1:${server.port}/a.css`);
console.log(answer.status, await answer.text());
server.close();
"#;

const AS_USERS: How = How::Units {
    packages: "1",
    make: true,
};

const REFUSED: &str =
    "`velt/net/http/server` is checked with the program: its files are not those that were tested";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/http-server")
}

fn copy(from: &Path, to: &Path) {
    if from.is_file() {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
        return;
    }
    for e in std::fs::read_dir(from).unwrap().flatten() {
        copy(&e.path(), &to.join(e.file_name()));
    }
}

/// The program `app` beside a copy of `http-server` that it has by its path.
fn program(dir: &Path) -> PathBuf {
    let server = dir.join("http-server");
    // As a download has it.
    for part in ["package.velt", "src"] {
        copy(&repository().join(part), &server.join(part));
    }
    std::fs::create_dir_all(dir.join("app")).unwrap();
    let manifest = "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"app\", version: \"0.1.0\", dependencies: { \"velt/net/http/server\": { path: \"../http-server\" } } };\n";
    std::fs::write(dir.join("app/package.velt"), manifest).unwrap();
    std::fs::write(dir.join("app/main.velt"), APP).unwrap();
    server
}

fn with_packages(dir: &Path) -> usize {
    units(dir).iter().filter(|(u, _)| u.contains('-')).count()
}

/// The next run is the whole program's, with the package's files as they are: `prints`.
fn is_refused(dir: &Path, prints: &str, what: &str) {
    let ran = same(dir, AS_USERS);
    assert!(ran.said.contains(REFUSED), "{what}: {}", ran.said);
    assert_eq!(ran.out, prints, "{what}");
    assert_eq!(with_packages(dir), 1, "{what}: a unit is made of it");
}

#[test]
fn an_unchanged_copy_is_in_the_unit_and_a_changed_one_is_not() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let server = program(dir);
    let right = "200 text/css; charset=utf-8\n";
    for made in [true, false] {
        let ran = same(dir, AS_USERS);
        assert!(!ran.said.contains("with the program"), "{}", ran.said);
        assert_eq!(
            (ran.out.as_str(), with_packages(dir)),
            (right, 1),
            "{}",
            ran.said
        );
        assert_eq!(ran.loaded == 0, made, "{}", ran.said);
    }

    // One byte, with the file's size and time as they were.
    let file = server.join("src/files/content_type.velt");
    let was = std::fs::read_to_string(&file).unwrap();
    let time = std::fs::metadata(&file).unwrap().modified().unwrap();
    let write = |text: &str| {
        std::fs::write(&file, text).unwrap();
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(time).unwrap();
    };
    write(&was.replace("text/css;", "text/csz;"));
    is_refused(dir, "200 text/csz; charset=utf-8\n", "a byte changed");
    write(&was);
    let ran = same(dir, AS_USERS);
    assert!(
        ran.loaded > 0 && !ran.said.contains(REFUSED),
        "{}",
        ran.said
    );

    // A file more, which nothing imports; and one less, which only a build for a JS host has.
    let more = server.join("src/more.velt");
    std::fs::write(&more, "").unwrap();
    is_refused(dir, right, "a file added");
    std::fs::remove_file(&more).unwrap();
    let hosted = server.join("src/hosted/standard.velt");
    let text = std::fs::read(&hosted).unwrap();
    std::fs::remove_file(&hosted).unwrap();
    is_refused(dir, right, "a file missing");
    std::fs::write(&hosted, text).unwrap();

    // Another manifest.
    let manifest = server.join("package.velt");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}\n")).unwrap();
    is_refused(dir, right, "the manifest changed");
    std::fs::write(&manifest, text).unwrap();

    // A checkout with Windows' line endings has other bytes.
    write(&was.replace('\n', "\r\n"));
    is_refused(dir, right, "line endings");
    write(&was);

    // A file beside those that were tested, which the program imports by its path, is the program's: the
    // same unit serves it, and has nothing of it.
    let beside = server.join("tests/beside.velt");
    std::fs::create_dir_all(beside.parent().unwrap()).unwrap();
    let app = dir.join("app/main.velt");
    let import = "import { beside } from \"../http-server/tests/beside\";\nconsole.log(beside);\n";
    std::fs::write(&app, format!("{import}{APP}")).unwrap();
    for says in ["one", "two"] {
        std::fs::write(&beside, format!("export const beside = \"{says}\";\n")).unwrap();
        let ran = same(dir, AS_USERS);
        assert!(
            ran.loaded > 0 && !ran.said.contains(REFUSED),
            "{}",
            ran.said
        );
        assert_eq!(ran.out, format!("{says}\n{right}"));
        assert_eq!(with_packages(dir), 1);
    }
}

/// The compiler knows the files of this source tree, as every system checks them out.
#[test]
fn the_contents_it_was_built_with_are_those_of_the_source_tree() {
    let files = vpm::tested_files::of(&repository()).unwrap();
    assert!(files.iter().any(|f| f.0 == "package.velt") && files.len() > 40);
    let built = env!("VELT_TESTED_HTTP_SERVER");
    assert_eq!(vpm::tested_files::of_all(&files), built);
    for (name, _) in files {
        let text = std::fs::read(repository().join(&name)).unwrap();
        assert!(!text.contains(&b'\r'), "{name} has a carriage return");
    }
}
