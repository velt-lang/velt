//! Packages of any author are checked with std, in its unit, before the program (velt_sema
//! `units::fit`, #7066): the ones in `units_packages_strangers` do what velt's own don't (caches with
//! callbacks, events, signals, proxies, subclasses of `Map` and `Set`, module state, locks, chained
//! errors, generators, queues of promises). Each has a program that uses it (`plain`), one that
//! gives it a callback under a lock and a getter that throws too (`more`), and one with subclasses
//! (`subclass`), built one after the other in one home, as an edited program is. Each prints what
//! Node prints (`.out`), whole and by the unit, made and from disk; and what the unit settled before
//! the program was there shows in no function's code (`units_code/compare.rs`).

#[path = "units_code/compare.rs"]
#[allow(dead_code)]
mod compare;
mod no_window;
mod test_dir;
#[allow(dead_code)]
mod units_packages_ways;

use std::path::Path;

use units_packages_ways::*;

const PROGRAMS: [&str; 3] = ["plain", "more", "subclass"];

fn check(package: &str) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/units_packages_strangers")
        .join(package);
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    std::fs::copy(from.join("lib.velt"), dir.join("lib/src/lib.velt")).unwrap();
    for name in PROGRAMS {
        std::fs::copy(from.join(format!("{name}.velt")), dir.join("app/main.velt")).unwrap();
        let expected = std::fs::read_to_string(from.join(format!("{name}.out"))).unwrap();
        for turn in ["made", "loaded"] {
            let ran = same(dir, ALL);
            let at = format!("{package}/{name}, {turn}: {}", ran.said);
            assert_eq!(ran.out, expected.replace("\r\n", "\n"), "{at}");
            // Which packages gain from the unit, for a reader of the test's output.
            let why = left_out(&ran).join("; ");
            println!(
                "{package}/{name}, {turn}: {}",
                if why.is_empty() { "in the unit" } else { &why }
            );
        }
        let vir = ["build", "--emit", "vir", "main.velt"];
        let [whole, units] = [How::Whole, ALL].map(|how| run_as(dir, how, &vir));
        let [whole, units] = [whole, units].map(|r| compare::Vir::of(&r.out));
        assert!(whole.fns.len() > 50, "{package}/{name}: no code to compare");
        let faults = units.faults(&whole);
        assert!(faults.is_empty(), "{package}/{name}: {faults:#?}");
    }
}

macro_rules! packages {
    ($($package:ident)*) => {
        $(#[test]
        fn $package() {
            check(stringify!($package));
        })*

        /// No folder without its test.
        #[test]
        fn each_package_has_a_test() {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/units_packages_strangers");
            let mut there: Vec<String> = (std::fs::read_dir(dir).unwrap())
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            there.sort();
            assert_eq!(there, [$(stringify!($package)),*]);
        }
    };
}

packages! {
    bits events jsons lru maps matrix observed options parser plugins
    query queue registry retry scopes shapes signals sorts stores texts
}
