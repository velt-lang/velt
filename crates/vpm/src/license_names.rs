//! Which files at a package's root are its license files, by their names: the rule of
//! `packages/registry-core/src/license_names.velt`, which says why it is this narrow. The content
//! checksum depends on it.

const WORDS: [&str; 4] = ["license", "licence", "copying", "notice"];
const TEXTS: [&str; 4] = [".md", ".txt", ".rst", ".html"];
const KINDS: [&str; 10] = [
    "mit", "apache", "bsd", "lesser", "gpl", "lgpl", "agpl", "mpl", "isc", "lib",
];

/// Whether `name`, at a package's root, is a license file, which is distributed with it.
pub(crate) fn is_license_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(rest) = WORDS.iter().find_map(|w| lower.strip_prefix(w)) else {
        return false;
    };
    if rest.is_empty() || TEXTS.contains(&rest) {
        return true;
    }
    if let Some(part) = rest.strip_prefix(['-', '_']) {
        return is_part(part);
    }
    rest.strip_prefix('.').is_some_and(|rest| {
        let kind = |k: &&str| rest.strip_prefix(*k);
        (KINDS.iter().filter_map(kind)).any(|text| text.is_empty() || TEXTS.contains(&text))
    })
}

/// Whether `part` may follow `LICENSE-`: `mit`, `apache-2.0`, `third_party.txt` (lowercased).
fn is_part(part: &str) -> bool {
    let word = |w: &str| w == "key" || w == "keys";
    if !part.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_+".contains(c))
        || part.split(['-', '.', '_', '+']).any(word)
    {
        return false;
    }
    let Some(dot) = part.rfind('.') else {
        return true;
    };
    let ending = &part[dot..];
    TEXTS.contains(&ending)
        || ending.len() > 1 && !ending.contains(|c: char| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::is_license_file;

    /// The names of `list` in a Velt file of them, one a line.
    fn names<'a>(text: &'a str, list: &str) -> Vec<&'a str> {
        let start = text
            .find(&format!("export const {list}"))
            .expect("the list");
        let lines = text[start..].lines().skip(1);
        lines
            .take_while(|l| !l.starts_with(']'))
            .filter_map(|l| l.trim().strip_prefix('"')?.strip_suffix("\","))
            .collect()
    }

    /// The table of registry-core's tests and of the registry conformance suite.
    #[test]
    fn the_names_are_those_the_registry_takes() {
        let core = include_str!("../../../packages/registry-core/tests/_license_names.velt");
        let suite = include_str!("../../../packages/registry-conformance/src/license_names.velt");
        for (list, taken) in [("LICENSE_FILES", true), ("NO_LICENSE_FILES", false)] {
            let table = names(core, list);
            assert!(table.len() >= 15, "{list}: {table:?}");
            assert_eq!(table, names(suite, list), "{list}");
            for name in table {
                assert_eq!(is_license_file(name), taken, "{name}");
            }
        }
    }
}
