//! Finished C libraries in the build cache, for other checkouts of a package (vpm `native/c_build/kept.rs`).

use super::*;

/// Checkouts of one program, which share a build cache.
struct Checkouts<'a> {
    dir: &'a Path,
    home: PathBuf,
}

impl Checkouts<'_> {
    /// A new one at `dir/<name>`: its program's folder.
    fn checkout(&self, name: &str) -> PathBuf {
        project(&self.dir.join(name))
    }

    fn run_with(&self, app: &Path, home: &Path, envs: &[(&str, &str)]) -> String {
        let cache = self.dir.join("build-cache");
        let mut all = vec![("VELT_BUILD_CACHE", cache.to_str().unwrap())];
        all.extend(envs);
        run_host(app, home, &all, false)
    }

    /// What the program in `app` prints, and whether its library was compiled there and is kept now.
    fn run(&self, app: &Path) -> (String, bool) {
        let before = self.kept().len();
        let out = self.run_with(app, &self.home, &[]);
        (out, self.kept().len() > before)
    }

    /// What it prints with a library that is there: from a home where zig never ran.
    fn finds(&self, app: &Path, name: &str) -> String {
        let home = self.dir.join(name);
        let out = self.run_with(app, &home, &[]);
        assert!(!home.join("cache/zig/build-cache").exists(), "zig ran");
        out
    }

    /// The files of the kept libraries.
    fn kept(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.dir.join("build-cache")];
        let mut found = vec![];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten() {
                let path = e.unwrap().path();
                match path.is_dir() {
                    true => dirs.push(path),
                    false if path.components().any(|c| c.as_os_str() == "c-libraries") => {
                        found.push(path)
                    }
                    false => {}
                }
            }
        }
        found
    }
}

/// The library built for the program in `app`.
fn library(app: &Path) -> Vec<(String, Vec<u8>)> {
    let bundles = app.parent().unwrap().join("tiny/target/velt-native");
    bundle_files(&bundles.join(host_triple(&bundles)))
}

const PRINTS: &str = "42\n4\n9\n";

/// Another checkout takes the library the first one built, which is what it would have built; what a
/// library is made of, changed in any way, builds it anew.
#[test]
fn another_checkout_takes_the_library_and_a_change_builds_it() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let all = Checkouts {
        dir: dir.path(),
        home: zig_home::home(dir.path()),
    };
    let first = all.checkout("first");
    assert_eq!(all.run(&first), (PRINTS.into(), true));
    let second = all.checkout("elsewhere/a longer way down");
    assert_eq!(all.finds(&second, "empty"), PRINTS);
    // Compiled where nothing is kept (`tiny_built` has the source's path in it).
    let alone = all.checkout("alone");
    let off = [("VELT_BUILD_CACHE", "off")];
    assert_eq!(all.run_with(&alone, &all.home, &off), PRINTS);
    assert!(library(&alone) == library(&second) && library(&first) == library(&second));

    let changed = |name: &str, change: &dyn Fn(&Path)| {
        let app = all.checkout(name);
        change(&app.parent().unwrap().join("tiny"));
        app
    };
    let header =
        |tiny: &Path| std::fs::write(tiny.join("native/tiny_more.inc"), "#define MORE 3\n");
    let define = |tiny: &Path| package(tiny, &native("").replace("40", "50"));
    assert_eq!(
        all.run(&changed("header", &|tiny| header(tiny).unwrap())),
        ("43\n4\n9\n".into(), true)
    );
    assert_eq!(
        all.run(&changed("define", &define)),
        ("52\n4\n9\n".into(), true)
    );
    // In a checkout that has the library already, too.
    header(&second.parent().unwrap().join("tiny")).unwrap();
    assert_eq!(all.finds(&second, "empty"), "43\n4\n9\n");

    // What the compiler is told by a variable isn't in the key: such a library isn't kept. (Of a
    // definition nobody built yet; without the variable it is.)
    let define = |tiny: &Path| package(tiny, &native("").replace("40", "60"));
    let (inc, before) = (dir.path().join("inc"), all.kept().len());
    let envs = [("CPLUS_INCLUDE_PATH", inc.to_str().unwrap())];
    let told = "62\n4\n9\n";
    let app = changed("variable", &define);
    assert_eq!(all.run_with(&app, &all.home, &envs), told);
    assert_eq!(all.kept().len(), before);
    assert_eq!(all.run(&changed("without", &define)), (told.into(), true));
    // Nor for sources that ask whether a file is there, which the compiler doesn't list.
    let asks = changed("asks", &|tiny| {
        let text =
            "#if __has_include(\"../here.h\")\n#define MORE 9\n#else\n#define MORE 2\n#endif\n";
        std::fs::write(tiny.join("native/tiny_more.inc"), text).unwrap();
    });
    assert_eq!(all.run(&asks), (PRINTS.into(), false));
}

/// Two first starts at once, and a library whose write was cut off, as a power cut leaves it: whole, but
/// with nothing in it.
#[test]
fn two_starts_at_once_and_a_write_that_was_cut_off() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let all = Checkouts {
        dir: dir.path(),
        home: zig_home::home(dir.path()),
    };
    let apps = [all.checkout("one"), all.checkout("two")];
    std::thread::scope(|s| {
        for app in &apps {
            s.spawn(|| assert_eq!(all.run_with(app, &all.home, &[]), PRINTS));
        }
    });
    assert_eq!(all.finds(&all.checkout("three"), "empty"), PRINTS);
    let kept = all.kept();
    let whole = std::fs::read(&kept[0]).unwrap();
    assert_eq!(kept.len(), 1, "{kept:?}");
    for (n, damaged) in [
        vec![0; whole.len()],
        whole[..whole.len() / 2].to_vec(),
        vec![],
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(&kept[0], damaged).unwrap();
        let app = all.checkout(&format!("after{n}"));
        assert_eq!(all.run_with(&app, &all.home, &[]), PRINTS);
        assert!(library(&app) == library(&apps[0]));
        assert!(
            std::fs::read(&kept[0]).unwrap() == whole,
            "kept whole again"
        );
    }
}
