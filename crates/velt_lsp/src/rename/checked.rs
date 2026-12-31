//! The program with a rename's edits made, checked: it has no diagnostic it hadn't, and every name the
//! check knows denotes the definition it did.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use velt_common::{FileId, Severity, Span};

use super::analysis_is_library;
use super::same::Moves;
use crate::analysis::Analysis;
use crate::names::Role;

/// A place in a file, by the file's path: the two checks number their files each for itself.
type Place<'a> = (&'a Path, u32);

/// What the names of a program denote: at each place, where that is declared.
type Uses<'a> = BTreeMap<Place<'a>, BTreeSet<Place<'a>>>;

/// Refuses `edits`, which give `new` as a name, unless the program is right after them. `check` checks
/// it, told the texts that are other than on disk or in the editor.
pub fn is_right(
    before: &Analysis,
    edits: &[(Span, String)],
    new: &str,
    check: impl FnOnce(HashMap<PathBuf, String>) -> Analysis,
) -> Result<(), String> {
    let files = before.sm.files();
    let moves: HashMap<&Path, Moves> = files
        .map(|(id, f)| (f.path.as_path(), Moves::of(edits, id, new)))
        .filter(|(_, m)| !m.is_empty())
        .collect();
    let texts = (before.sm.files())
        .filter_map(|(_, f)| Some((f.path.clone(), moves.get(&*f.path)?.applied(f.text()))));
    let after = check(texts.collect());
    let to = |(path, lo): Place<'_>| moves.get(path).map_or(lo, |m| m.to(lo, Role::Own));
    let edit_at = |(path, lo): Place<'_>| moves.get(path).and_then(|m| m.edit_at(lo));

    // A message may name what is renamed.
    let mut names: BTreeSet<&str> = edits.iter().map(|(at, _)| before.snippet(*at)).collect();
    names.insert(new);
    let mut known: BTreeMap<_, usize> = BTreeMap::new();
    for (severity, (path, lo), message) in said(before) {
        let at = to((path, lo));
        *known
            .entry((severity, path, at, unnamed(message, &names)))
            .or_default() += 1;
    }
    for (severity, (path, lo), message) in said(&after) {
        let left = known
            .get_mut(&(severity, path, lo, unnamed(message, &names)))
            .filter(|n| **n > 0);
        let Some(left) = left else {
            let file = path.file_name().unwrap_or_default().display();
            return Err(format!(
                "with the name `{new}` {file} would have a new diagnostic: {message}"
            ));
        };
        *left -= 1;
    }

    // What an edit writes counts as one place: a shorthand becomes two names.
    let slot = |place: Place<'_>| edit_at(place).unwrap_or(place.1);
    let was: Uses = moved(uses(before), &|(path, lo)| {
        let lo = to((path, lo));
        (path, slot((path, lo)))
    });
    let is: Uses = moved(uses(&after), &|(path, lo)| (path, slot((path, lo))));
    let other = |(path, lo): Place<'_>| {
        let file = path.file_name().unwrap_or_default().display();
        format!("with the name `{new}` a name in {file} would mean something else, at offset {lo}")
    };
    for (place, defs) in &was {
        let now = is.get(place);
        let same = now.is_some_and(|now| match edit_at(*place) {
            Some(_) => defs.is_subset(now),
            None => defs == now,
        });
        if !same {
            return Err(other(*place));
        }
    }
    match is
        .keys()
        .find(|place| !was.contains_key(*place) && edit_at(**place).is_none())
    {
        Some(place) => Err(other(*place)),
        None => Ok(()),
    }
}

/// The diagnostics of a program, each with where it is.
fn said(of: &Analysis) -> impl Iterator<Item = (u8, Place<'_>, &str)> {
    of.diagnostics.iter().map(|d| {
        let at = d
            .labels
            .first()
            .map(|l| l.span)
            .filter(|s| *s != Span::DUMMY);
        let place = at.map_or((Path::new(""), 0), |s| (path(of, s.file), s.lo));
        let severity = match d.severity {
            Severity::Error => 0,
            _ => 1,
        };
        (severity, place, d.message.as_str())
    })
}

fn path(of: &Analysis, file: FileId) -> &Path {
    &of.sm.get(file).path
}

/// Where each name of the program's own modules stands, and where what it denotes is declared.
fn uses(of: &Analysis) -> impl Iterator<Item = (Place<'_>, Place<'_>)> {
    let own = (0..of.modules.len()).filter(|m| !analysis_is_library(of, *m));
    let ide = of.ide.as_ref();
    own.flat_map(move |m| {
        let file = of.modules[m].file;
        let names = ide.into_iter().flat_map(move |ide| ide.names_in(file));
        names.map(move |(at, def)| {
            let declared = match def.span == Span::DUMMY {
                true => (Path::new(""), 0),
                false => (path(of, def.span.file), def.span.lo),
            };
            ((path(of, at.file), at.lo), declared)
        })
    })
}

fn moved<'a>(
    uses: impl Iterator<Item = (Place<'a>, Place<'a>)>,
    to: &impl Fn(Place<'a>) -> Place<'a>,
) -> Uses<'a> {
    let mut out = Uses::new();
    for (at, declared) in uses {
        out.entry(to(at)).or_default().insert(to(declared));
    }
    out
}

fn unnamed(message: &str, names: &BTreeSet<&str>) -> String {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let words = message.split_inclusive(|c| !is_word(c));
    let parts = words.map(|part| {
        let word = part.trim_end_matches(|c| !is_word(c));
        match names.contains(word) {
            true => format!("•{}", &part[word.len()..]),
            false => part.to_string(),
        }
    });
    // The article follows the name in diagnostics like "an `A`".
    parts.collect::<String>().replace(" an `•`", " a `•`")
}

#[test]
fn only_the_article_before_the_renamed_word_changes() {
    let names = BTreeSet::from(["A", "Row"]);
    let key = |s| unnamed(s, &names);
    assert_eq!(key("prints an `A`"), key("prints a `Row`"));
    assert_ne!(key("prints an `Other`"), key("prints a `Other`"));
    assert_ne!(key("prints an `A`"), key("prints an `AA`"));
}
