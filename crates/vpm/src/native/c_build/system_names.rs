//! What a library gets from the system, so that a neighbour in its package which defines the same name
//! isn't taken for what it calls ([`super::together`]).

use std::collections::BTreeSet;
use std::path::Path;

use super::{apple_sdk, CBuildRequest, Tool, OBJECTS};

/// Which of `names` library `lib` finds without its neighbours: in the target's C library, or in a
/// system library it `links`, where this machine has that one (another system's isn't here, and its
/// names are then a neighbour's). Linkers are asked, with a source that uses the names.
pub(super) fn found(
    req: &CBuildRequest,
    lib: &str,
    mut names: BTreeSet<String>,
    tool: &Tool,
    bundle: &Path,
) -> Result<BTreeSet<String>, String> {
    let mut found = BTreeSet::new();
    let library = (req.manifest.c_source_libraries()).find(|(name, _)| *name == lib);
    let links = library.map_or(vec![], |(_, l)| l.links_for(req.target));
    let mut asked = vec![Vec::new()];
    asked.extend(
        links
            .iter()
            .filter_map(|link| system_link(req.target, link)),
    );
    let dir = bundle.join(OBJECTS);
    for link in asked {
        // What is left out of `names` by an error, one linker's 20 at a time.
        let mut had = names.clone();
        while !had.is_empty() {
            let Err(said) = link_names(req.target, &had, &link, tool, &dir) else {
                break;
            };
            let words: BTreeSet<&str> = (said.lines())
                .filter(|l| l.contains("undefined symbol"))
                .flat_map(|l| l.split(|c: char| c.is_whitespace() || "'`\"".contains(c)))
                .collect();
            let before = had.len();
            had.retain(|name| !words.contains(symbol(req.target, name).as_str()));
            if had.len() == before {
                // The system library isn't here.
                if !link.is_empty() {
                    had.clear();
                    break;
                }
                return Err(format!("asking for the C library's functions: {said}"));
            }
        }
        names.retain(|name| !had.contains(name));
        found.extend(had);
    }
    Ok(found)
}

/// The linker's arguments for system library `link` of a manifest, and for where this machine has it.
fn system_link(target: &str, link: &str) -> Option<Vec<String>> {
    let (mut args, frameworks) = match link.strip_prefix("framework:") {
        Some(name) => (vec!["-framework".to_string(), name.to_string()], true),
        None => (vec![format!("-l{link}")], false),
    };
    if target.contains("apple") {
        let sdk = apple_sdk::find(target).ok()?;
        let dir = match frameworks {
            true => format!("-F{}/System/Library/Frameworks", sdk.display()),
            false => format!("-L{}/usr/lib", sdk.display()),
        };
        args.push(dir);
    } else if super::system_cc::is_android(target) {
        // The NDK's clang has the system's beside it.
    } else if target.contains("linux") {
        if !(cfg!(target_os = "linux") && target.starts_with(std::env::consts::ARCH)) {
            return None;
        }
        let dirs = crate::native::crate_tools::library_dirs().into_iter();
        args.extend(
            dirs.filter(|d| d.is_dir())
                .map(|d| format!("-L{}", d.display())),
        );
    }
    Some(args)
}

/// C name `name` as `target`'s objects have it.
fn symbol(target: &str, name: &str) -> String {
    let before = if target.contains("apple") { "_" } else { "" };
    format!("{before}{name}")
}

/// Link a shared library that uses `names` with `link`, and nothing left undefined.
fn link_names(
    target: &str,
    names: &BTreeSet<String>,
    link: &[String],
    tool: &Tool,
    dir: &Path,
) -> Result<(), String> {
    let mut source = String::new();
    for (n, name) in names.iter().enumerate() {
        let name = symbol(target, name);
        source.push_str(&format!("extern char name{n}[] __asm__(\"{name}\");\n"));
    }
    source.push_str("void *velt_names[] = {\n");
    source.extend((0..names.len()).map(|n| format!("  name{n},\n")));
    source.push_str("};\n");
    std::fs::write(dir.join("names.c"), source)
        .map_err(|e| format!("cannot write in `{}`: {e}", dir.display()))?;
    let mut args: Vec<String> = ["cc", "-target", tool.target, "-shared", "-fPIC", "-w"]
        .map(String::from)
        .to_vec();
    args.extend(["names.c", "-o", "names.out"].map(String::from));
    if target.contains("apple") {
        args.push("-Wl,-undefined,error".to_string());
    } else if !target.contains("windows") {
        args.extend(["-Wl,-z,defs", "-lm"].map(String::from));
    }
    args.extend(link.iter().cloned());
    tool.run(dir, &args)
}
