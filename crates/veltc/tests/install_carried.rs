//! A unit with a package in it that a toolchain carries (velt_sema `units::carried`): the first check
//! of a program with that package starts from it, and nothing is made.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod installed;
mod no_window;
mod test_dir;

use installed::*;

const MAKES: &str = "making the unit in the background";
const LOADED: &str = "std's unit loaded from disk";
const TOGETHER: &str = "the toolchain's unit with the packages put together";
const LACKS: &str = "no unit on disk with the program's packages";

struct Installed {
    prefix: PathBuf,
    work: PathBuf,
    home: PathBuf,
}

impl Installed {
    /// A toolchain that carries the package `lib`, and two programs, one with it. `None` where none
    /// can be laid out.
    fn new(root: &Path) -> Option<Installed> {
        let prefix = install(root)?;
        let (work, home) = (root.join("work"), root.join("home"));
        let put = |path: &str, text: &str| {
            let path = work.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let manifest = |name: &str, rest: &str| {
            format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{rest} }};\n")
        };
        let lib = "export class Box<T> {\n  constructor(public held: T) {}\n  text(): string { return JSON.stringify(this.held); }\n}\n";
        // The toolchain's copy is another than the program's.
        for at in ["packed", "lib"] {
            put(&format!("{at}/package.velt"), &manifest("lib", ""));
            put(&format!("{at}/src/lib.velt"), lib);
        }
        let uses = ", dependencies: { lib: { path: \"../lib\" } }";
        put("app/package.velt", &manifest("app", uses));
        put(
            "app/main.velt",
            "import { Box } from \"lib\";\nconsole.log(new Box({ a: 1 }).text());\n",
        );
        put("plain/main.velt", "console.log(1);\n");
        let of = Installed { prefix, work, home };
        of.carry("lib", &of.work.join("packed"));
        Some(of)
    }

    /// The toolchain carries the package `name` of the directory `dir`, and no other.
    fn carry(&self, name: &str, dir: &Path) {
        for old in Self::files(&self.carried(), "difference") {
            std::fs::remove_file(old).unwrap();
        }
        let out = self.carried().display().to_string();
        let package = format!("{name}={}", dir.display());
        let args = ["cache", "std-unit", "--out", &out, "--package", &package];
        let off = [("VELT_BUILD_CACHE", "off")];
        let made = velt_with(&self.prefix, &self.work, &self.home, &args, &off);
        let said = String::from_utf8_lossy(&made.stderr);
        assert!(made.status.success(), "{said}");
    }

    fn carried(&self) -> PathBuf {
        self.prefix.join("lib").join("std-unit")
    }

    /// The files with extension `x` in `dir`.
    fn files(dir: &Path, x: &str) -> Vec<PathBuf> {
        (std::fs::read_dir(dir).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == x))
            .collect()
    }

    fn difference(&self) -> PathBuf {
        let all = Self::files(&self.carried(), "difference");
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].clone()
    }

    fn units(&self) -> PathBuf {
        velt_build_cache::Cache::new(&self.home.join("cache"), u64::MAX).own_dir("std-unit")
    }

    /// What `velt check` of `program` says, which finds nothing wrong with it.
    fn check(&self, program: &str) -> String {
        let cache = self.home.join("cache").display().to_string();
        let env = [
            ("VELT_BUILD_CACHE", &*cache),
            ("VELT_UNITS", "always"),
            ("VELT_UNITS_PACKAGES", "all"),
            ("VELT_UNITS_SAY", "1"),
            ("VELT_CACHE_WARM", "on"),
            ("CI", ""),
        ];
        let args = ["check", "main.velt"];
        let o = velt_with(
            &self.prefix,
            &self.work.join(program),
            &self.home,
            &args,
            &env,
        );
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{said}");
        said
    }

    /// The check of the program with the package has the unit made: once that is done the next one
    /// starts from it. (Not where there isn't the memory for a maker.)
    fn is_made_again(&self, said: &str) {
        if said.contains("not made in the background") && said.contains("of memory") {
            return eprintln!("skipped: {said}");
        }
        assert!(said.contains(MAKES), "{said}");
        let start = Instant::now();
        while Self::files(&self.units(), "unit").is_empty()
            || !Self::files(&self.units(), "mark").is_empty()
        {
            assert!(start.elapsed() < Duration::from_secs(240), "none was made");
            std::thread::sleep(Duration::from_millis(50));
        }
        let next = self.check("app");
        assert!(next.contains(LOADED) && !next.contains(LACKS), "{next}");
        assert!(!next.contains(MAKES), "{next}");
    }
}

#[test]
fn the_first_check_starts_from_the_toolchain_s_unit_with_the_package() {
    let tmp = test_dir::TestDir::new();
    let Some(velt) = Installed::new(tmp.path()) else {
        return;
    };
    // The one unit there is std's, and the other is small.
    assert_eq!(Installed::files(&velt.carried(), "unit").len(), 1);
    let size = std::fs::metadata(velt.difference()).unwrap().len();
    assert!(size < 2 << 20, "{size}");
    // A program without the package has nothing to do with it.
    let plain = velt.check("plain");
    assert!(
        plain.contains(LOADED) && !plain.contains("packages"),
        "{plain}"
    );
    assert!(Installed::files(&velt.units(), "unit").is_empty());

    let first = velt.check("app");
    assert!(
        first.contains(TOGETHER) && first.contains(LOADED),
        "{first}"
    );
    assert!(!first.contains(LACKS) && !first.contains(MAKES), "{first}");
    assert_eq!(Installed::files(&velt.units(), "unit").len(), 1);
    let second = velt.check("app");
    assert!(
        !second.contains(TOGETHER) && second.contains(LOADED),
        "{second}"
    );
    // Another version of the package is another unit.
    let lib = velt.work.join("lib/src/lib.velt");
    let edited = std::fs::read_to_string(&lib).unwrap() + "export const more = 1;\n";
    std::fs::write(&lib, edited).unwrap();
    let edited = velt.check("app");
    assert!(
        edited.contains(LACKS) && !edited.contains(TOGETHER),
        "{edited}"
    );
}

#[test]
fn a_damaged_unit_of_the_toolchain_is_made_again() {
    let tmp = test_dir::TestDir::new();
    let Some(velt) = Installed::new(tmp.path()) else {
        return;
    };
    let whole = std::fs::read(velt.difference()).unwrap();
    // Cut off.
    std::fs::write(velt.difference(), &whole[..whole.len() / 2]).unwrap();
    let cut = velt.check("app");
    assert!(
        cut.contains("it is damaged") && cut.contains(LOADED),
        "{cut}"
    );
    velt.is_made_again(&cut);
    for unit in Installed::files(&velt.units(), "unit") {
        std::fs::remove_file(unit).unwrap();
    }
    // One that gives what is no unit: as if put together wrongly, and that not noticed.
    let base = Installed::files(&velt.carried(), "unit").remove(0);
    let junk = b"no unit";
    let sum = {
        use std::hash::Hasher;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write(junk);
        h.finish()
    };
    let lengths = [
        std::fs::metadata(base).unwrap().len(),
        junk.len() as u64,
        0,
        sum,
    ];
    let mut wrong = whole[..8].to_vec();
    lengths.iter().for_each(|n| wrong.extend(n.to_le_bytes()));
    wrong.extend(junk);
    std::fs::write(velt.difference(), wrong).unwrap();
    let wrong = velt.check("app");
    assert!(
        wrong.contains(TOGETHER) && !wrong.contains(LOADED),
        "{wrong}"
    );
    velt.is_made_again(&wrong);
}

/// http-server, as a release carries it: a program that takes only its `lib` and one that takes the
/// module beside it start from the one unit.
#[test]
fn every_program_with_http_server_starts_from_one_unit() {
    let tmp = test_dir::TestDir::new();
    let Some(velt) = Installed::new(tmp.path()) else {
        return;
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/http-server");
    velt.carry("http-server", &dir);
    // Two million bytes of the download at most; it is about half its size there.
    let size = std::fs::metadata(velt.difference()).unwrap().len();
    assert!(size < 4_000_000, "{size}");
    let at = serde_json::Value::from(
        vpm::relpath::plain(&dir.canonicalize().unwrap())
            .display()
            .to_string()
            .replace('\\', "/"),
    );
    let app = velt.work.join("server");
    std::fs::create_dir_all(&app).unwrap();
    let manifest = format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"server\", version: \"0.1.0\", dependencies: {{ \"http-server\": {{ path: {at} }} }} }};\n");
    std::fs::write(app.join("package.velt"), manifest).unwrap();
    let main = |text: &str| std::fs::write(app.join("main.velt"), text).unwrap();
    main("import { serve } from \"http-server\";\nconsole.log(typeof serve);\n");
    let first = velt.check("server");
    assert!(
        first.contains(TOGETHER) && first.contains(LOADED),
        "{first}"
    );
    main("import { serve } from \"http-server\";\nimport { isWebSocketRequest } from \"http-server/websocket\";\nconsole.log(typeof serve, typeof isWebSocketRequest);\n");
    let second = velt.check("server");
    assert!(second.contains(LOADED), "{second}");
    assert!(
        !second.contains(LACKS) && !second.contains(TOGETHER),
        "{second}"
    );
}
