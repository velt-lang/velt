//! The words of the prelude modules loaded on use ([`crate::on_use`]) that each std file names
//! in code, listed with std in `std/prelude/on_use_words.txt` (#4615): a build with no cache
//! entry for a std file (a first build, `VELT_BUILD_CACHE=off`) reads them there instead of
//! scanning every std file it loads, which cost such a build about a tenth of a `check`.
//!
//! The list is generated (`velt cache std-words --write`, which `cargo xtask precheck` runs when
//! std files changed) and nothing depends on it being current: an entry is used only while its
//! file's contents are the ones it was made from ([`source_key`]) and the list was made for the
//! words of std's on-use modules as they are ([`words_key`]); any other file, or every file when
//! the words changed, is scanned as without the list (and kept in the build cache).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::on_use::{all_words, listed_words, named_words, on_use_modules};
use crate::std_ast::{contents, StdParser, NO_FILE};

/// The list's path under a std root.
pub const NAMED_LIST: &str = "prelude/on_use_words.txt";

/// The first lines of the list.
const HEADER: &str = "\
# The words of the prelude modules loaded on use (on_use.velt) that each std file names in code,
# so that a build without a cache entry for a file need not scan it (#4615). Generated: `velt
# cache std-words --write` (cargo xtask precheck runs it when std files changed). An entry is
# used only while its file's contents are the ones it was made from, so a stale one costs a scan
# of that file, never a different program.
";

/// The line of the list that holds [`words_key`].
const WORDS_LINE: &str = "words ";

/// The list read for one build: per file (its path under the std root, `/`-separated), its
/// [`source_key`] and the words it names. Empty when the list is missing, or was made for other
/// words than the build's.
#[derive(Default)]
pub(crate) struct Named {
    files: HashMap<String, (String, Vec<String>)>,
}

impl Named {
    /// The list's text `src`, for a build whose on-use words are `all` ([`all_words`]).
    pub(crate) fn read(src: &str, all: &[String]) -> Named {
        let mut files = HashMap::new();
        let mut lines = src.lines().filter(|l| !l.starts_with('#'));
        if lines.next().and_then(|l| l.strip_prefix(WORDS_LINE)) != Some(&words_key(all)) {
            return Named::default();
        }
        for line in lines {
            let mut parts = line.split_whitespace();
            let (Some(file), Some(key)) = (parts.next(), parts.next()) else {
                continue;
            };
            let words = parts.map(str::to_string).collect();
            files.insert(file.to_string(), (key.to_string(), words));
        }
        Named { files }
    }

    /// The words std file `file` (its path under the std root) names, when the list has it for
    /// contents `src`.
    pub(crate) fn get(&self, file: &str, src: &str) -> Option<&[String]> {
        let (key, words) = self.files.get(file)?;
        (*key == source_key(src)).then_some(words.as_slice())
    }
}

/// The key a file's contents are listed with: their length and 64-bit hash, as the build cache
/// keys a std file's parse with them ([`contents`]), in hex.
pub(crate) fn source_key(src: &str) -> String {
    let c = contents(src, false);
    let fold = u64::from_le_bytes(c[12..20].try_into().expect("ICE: eight bytes"));
    format!("{:x}.{fold:016x}", src.len())
}

/// The key of the on-use words `all`, in order: a list made for other words is not used.
pub(crate) fn words_key(all: &[String]) -> String {
    source_key(&all.join("\n"))
}

/// `path`, a file under `std`, as the list names it (`/`-separated); `None` outside it.
pub(crate) fn list_path(std: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(std).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

/// What [`refresh`] found: the files listed, and how many entries were stale or missing (or
/// whether the whole list was made for other words).
#[derive(Debug, PartialEq, Eq)]
pub struct Refresh {
    pub files: usize,
    pub stale: usize,
    pub written: bool,
}

/// Makes std's list for the std root `std` again; with `write`, writes it when it differs.
pub fn refresh(std: &Path, write: bool) -> Result<Refresh, String> {
    let (want, files) = render_list(std)?;
    let path = std.join(NAMED_LIST);
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    let all = on_use_words(std)?;
    let old = Named::read(&have, &all);
    let new = Named::read(&want, &all);
    // Entries made again (changed or new), and entries of files std no longer has.
    let changed = (new.files.iter())
        .filter(|(f, entry)| old.files.get(*f) != Some(*entry))
        .count();
    let gone = (old.files.keys())
        .filter(|f| !new.files.contains_key(*f))
        .count();
    let stale = changed + gone;
    let written = write && have != want;
    if written {
        std::fs::write(&path, &want).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(Refresh {
        files,
        stale,
        written,
    })
}

/// The on-use words of the std root `std`, as a build finds them ([`crate::on_use`]).
fn on_use_words(std: &Path) -> Result<Vec<String>, String> {
    let on_use = std.join(velt_common::std_modules::PRELUDE_ON_USE);
    let src = std::fs::read_to_string(&on_use).map_err(|e| format!("{}: {e}", on_use.display()))?;
    let files: Vec<PathBuf> = velt_common::std_modules::prelude_order(&src)
        .map_err(|e| format!("{}: {e}", on_use.display()))?
        .iter()
        .map(|m| {
            std.join("prelude")
                .join(format!("{}.velt", m.trim_start_matches("./")))
        })
        .collect();
    let (pending, _) = on_use_modules(&files, &StdParser::new(None), &listed_words(&src));
    Ok(all_words(&pending))
}

/// The list's text for the std root `std`, and how many files it lists: every std source but
/// the white-box tests, in path order.
pub(crate) fn render_list(std: &Path) -> Result<(String, usize), String> {
    let all = on_use_words(std)?;
    let words: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut files = vec![];
    sources(std, &mut files);
    files.sort();
    let parser = StdParser::new(None);
    let mut out = format!("{HEADER}{WORDS_LINE}{}\n", words_key(&all));
    for file in &files {
        let Ok(src) = std::fs::read_to_string(file) else {
            continue;
        };
        let Some(name) = list_path(std, file) else {
            continue;
        };
        let plain_ts = vpm::sources::is_plain_ts(file);
        let module = parser.parse(NO_FILE, &src, plain_ts, false).0;
        out.push_str(&name);
        out.push(' ');
        out.push_str(&source_key(&src));
        for w in named_words(&src, &module, &words) {
            out.push(' ');
            out.push_str(&w);
        }
        out.push('\n');
    }
    Ok((out, files.len()))
}

/// The std sources under `dir` (`.velt` and `.ts` files, not `*.test.velt`).
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            sources(&path, out);
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if (name.ends_with(".velt") && !name.ends_with(".test.velt")) || name.ends_with(".ts") {
            out.push(path);
        }
    }
}

#[cfg(test)]
#[path = "on_use_named_tests.rs"]
mod tests;
