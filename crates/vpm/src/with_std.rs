//! The packages that a debug build may check with std, in std's unit, before the program that uses
//! them (velt_sema `units::at`): official ones, each in the version that was tested.

/// Name and version. An entry changes only together with the tests both ways: every program that uses
/// the package, checked and run whole and with the package in the unit, has the same output and
/// errors. Another version of a listed package is checked with the program, as every package that
/// isn't listed is.
const TESTED: &[(&str, &str)] = &[
    ("velt/net/http/server", "0.1.0"),
    // What it is called until it has that name (#6365): `velt new --template api` depends on it
    // from the repository. No registry's package of this name is taken (`PackageGraph::stored`).
    ("http-server", "0.1.0"),
];

/// Is `version` of the package `name` one of them? What a package calls itself is not enough:
/// `crate::PackageGraph::stored` asks where it came from too.
pub(crate) fn tested(name: &str, version: &str) -> bool {
    TESTED.contains(&(name, version))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a listed package is in this repository.
    const DIRECTORIES: &[(&str, &str)] = &[
        ("velt/net/http/server", "http-server"),
        ("http-server", "http-server"),
    ];

    /// A release of a listed package has to test it again and change its entry.
    #[test]
    fn a_listed_package_has_the_version_that_was_tested() {
        let packages = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages");
        for (name, version) in TESTED {
            let (_, directory) = (DIRECTORIES.iter())
                .find(|(n, _)| n == name)
                .unwrap_or_else(|| panic!("where is {name}?"));
            let manifest = crate::Manifest::from_dir(&packages.join(directory)).unwrap();
            assert_eq!(
                manifest.package.version, *version,
                "{name} has another version than the one tested in std's unit: run its programs \
                 both ways (`VELT_UNITS_PACKAGES=all`, tests/units_packages.rs) and change its \
                 entry in crates/vpm/src/with_std.rs"
            );
        }
    }

    #[test]
    fn another_version_or_name_is_not_tested() {
        let (name, version) = TESTED[0];
        assert!(tested(name, version));
        assert!(!tested(name, "0.1.1") && !tested("server", version));
        assert!(!tested("acme/net/http/server", version));
    }
}
