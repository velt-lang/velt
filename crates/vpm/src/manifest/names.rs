//! Package names (docs/internals/contracts/manifest.md "Package names"): a name is its import path,
//! one or more segments joined by `/`. `packages/registry-core/src/names.velt` has the same rules, and
//! `packages/velt-cli/tests/readers` holds the two together.

/// Names no package may have: a package's modules are named after it (`std/x`), and `velt` (and
/// `std`, its former name) is the standard library's namespace (`velt/fs`).
pub const RESERVED_NAMES: &[&str] = &["std", "velt"];

/// The most characters a name with a `/` has.
pub const MAX_NAME: usize = 128;

/// Whether `name` is a valid package name: a [root](is_valid_segment) and the
/// [segments below it](is_valid_lower_segment), `/` between them, not `std` or `velt` alone, and nothing
/// below `std` (the compiler's name for std's own modules).
pub fn is_valid_package_name(name: &str) -> bool {
    if !name.contains('/') {
        return !RESERVED_NAMES.contains(&name) && is_valid_segment(name);
    }
    let mut segments = name.split('/');
    name.len() <= MAX_NAME
        && !name.starts_with("std/")
        && segments.next().is_some_and(is_valid_segment)
        && segments.all(is_valid_lower_segment)
}

/// The first segment of a package name, or its only one: lowercase letters and digits starting with a letter, words joined
/// by single `-` or `_` (never doubled, mixed or at the end), not a Windows device name (a segment
/// is a directory).
pub fn is_valid_segment(segment: &str) -> bool {
    is_valid_scope_part(segment) && segment.starts_with(|c: char| c.is_ascii_lowercase())
}

/// A segment below the first: like it, but it may start with a digit (`acme/3d`, `acme/64bit`). It has a
/// letter somewhere: a number alone would read as a version's.
pub fn is_valid_lower_segment(segment: &str) -> bool {
    is_valid_scope_part(segment) && segment.contains(|c: char| c.is_ascii_lowercase())
}

/// Whether `name` may name a package in `package.velt` (`name` and `dependencies`): a valid
/// [package name](is_valid_package_name), or npm's scoped `@scope/name`, whose two parts are
/// lowercase words like a segment's.
pub fn is_valid_dependency_name(name: &str) -> bool {
    match split_scoped(name) {
        Some((scope, rest)) => is_valid_scope_part(scope) && is_valid_scope_part(rest),
        None => is_valid_package_name(name),
    }
}

/// A scoped name's scope and name (`@sigx/reactivity` → (`sigx`, `reactivity`)), as npm writes
/// them; `None` for an unscoped name.
pub fn split_scoped(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix('@')?.split_once('/')
}

/// One part of a scoped name: lowercase letters and digits starting with one, words joined by
/// single `-` or `_`, not a Windows device name (each part is a directory in `node_modules`).
pub fn is_valid_scope_part(part: &str) -> bool {
    !is_windows_device_name(part)
        && separators_ok(part)
        && part.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && part
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_'))
}

/// The official packages: their names are import paths beside the standard library's modules, so an
/// import of one that isn't a dependency says to add it.
pub const OFFICIAL_PACKAGES: &[&str] = &[
    "velt/cloudflare",
    "velt/cloudflare/host",
    "velt/db/postgres",
    "velt/db/redis",
    "velt/db/sqlite",
    "velt/gui",
    "velt/net/http/router",
    "velt/net/http/server",
];

/// The official package that the import `spec` names, or names a module of.
pub fn official_package(spec: &str) -> Option<&'static str> {
    prefixes(spec).find_map(|p| OFFICIAL_PACKAGES.iter().copied().find(|name| *name == p))
}

/// The official packages' names before (most of them from when they were no import paths), for the
/// messages about one that isn't found (packages/vpm/src/manifest/official.velt has the same table).
const RENAMED: &[(&str, &str)] = &[
    ("cloudflare", "velt/cloudflare"),
    ("gui", "velt/gui"),
    ("host-cloudflare", "velt/cloudflare/host"),
    ("http-server", "velt/net/http/server"),
    ("postgres", "velt/db/postgres"),
    ("redis", "velt/db/redis"),
    ("sqlite", "velt/db/sqlite"),
    ("velt/web", "velt/net/http/router"),
    ("web", "velt/net/http/router"),
];

/// The official package that was named `name`.
pub fn renamed_package(name: &str) -> Option<&'static str> {
    (RENAMED.iter().find(|(old, _)| *old == name)).map(|(_, new)| *new)
}

/// An import of an official package by its old name.
pub struct RenamedImport<'a> {
    /// `http-server`.
    pub old: &'a str,
    /// `velt/net/http/server`.
    pub new: &'static str,
    /// What to import now: `velt/net/http/server/websocket` for `http-server/websocket`.
    pub import: String,
}

/// The import `spec` when it is of an official package by its old name.
pub fn renamed_import(spec: &str) -> Option<RenamedImport<'_>> {
    prefixes(spec).find_map(|old| {
        let new = renamed_package(old)?;
        let import = format!("{new}{}", &spec[old.len()..]);
        Some(RenamedImport { old, new, import })
    })
}

/// The directory in velt's `packages` of the official package `name`: what it was called before,
/// but for one that got a new directory with its name.
pub fn directory_of(name: &str) -> &str {
    if name == "velt/net/http/router" {
        return "http-router";
    }
    (RENAMED.iter().find(|(_, new)| *new == name)).map_or(name, |(old, _)| *old)
}

/// The package names an import `spec` may be of, the longest first: `spec` and what is before each
/// of its `/`s (`a/b/c`, `a/b`, `a`).
pub fn prefixes(spec: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(spec), |s| s.rfind('/').map(|i| &s[..i]))
}

/// Whether `name` is a device name on Windows (`con`, `prn`, `aux`, `nul`, `com0`–`com9`,
/// `lpt0`–`lpt9`, in any case): a file or directory of that name can't be created there, so a
/// package or registry user may not have it.
pub fn is_windows_device_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match lower.as_bytes() {
        b"con" | b"prn" | b"aux" | b"nul" => true,
        [b'c', b'o', b'm', d] | [b'l', b'p', b't', d] => d.is_ascii_digit(),
        _ => false,
    }
}

/// Whether `name` is a root, the first segment of names: `velt` too, which is no package.
pub fn is_root(name: &str) -> bool {
    name != "std" && is_valid_segment(name)
}

/// The root of the package `name`: its first segment (`acme/auth` → `acme`).
pub fn root_of(name: &str) -> &str {
    name.split('/').next().unwrap_or(name)
}

/// The last segment of the package `name`, which what it builds is called (`acme/auth` → `auth`).
pub fn last_segment(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// The package `name` as the name of one file or directory: `.` for each `/`, which no segment has
/// (`acme/auth` → `acme.auth`). A scoped name keeps its `/`: it is npm's, and stays two levels.
pub fn file_name(name: &str) -> String {
    if name.starts_with('@') {
        name.to_string()
    } else {
        name.replace('/', ".")
    }
}

/// `-` and `_` separate words, one at a time and never at the end: `my--pkg`, `my__pkg`, `my-_pkg`
/// and `pkg-` are refused, so that the `__` in a library's file name (`velt_c_<name>__<library>`)
/// ends the package's name. `-` and `_` count as the same character where names must be unique.
fn separators_ok(name: &str) -> bool {
    let sep = |c: u8| c == b'-' || c == b'_';
    !name.ends_with(['-', '_']) && !name.as_bytes().windows(2).any(|w| sep(w[0]) && sep(w[1]))
}

/// Why `name` can't be a package's `name`. The message names the value, not the field: callers
/// prefix it.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    check(
        name,
        "package name",
        "use lowercase letters and digits, starting with a letter, with single `-` or `_` between words: not doubled, mixed or at the end",
    )
}

/// Why `name` can't be a key of `dependencies`.
pub(crate) fn check_dependency_name(name: &str) -> Result<(), String> {
    check(
        name,
        "dependency name",
        "lowercase letters and digits, starting with a letter, with single `-` or `_` between words",
    )
}

/// `Err` unless `name`, a `what`, is valid; `rules` says what one word of it may be.
fn check(name: &str, what: &str, rules: &str) -> Result<(), String> {
    if is_valid_dependency_name(name) {
        return Ok(());
    }
    if name.starts_with('@') {
        return Err(format!(
            "invalid scoped {what} `{name}` (`@scope/name`, each part lowercase letters and digits with single `-` or `_` between words)"
        ));
    }
    if RESERVED_NAMES.contains(&name) || name.starts_with("std/") {
        return Err(format!(
            "the package name `{name}` is reserved for the standard library"
        ));
    }
    if is_windows_device_name(name) {
        return Err(format!(
            "the package name `{name}` is a device name on Windows (`con`, `nul`, `com1`, …)"
        ));
    }
    if !name.contains('/') {
        return Err(format!("invalid {what} `{name}` ({rules})"));
    }
    if let Some(segment) = name.split('/').find(|s| is_windows_device_name(s)) {
        return Err(format!(
            "the {what} `{name}` has the segment `{segment}`, a device name on Windows (`con`, `nul`, `com1`, …)"
        ));
    }
    if name.len() > MAX_NAME && name.is_ascii() {
        return Err(format!(
            "the {what} `{name}` is longer than {MAX_NAME} characters"
        ));
    }
    Err(format!(
        "invalid {what} `{name}` (segments joined by `/`, each lowercase letters and digits with a letter among them, the first starting with one, with single `-` or `_` between words)"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_path_of_segments() {
        for name in [
            "sqlite",
            "acme/auth",
            "velt/net/http/server",
            "my-app/my_lib",
            "acme/index",
            "acme/std",
            "velt/net/http/router",
            "acme/3d",
            "acme/3d/physics",
            "acme/64bit-x_2",
            "acme/2-d",
        ] {
            assert!(is_valid_package_name(name), "{name}");
            assert_eq!(check_name(name), Ok(()));
            assert_eq!(check_dependency_name(name), Ok(()));
        }
        for name in [
            "", "std", "velt", "std/fs", "/a", "a/", "a//b", "a/B", "a/3", "a/1-2", "3d", "3d/a",
            "a/-3d", "a/3d-", "a/3D", "a/b-", "a/b--c", "a/../b", "a/.b", "a/b.c", "a/@b", "a\\b",
            "acme/con", "nul/x", "a/é",
        ] {
            assert!(!is_valid_package_name(name), "{name}");
            assert!(check_name(name).is_err(), "{name}");
        }
        let longest = format!("a/{}", "b".repeat(MAX_NAME - 2));
        assert!(is_valid_package_name(&longest));
        let longer = format!("{longest}b");
        assert!(check_name(&longer).unwrap_err().contains("longer than 128"));
        // One word may be as long as it always could.
        assert!(is_valid_package_name(&"a".repeat(MAX_NAME + 1)));
    }

    #[test]
    fn an_import_may_be_of_each_prefix() {
        let all: Vec<&str> = prefixes("a/b/c").collect();
        assert_eq!(all, ["a/b/c", "a/b", "a"]);
        let server = Some("velt/net/http/server");
        assert_eq!(official_package("velt/net/http/server"), server);
        assert_eq!(official_package("velt/net/http/server/websocket"), server);
        assert_eq!(official_package("velt/net/http"), None);
        assert_eq!(official_package("velt/net/http/routers"), None);
        // No alias: its name before is no package's.
        assert_eq!(official_package("velt/web"), None);
    }

    #[test]
    fn an_official_package_s_old_name_leads_to_the_new_one() {
        for (old, new) in RENAMED {
            assert_eq!(renamed_package(old), Some(*new));
            assert!(OFFICIAL_PACKAGES.contains(new), "{new}");
        }
        assert_eq!(renamed_package("velt/net/http/router"), None);
        assert_eq!(renamed_package("json"), None);
    }

    #[test]
    fn a_refusal_names_the_segment() {
        let err = check_dependency_name("acme/con").unwrap_err();
        assert!(err.contains("the segment `con`"), "{err}");
        let err = check_name("std/fs").unwrap_err();
        assert!(err.contains("reserved for the standard library"), "{err}");
        let err = check_name("acme/Auth").unwrap_err();
        assert!(err.contains("segments joined by `/`"), "{err}");
    }

    #[test]
    fn files_and_programs_named_after_a_package() {
        assert_eq!(file_name("sqlite"), "sqlite");
        assert_eq!(file_name("velt/db/sqlite"), "velt.db.sqlite");
        assert_eq!(file_name("@acme/db"), "@acme/db");
        assert_eq!(file_name("acme/3d"), "acme.3d");
        assert_eq!(last_segment("acme/3d"), "3d");
        assert!(!is_root("3d"));
        assert_eq!(last_segment("velt/db/sqlite"), "sqlite");
        assert_eq!(root_of("velt/db/sqlite"), "velt");
        assert_eq!(root_of("sqlite"), "sqlite");
        assert!(is_root("acme") && is_root("velt"));
        assert!(!is_root("std") && !is_root("a/b") && !is_root("@a"));
        assert_eq!(last_segment("sqlite"), "sqlite");
        assert_eq!(last_segment("@acme/db"), "db");
    }
}
