//! What a link that found no such system library says besides the linker's own message: which
//! package links it (`links: ["z"]`, a C library's `system`) and what to install (#5793). And of names
//! nothing defines: which package's C library has less for the target than for others.

use vpm::PackageGraph;

/// `error` of linking a program with the C libraries `c_libs` ([`super::c_links`]) for `target`,
/// with a note for each system library it names as not found.
pub fn explain(
    error: String,
    graph: Option<&PackageGraph>,
    c_libs: &[String],
    target: &str,
) -> String {
    let mut out = error;
    for library in super::c_system_libraries(c_libs) {
        if !out.lines().any(|line| not_found(line, &library)) {
            continue;
        }
        let packages: Vec<&str> = (graph.iter().flat_map(|g| g.packages()))
            .filter(|p| {
                p.c_libraries.values().any(|lib| match lib.is_built() {
                    true => lib.links_for(target).contains(&library),
                    false => lib.system_for(target) == Some(library.as_str()),
                })
            })
            .map(|p| p.name.as_str())
            .collect();
        out.push_str(&note(&library, &packages, target));
    }
    if out.lines().any(undefined) {
        for (package, library) in super::c_sources::built(c_libs) {
            let of = (graph.iter().flat_map(|g| g.packages())).find(|p| p.name == package);
            let has = of.and_then(|p| p.c_libraries.get(library));
            let without = has.map_or(vec![], |lib| lib.platforms_without(target));
            out.push_str(&nothing_for_target(package, library, &without, target));
        }
    }
    out
}

/// Does the linker's `line` say that a name is used and nowhere defined: `undefined symbol: f` (lld),
/// ``undefined reference to `f'`` (GNU ld), `Undefined symbols for architecture` (Apple's),
/// `unresolved external symbol f` (`link.exe`)?
fn undefined(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    [
        "undefined symbol",
        "undefined reference",
        "unresolved external",
    ]
    .iter()
    .any(|says| line.contains(says))
}

/// What to say of `package`'s C library `library` where its `platforms` name other targets (`has`) and
/// not this one: what is undefined may be theirs alone. Empty where there is nothing to say.
fn nothing_for_target(package: &str, library: &str, has: &[&str], target: &str) -> String {
    if has.is_empty() {
        return String::new();
    }
    format!(
        "\nC library `{library}` of package `{package}` has `platforms` for `{}` and none for \
         `{target}`: what is undefined may be C the package has for those alone",
        has.join("`, `")
    )
}

/// Does the linker's `line` say it found no library `name`: `unable to find library -lz` (lld),
/// `cannot find -lz` (GNU ld), `library not found for -lz` and `library 'z' not found` (Apple's),
/// `cannot open input file 'z.lib'` (`link.exe`)? Or no `framework:Metal`: `framework not found
/// for -framework Metal` (lld), `framework 'Metal' not found` and `framework not found Metal`
/// (Apple's).
fn not_found(line: &str, name: &str) -> bool {
    if let Some(framework) = name.strip_prefix("framework:") {
        return line.contains("not found")
            && (line.contains(&format!("framework '{framework}'"))
                || line.trim_end().ends_with(&format!("framework {framework}"))
                || (line.trim_end()).ends_with(&format!("framework not found {framework}")));
    }
    if !["find", "not found", "open"]
        .iter()
        .any(|w| line.contains(w))
    {
        return false;
    }
    let flag = format!("-l{name}");
    let file = format!("{name}.lib");
    line.split(|c: char| c.is_whitespace() || "'`\"".contains(c))
        .map(|word| word.trim_end_matches([':', ',']))
        .any(|word| word == flag || word == file)
        || line.contains(&format!("library '{name}' not found"))
}

fn note(library: &str, packages: &[&str], target: &str) -> String {
    let by = match packages {
        [] => String::new(),
        [one] => format!(", linked by package `{one}`,"),
        many => format!(", linked by packages `{}`,", many.join("`, `")),
    };
    let start = match library.strip_prefix("framework:") {
        Some(framework) => format!("\nthe system framework `{framework}`{by} was not found"),
        None => format!("\nthe system library `{library}`{by} was not found"),
    };
    if !velt_link::same_target(target, &velt_link::host_triple()) {
        return format!(
            "{start}: a build for `{target}` has only the platform's own libraries to link with"
        );
    }
    if target.contains("linux") {
        return format!(
            "{start}: install its development package, the one with `lib{library}.so` \
             (`lib{library}.so.1` and the like only run programs)"
        );
    }
    if target.contains("apple") {
        return format!(
            "{start}: the macOS SDK has the system's libraries (`xcode-select --install`), and \
             $LIBRARY_PATH names the directories of others"
        );
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_linker_s_message_is_read() {
        for line in [
            "lld: error: unable to find library -lz",
            "/usr/bin/ld: cannot find -lz: No such file or directory",
            "ld64.lld: error: library not found for -lz",
            "ld: library 'z' not found",
            "LINK : fatal error LNK1181: cannot open input file 'z.lib'",
            "lld-link: error: could not open 'z.lib': no such file or directory",
        ] {
            assert!(not_found(line, "z"), "{line}");
            assert!(!not_found(line, "zstd"), "{line}");
        }
        for line in [
            "ld64.lld: error: framework not found for -framework Metal",
            "ld: framework 'Metal' not found",
            "ld: framework not found Metal",
        ] {
            assert!(not_found(line, "framework:Metal"), "{line}");
            assert!(!not_found(line, "framework:MetalKit"), "{line}");
            assert!(!not_found(line, "framework:Meta"), "{line}");
        }
        assert!(!not_found("ld: cannot find -lzstd: No such file", "z"));
        assert!(!not_found("undefined symbol: -lz", "z"));
    }

    #[test]
    fn the_note_names_the_library_and_what_to_install() {
        let host = velt_link::host_triple();
        let libs = ["z".to_string(), "m".to_string()];
        let error = "lld: error: unable to find library -lz".to_string();
        let text = explain(error.clone(), None, &libs, &host);
        assert!(text.starts_with(&error), "{text}");
        assert_eq!(text.matches("was not found").count(), 1, "{text}");
        let text = note("z", &["tiny"], "x86_64-unknown-linux-gnu");
        assert!(text.contains("the system library `z`, linked by package `tiny`,"));
        let text = note("framework:Metal", &["a", "b"], "x86_64-unknown-linux-gnu");
        assert!(text.contains("the system framework `Metal`, linked by packages `a`, `b`,"));
        let other = explain("undefined symbol: f".into(), None, &libs, &host);
        assert_eq!(other, "undefined symbol: f");
    }
}
