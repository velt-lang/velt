//! What a rename changes held against what every name of the program denotes: before and after, by the
//! syntax ([`crate::names`]) and checked type references.

use std::collections::HashMap;

use velt_common::{FileId, SourceMap, Span};
use velt_syntax::ast;

use super::{analysis_is_library, Renamed};
use crate::names::{self, Role, What};
use crate::text_scan;

pub(super) type Resolved = HashMap<usize, names::Names>;

pub(super) fn resolved(
    analysis: &crate::analysis::Analysis,
    parsed: &HashMap<usize, (ast::Module, String)>,
) -> Resolved {
    let modules = &analysis.modules;
    let by_path: HashMap<&str, usize> = (modules.iter().enumerate())
        .map(|(i, m)| (m.path.as_str(), i))
        .collect();
    let imports = |m: usize| {
        let to = modules[m].imports.iter();
        to.filter_map(|(spec, path)| Some((spec.as_str(), *by_path.get(path.as_str())?)))
            .collect::<HashMap<_, _>>()
    };
    let own: Vec<usize> = (0..modules.len())
        .filter(|m| !analysis_is_library(analysis, *m))
        .collect();
    let ast = |m: usize| match parsed.get(&m) {
        Some((parsed, _)) => parsed,
        None => &*modules[m].ast,
    };
    let modules: Vec<names::Module> = (0..modules.len())
        .map(|m| names::Module {
            ast: ast(m),
            text: match parsed.get(&m) {
                Some((_, text)) => text,
                None => analysis.sm.get(modules[m].file).text(),
            },
            imports: imports(m),
        })
        .collect();
    names::resolve(&modules, &own)
}

impl Renamed<'_> {
    /// Refuses `edits` unless the program is what it was after them, but for the name: read again, each
    /// name in it denotes what it did ([`names`]), none is given twice that wasn't, and every word that
    /// is spelled as the old name or the new one is understood.
    pub(super) fn is_the_same(
        &self,
        before: &Resolved,
        edits: &[(Span, String)],
        new: &str,
    ) -> Result<(), String> {
        let modules = &self.analysis.modules;
        let moves: Vec<Moves> = (0..modules.len())
            .map(|m| Moves::of(edits, modules[m].file, new))
            .collect();
        let mut parsed = HashMap::new();
        for (m, moves) in moves.iter().enumerate().filter(|(_, e)| !e.0.is_empty()) {
            let file = self.analysis.sm.get(modules[m].file);
            let (_, before) = parsed_as(&file.path, file.text());
            let text = moves.applied(file.text());
            let (after, errors) = parsed_as(&file.path, &text);
            if errors > before {
                return Err(self.refusal(new, m, moves.0[0].lo));
            }
            parsed.insert(m, (after, text));
        }
        let after = resolved(self.analysis, &parsed);
        for (&m, before) in before {
            let after = &after[&m];
            let moved = |what: &What| match what {
                What::Declared(at) => {
                    let to = at.iter().map(|(m, lo)| (*m, moves[*m].to(*lo, Role::Own)));
                    What::Declared(to.collect())
                }
                other => other.clone(),
            };
            let mut left = after.at.clone();
            for ((lo, role), what) in &before.at {
                let dest = (moves[m].to(*lo, *role), *role);
                let Some(to) = left.remove(&dest) else {
                    return Err(self.refusal(new, m, *lo));
                };
                let known = || {
                    let span = *before.type_ends.get(&(*lo, *role))?;
                    after.type_ends.get(&dest)?;
                    let def = self.analysis.ide.as_ref()?.def_of(span)?;
                    (def.kind.is_type() && def.span != Span::DUMMY).then_some(def)
                };
                if to == moved(what) {
                    // A use inside an unused alias need not have been checked.
                    // It may still use the old name or start referring to the
                    // renamed type when it already uses the new name.
                    if self.def.kind.is_type()
                        && before.type_ends.contains_key(&(*lo, *role))
                        && match what {
                            What::Letters(word) if word == self.name => {
                                known().is_none_or(|d| d.same_def(&self.def))
                            }
                            What::Letters(word) if word == new => known().is_none(),
                            _ => false,
                        }
                    {
                        return Err(self.refusal(new, m, *lo));
                    }
                    continue;
                }
                // A namespace member, a local type, or a name also used by a type
                // parameter somewhere in the file may be known only by its letters
                // here. Use the checked declaration at that exact type name instead.
                // `is_right` checks that the edited program still names it.
                let same_type = self.def.kind.is_type()
                    && matches!(what, What::Letters(_))
                    && known().is_some_and(|d| match to {
                        What::Letters(_) => d.same_def(&self.def),
                        // After an inner type changes name, the syntax alone may
                        // resolve an unchanged use of a module type again.
                        _ => to == moved(&What::Declared(vec![(d.module, d.span.lo)])),
                    });
                if !same_type {
                    return Err(self.refusal(new, m, *lo));
                }
            }
            // The definition's own name is another for those who import it, and no other is.
            let mut renamed: Vec<&str> = (before.public.iter())
                .map(|n| if *n == self.name { new } else { n })
                .collect();
            renamed.sort_unstable();
            let public = after.public == before.public || after.public == renamed;
            if !left.is_empty() || !public || after.twice.len() > before.twice.len() {
                let lo = moves[m].0.first().map_or(0, |e| e.lo);
                return Err(self.refusal(new, m, lo));
            }
            if !moves[m].0.is_empty() {
                let text = self.analysis.sm.get(modules[m].file).text();
                // (An import's own name for it is another than the definition's.)
                let old: Vec<&str> = [self.name]
                    .into_iter()
                    .chain(
                        moves[m]
                            .0
                            .iter()
                            .map(|e| &text[e.lo as usize..e.hi as usize]),
                    )
                    .chain([new])
                    .collect();
                self.is_understood((m, text), before, (&old, new), |at| at)?;
                let first = moves[m].0[0].lo;
                let changed = moves[m].applied(text);
                self.is_understood((m, &changed), after, (&old, new), |_| first)?;
            }
        }
        Ok(())
    }

    /// Refuses a word of module `m`'s text spelled as one of `spelled`, the names before and after, that the resolver came across
    /// nowhere (`names`): that the check knows it doesn't say that a rename leaves it what it was.
    fn is_understood(
        &self,
        (m, text): (usize, &str),
        names: &names::Names,
        (spelled, new): (&[&str], &str),
        before: impl Fn(u32) -> u32,
    ) -> Result<(), String> {
        for t in text_scan::scan(text, text.len()) {
            let word = &text[t.lo as usize..t.hi as usize];
            let known = || {
                let roles = [Role::Outer, Role::Own, Role::Type];
                let in_text = |s: &Span| s.lo <= t.lo && t.hi <= s.hi;
                roles
                    .iter()
                    .any(|role| names.at.contains_key(&(t.lo, *role)))
                    || names.given_outside.contains(&t.lo)
                    || names.texts.iter().any(in_text)
            };
            // `(x: T) => R`, `[x: A, y?: B]`: the names in such types say nothing. (In `c ? x : y` it is known.)
            let after = text[t.hi as usize..].trim_start();
            let is_label = || after.starts_with(':') || after.starts_with("?:");
            // `#x` is a private name, another than `x`.
            let is_private = || text[..t.lo as usize].ends_with('#');
            if spelled.contains(&word) && !known() && !is_label() && !is_private() {
                return Err(self.refusal(new, m, before(t.lo)));
            }
        }
        Ok(())
    }

    fn refusal(&self, new: &str, m: usize, at: u32) -> String {
        let (sm, file) = (&self.analysis.sm, self.analysis.modules[m].file);
        let name = sm.get(file).path.file_name().unwrap_or_default();
        let (line, _) = sm.line_col(file, at);
        format!(
            "`{new}` cannot take the place of `{}`: {}:{line} would mean something else",
            self.name,
            name.display()
        )
    }
}

/// `text` parsed as the file at `path`, and how many errors that gives.
pub(super) fn parsed_as(path: &std::path::Path, text: &str) -> (ast::Module, usize) {
    let mut sm = SourceMap::new();
    let file = sm.add(path, text);
    let text = sm.get(file).text();
    let (module, diags) = match vpm::sources::is_plain_ts(path) {
        true => velt_syntax::parse_ts_file(file, text),
        false => velt_syntax::parse_file(file, text),
    };
    (module, diags.iter().filter(|d| d.is_error()).count())
}

/// The edits of one file, in order, with where each one's new name is in its text.
pub(super) struct Moves<'a>(Vec<Move<'a>>);

struct Move<'a> {
    lo: u32,
    hi: u32,
    text: &'a str,
    /// Where this module's own name is in `text`: after the property's or the other module's, if that is
    /// written too.
    own: u32,
}

impl<'a> Moves<'a> {
    pub(super) fn of(edits: &'a [(Span, String)], file: FileId, new: &str) -> Moves<'a> {
        let here = edits.iter().filter(|(at, _)| at.file == file);
        let mut moves: Vec<Move> = here
            .map(|(at, text)| {
                let first = text.strip_prefix(new);
                let first = first.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
                Move {
                    lo: at.lo,
                    hi: at.hi,
                    text,
                    own: if first {
                        0
                    } else {
                        (text.len() - new.len()) as u32
                    },
                }
            })
            .collect();
        moves.sort_by_key(|e| e.lo);
        Moves(moves)
    }

    /// The edit whose new text has the offset `at` of the text after the edits, by where that begins.
    pub(super) fn edit_at(&self, at: u32) -> Option<u32> {
        let mut moved = 0i64;
        for e in &self.0 {
            let from = (i64::from(e.lo) + moved) as u32;
            if from <= at && at < from + e.text.len() as u32 {
                return Some(from);
            }
            moved += e.text.len() as i64 - i64::from(e.hi - e.lo);
        }
        None
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn applied(&self, text: &str) -> String {
        let mut out = text.to_string();
        for e in self.0.iter().rev() {
            out.replace_range(e.lo as usize..e.hi as usize, e.text);
        }
        out
    }

    /// Where the name at `lo`, which stands there as `role`, is after the edits.
    pub(super) fn to(&self, lo: u32, role: Role) -> u32 {
        let before = self.0.iter().take_while(|e| e.lo < lo);
        let at = before.fold(lo, |at, e| at + e.text.len() as u32 - (e.hi - e.lo));
        let here = self.0.iter().find(|e| e.lo == lo && role != Role::Outer);
        at + here.map_or(0, |e| e.own)
    }
}
