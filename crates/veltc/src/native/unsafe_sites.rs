//! The `unsafe` code of a module and the `// SAFETY:` rule for it: [`velt_syntax::unsafe_sites`],
//! which `velt fmt` shares, with the test that std follows the rule.

pub(super) use velt_syntax::unsafe_sites::{find, safety_comment, Site, SiteKind};

#[cfg(test)]
mod std_tests {
    use super::*;

    fn velt_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("std is readable") {
            let path = entry.expect("std entry").path();
            if path.is_dir() {
                velt_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "velt") {
                out.push(path);
            }
        }
    }

    /// std is the root of trust: its unsafe code follows the packages' `// SAFETY:` rule, which
    /// builds don't check for std (docs/internals/design/c-ffi.md "The trust boundary").
    /// scripts/std-lint checks the same rule by text (`safety.velt`), so that `cargo xtask
    /// precheck` catches it without a veltc build (#3496); on std both find the same sites.
    #[test]
    fn std_s_unsafe_code_has_safety_comments() {
        let std_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
        let mut files = Vec::new();
        velt_files(&std_root, &mut files);
        files.sort();
        let mut missing = Vec::new();
        for path in &files {
            let src = std::fs::read_to_string(path).expect("std file");
            if !src.contains("unsafe") {
                continue;
            }
            let (module, _) = velt_syntax::parse_file(velt_common::FileId(0), &src);
            for site in find(&module).sites {
                let function = matches!(site.kind, SiteKind::Function(_));
                if !safety_comment(&src, site.span.lo as usize, function) {
                    let line = src[..site.span.lo as usize].lines().count().max(1);
                    let rel = path.strip_prefix(&std_root).unwrap_or(path);
                    missing.push(format!("std/{}:{line}: {:?}", rel.display(), site.kind));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "unsafe code without a `// SAFETY:` comment directly before it (an unsafe function: \
             or an `Unsafe:` paragraph in its doc comment):\n{}",
            missing.join("\n")
        );
    }
}
