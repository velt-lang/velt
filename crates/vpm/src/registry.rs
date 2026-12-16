//! What a registry says about its packages, for the editor: the index of a package and the answer
//! to a search. `velt` asks the registry ([`velt_toolchain::cli`]); `packages/registry-core` and
//! `packages/vpm/src/registry/` define and write the formats, which have more fields than are read
//! here.

use std::collections::BTreeMap;
use std::ffi::OsStr;

use serde::Deserialize;
use velt_toolchain::cli::Cli;

use crate::locations::{Locations, REGISTRY_VAR};

/// All published versions of one package.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Index {
    /// Published versions, in publication order.
    #[serde(default)]
    pub versions: Vec<IndexEntry>,
}

/// One published version.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct IndexEntry {
    /// Exact semver version.
    pub version: String,
    /// The version's `description` from its `package.velt`.
    #[serde(default)]
    pub description: Option<String>,
    /// Target triple → checksum of the prebuilt native bundle.
    #[serde(default)]
    pub native: BTreeMap<String, String>,
    /// Withdrawn by an owner: never chosen for a new requirement.
    #[serde(default)]
    pub yanked: bool,
}

impl IndexEntry {
    /// The version as parsed semver (entries with invalid versions are skipped by
    /// [`parse_index`]).
    pub fn semver(&self) -> semver::Version {
        semver::Version::parse(&self.version).expect("ICE: index versions are validated on read")
    }
}

/// A package a search found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Hit {
    pub name: String,
    /// Its newest stable version that is not yanked, else its newest pre-release that is not.
    pub version: String,
    /// That version's `description`.
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    packages: Vec<Hit>,
}

/// The index of package `name` in `loc`'s registry; `None` if it was never published.
pub fn read_index(cli: &Cli, loc: &Locations, name: &str) -> Result<Option<Index>, String> {
    parse_index(&ask(cli, loc, "index", name)?)
}

/// The packages of `loc`'s registry that `query` finds, the best first.
pub fn search(cli: &Cli, loc: &Locations, query: &str) -> Result<Vec<Hit>, String> {
    let answer: Answer = crate::json_file::parse(&ask(cli, loc, "search", query)?, "answer")?;
    Ok(answer.packages)
}

fn ask(cli: &Cli, loc: &Locations, what: &str, about: &str) -> Result<String, String> {
    let registry = loc.describe();
    let env = [(REGISTRY_VAR, OsStr::new(&registry))];
    cli.ask(&[OsStr::new(what), OsStr::new(about)], None, &env)
}

/// An index, or `null`; entries with invalid versions are dropped.
fn parse_index(text: &str) -> Result<Option<Index>, String> {
    let mut index: Option<Index> = crate::json_file::parse(text, "registry index")?;
    if let Some(index) = &mut index {
        (index.versions).retain(|v| semver::Version::parse(&v.version).is_ok());
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_drops_versions_it_cant_read() {
        let text = r#"{ "versions": [
            { "version": "1.0.0", "checksum": "sha256:0", "yanked": true },
            { "version": "one", "checksum": "sha256:0" },
            { "version": "1.1.0", "checksum": "sha256:0", "description": "d" }] }"#;
        let index = parse_index(text).unwrap().unwrap();
        let versions: Vec<&str> = index.versions.iter().map(|v| v.version.as_str()).collect();
        assert_eq!(versions, ["1.0.0", "1.1.0"]);
        assert!(index.versions[0].yanked);
        assert_eq!(index.versions[1].description.as_deref(), Some("d"));
        assert_eq!(parse_index("null").unwrap(), None);
        assert!(parse_index("<html>").is_err());
    }
}
