//! What the source rewrites read of std's modules before std's unit can be found, kept on disk
//! beside the units (`VELT_UNITS_DISK`, [`super::disk`]) for a check whose std modules the
//! program does not reach are stubs (`CheckOptions::std_stubs`: the module's path and file,
//! no items). The unit's own path hashes what the source scans found, which comes after the
//! rewrites, so these are kept under the driver's key of std's sources alone
//! (`CheckOptions::std_key`): they are facts of std's sources, the same for every program.
//!
//! Written when std's unit is saved, which is only from a check of all of std whose program
//! leaves std's rewrites as they are (`disk::shaped_by_program`). Without a facts file, or with
//! a damaged one, the driver checks with all of std, and that check writes it again when std's
//! unit serves it ([`keep`]).

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;

use crate::{CheckOptions, SourceModule};

/// std's part of what the rewrites read of all modules.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct StdFacts {
    /// std's function type aliases and interfaces with one call signature
    /// (`call_sigs::std_function_names`).
    pub fn_names: FxHashSet<String>,
    /// Whether std has overloads (`overloads::rewrite` gives something), and the names of its
    /// overloaded methods (`Rewritten::methods`).
    pub has_overloads: bool,
    pub methods: FxHashSet<String>,
    /// The class names std's overload rewrite looks up (`overloads::std_lookups`).
    pub lookups: FxHashSet<String>,
    /// The paths of std's modules, those of its unit: what a check with stubs has of std, loaded
    /// or as a stub.
    pub modules: FxHashSet<String>,
}

const MAGIC: &str = "velt-std-facts 1";

/// Where the facts of std's sources for this check are kept: `None` without a key or
/// directory of units.
pub(crate) fn path(opts: CheckOptions) -> Option<PathBuf> {
    path_for(opts.std_key?)
}

/// [`path`] for the key of std's sources `key`.
pub(crate) fn path_for(key: u64) -> Option<PathBuf> {
    super::at::path(key, &format!("{key:016x}{}", suffix()))
}

/// The end of the name of every facts file of this compiler's unit format: `-<format>.facts`.
fn suffix() -> String {
    let format = super::codec::FORMAT
        .iter()
        .fold(0u64, |h, &b| h << 8 | u64::from(b));
    format!("-{format:016x}.facts")
}

/// Does the directory of units (`super::at`), or the toolchain's `shipped`, hold the facts of std's
/// unit for any key, in this compiler's format? Without any, no unit on disk can serve a check,
/// whatever its key.
pub(crate) fn any_kept(shipped: Option<&Path>) -> bool {
    let suffix = suffix();
    let kept = |e: std::fs::DirEntry| e.file_name().to_str().is_some_and(|n| n.ends_with(&suffix));
    (super::at::dir().as_deref().into_iter().chain(shipped))
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .any(|entries| entries.flatten().any(kept))
}

/// The facts of all of std, from the modules as `call_sigs` read them (`call_sigs_input`) and
/// as loaded (`loaded`, which `disk::shaped_by_program` reads), with std's overloaded methods,
/// when it has overloads (`overloads::Rewritten::std_methods`).
fn of(
    call_sigs_input: &[SourceModule],
    loaded: &[SourceModule],
    overloads: Option<&FxHashSet<String>>,
) -> StdFacts {
    StdFacts {
        fn_names: crate::call_sigs::std_function_names(call_sigs_input),
        has_overloads: overloads.is_some(),
        methods: overloads.cloned().unwrap_or_default(),
        lookups: crate::overloads::std_lookups(loaded),
        modules: (loaded.iter().filter(|m| m.is_std))
            .map(|m| m.path.clone())
            .collect(),
    }
}

/// `facts` as text: the magic line, then each set as its length and its names sorted, one per
/// line, and a last line with the checksum of what is above it.
fn encode(facts: &StdFacts) -> String {
    let mut out = format!("{MAGIC}\n{}\n", u8::from(facts.has_overloads));
    for set in [
        &facts.fn_names,
        &facts.methods,
        &facts.lookups,
        &facts.modules,
    ] {
        let mut names: Vec<&String> = set.iter().collect();
        names.sort();
        out.push_str(&format!("{}\n", names.len()));
        for n in names {
            out.push_str(n);
            out.push('\n');
        }
    }
    let sum = checksum(&out);
    out.push_str(&format!("{sum:016x}\n"));
    out
}

fn decode(text: &str) -> Option<StdFacts> {
    let body_end = text.trim_end_matches('\n').rfind('\n')? + 1;
    let (body, sum) = text.split_at(body_end);
    if u64::from_str_radix(sum.trim_end(), 16).ok()? != checksum(body) {
        return None;
    }
    let mut lines = body.lines();
    if lines.next()? != MAGIC {
        return None;
    }
    let has_overloads = match lines.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let mut set = || -> Option<FxHashSet<String>> {
        let n: usize = lines.next()?.parse().ok()?;
        (0..n).map(|_| lines.next().map(str::to_string)).collect()
    };
    let (fn_names, methods, lookups, modules) = (set()?, set()?, set()?, set()?);
    lines.next().is_none().then_some(StdFacts {
        fn_names,
        has_overloads,
        methods,
        lookups,
        modules,
    })
}

fn checksum(text: &str) -> u64 {
    use std::hash::Hasher;
    let mut h = rustc_hash::FxHasher::default();
    h.write(text.as_bytes());
    h.write_usize(text.len());
    h.finish()
}

/// The facts kept at `path`; `None` when there are none or they do not decode.
pub(crate) fn read(path: &Path) -> Option<StdFacts> {
    decode(&std::fs::read_to_string(path).ok()?)
}

/// Keep the facts of all of std ([`of`]) for this check's key, when they are not kept already.
pub(crate) fn keep(
    opts: CheckOptions,
    call_sigs_input: &[SourceModule],
    loaded: &[SourceModule],
    overloads: Option<&FxHashSet<String>>,
) {
    let Some(path) = path(opts) else {
        return;
    };
    if super::at::read_only(&path) {
        return;
    }
    let facts = of(call_sigs_input, loaded, overloads);
    if read(&path).as_ref() != Some(&facts) && !write(&path, &facts) {
        super::made::have(false);
    }
}

/// Write `facts` to `path`: written to a temporary file, then renamed into place. Did it work?
fn write(path: &Path, facts: &StdFacts) -> bool {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = path
        .parent()
        .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
        && std::fs::write(&tmp, encode(facts)).is_ok()
        && std::fs::rename(&tmp, path).is_ok();
    if !written {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> FxHashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn facts_come_back_as_they_were_written() {
        let facts = StdFacts {
            fn_names: set(&["EventListener", "Callback"]),
            has_overloads: true,
            methods: set(&["at"]),
            lookups: set(&[]),
            modules: set(&["std/fs"]),
        };
        assert_eq!(decode(&encode(&facts)), Some(facts));
    }

    #[test]
    fn damaged_facts_are_refused() {
        let facts = StdFacts {
            fn_names: set(&["EventListener"]),
            ..Default::default()
        };
        let text = encode(&facts);
        assert_eq!(
            decode(&text.replace("EventListener", "EventListenex")),
            None
        );
        assert_eq!(decode(&text[..text.len() - 5]), None);
        assert_eq!(decode(""), None);
    }
}
