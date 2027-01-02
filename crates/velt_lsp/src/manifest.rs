//! `package.velt`, the package manifest, is not analyzed as a program: `velt` reads it as data and
//! never compiles it (docs/internals/design/package-manifest.md "Editors"). Its diagnostics are
//! the reader's own (`vpm::manifest::read`, what every `velt` command reports), and completion and
//! hover come from the manifest's field schema (`vpm::manifest::ide`). The registry adds versions
//! and package names to completion, checks the requirements and explains each dependency
//! ([`crate::registry`] fetches in the background; until the data is there it says nothing).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, CompletionItem, CompletionItemKind,
    CompletionList, CompletionTextEdit, Documentation, Hover, HoverContents, InsertTextFormat,
    MarkupContent, MarkupKind, TextEdit, Url, WorkspaceEdit,
};
use velt_common::{Diagnostic, FileId, Severity, Span};
use vpm::manifest::ide::{self, registry as reg};
use vpm::registry::Index;

use crate::line_index::LineIndex;
use crate::registry::{locations_for, Lookup, RegistryData};

/// Whether `path` is a package manifest, or a local file beside or above one.
pub fn is_manifest(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n == vpm::manifest::MANIFEST_FILE)
        || is_local(path)
}

/// Whether `path` is a `package.local.velt`. Its text doesn't say which registry its packages come from,
/// so none is asked about them: a private name could go to the public one.
pub fn is_local(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n == vpm::manifest::LOCAL_FILE)
}

/// What is wrong in the local file `text` at `path`.
pub fn local_diagnostics(text: &str, path: &Path) -> Vec<lsp_types::Diagnostic> {
    let beside = path.with_file_name(vpm::manifest::MANIFEST_FILE);
    let diags = vpm::manifest::read::local_problems(FileId(0), text, !beside.is_file());
    let index = LineIndex::new(text);
    diags.iter().map(|d| convert(&index, d)).collect()
}

/// The diagnostics for manifest `text` (in directory `dir`, for its `velt.lock.json` and
/// `tsCompat` folders): the reader's, warnings for `tsCompat` folders that are not there, then
/// the registry's for the dependencies whose data has arrived; and whether data a dependency needs
/// is still on its way (a fetch this call started or found running), so they change when it arrives.
pub fn diagnostics(
    text: &str,
    data: &RegistryData,
    dir: Option<&Path>,
) -> (Vec<lsp_types::Diagnostic>, bool) {
    let mut diags = vpm::Manifest::read(FileId(0), text)
        .err()
        .unwrap_or_default();
    if let Some(dir) = dir {
        // The folders `velt check --ts-compat` would fail on.
        diags.extend(vpm::manifest::read::missing_ts_compat_dirs(
            FileId(0),
            text,
            dir,
        ));
        diags.extend(vpm::manifest::read::missing_version(FileId(0), text, dir));
        // The `workers` entries that name no file of the package (#5224).
        diags.extend(vpm::manifest::read::missing_workers_files(
            FileId(0),
            text,
            dir,
        ));
    }
    let mut waiting = false;
    if let Some(loc) = locations_for(text, dir) {
        let locked = locked(dir);
        diags.extend(reg::diagnostics(
            text,
            &|name| loc.for_name(name).describe(),
            &mut known_index(data, &loc, &mut waiting),
            &|name| locked.get(name).cloned(),
        ));
    }
    let index = LineIndex::new(text);
    (diags.iter().map(|d| convert(&index, d)).collect(), waiting)
}

fn convert(index: &LineIndex, d: &Diagnostic) -> lsp_types::Diagnostic {
    let span = d.labels.first().map_or(Span::DUMMY, |l| l.span);
    let mut message = d.message.clone();
    for note in &d.notes {
        message.push_str("\nnote: ");
        message.push_str(note);
    }
    lsp_types::Diagnostic {
        range: index.range(span.lo, span.hi),
        severity: Some(match d.severity {
            Severity::Error => lsp_types::DiagnosticSeverity::ERROR,
            Severity::Warning => lsp_types::DiagnosticSeverity::WARNING,
            Severity::Note => lsp_types::DiagnosticSeverity::INFORMATION,
        }),
        source: Some("velt".into()),
        message,
        ..Default::default()
    }
}

/// The versions `velt.lock.json` in `dir` pins.
fn locked(dir: Option<&Path>) -> BTreeMap<String, String> {
    dir.map(vpm::lockfile::locked_versions).unwrap_or_default()
}

/// How long completion waits for registry data that is already on its way (editors do not ask
/// again by themselves).
const COMPLETION_WAIT: Duration = Duration::from_millis(400);

/// `name`'s index when it has been fetched (`Some(None)`: not in the registry); `waiting` is set
/// when a lookup is still on its way.
fn known_index<'a>(
    data: &'a RegistryData,
    loc: &'a vpm::Locations,
    waiting: &'a mut bool,
) -> impl FnMut(&str) -> Option<Option<Index>> + 'a {
    move |name| match data.index(loc, name) {
        Lookup::Ready(index) => Some(index),
        Lookup::Pending => {
            *waiting = true;
            None
        }
        Lookup::Unavailable => None,
    }
}

/// Completions at byte `offset` of manifest `text`: the schema's, plus versions or package names
/// from the registry. Completion waits a little for registry data on its way, and is marked
/// incomplete if it is still missing (the editor asks again on the next keystroke).
pub fn completion(
    text: &str,
    offset: u32,
    data: &RegistryData,
    dir: Option<&Path>,
    local: bool,
) -> CompletionList {
    let mut items = ide::completions(text, offset, local);
    let mut incomplete = false;
    let loc = (!local).then(|| locations_for(text, dir)).flatten();
    if let (Some(c), Some(loc)) = (reg::cursor(text, offset), loc) {
        match &c.ask {
            reg::Ask::Versions { name } => match data
                .settle(COMPLETION_WAIT, || data.index(&loc, name))
            {
                Lookup::Ready(Some(index)) => items.extend(reg::version_completions(&c, &index)),
                Lookup::Pending => incomplete = true,
                Lookup::Ready(None) | Lookup::Unavailable => {}
            },
            reg::Ask::Names { query, .. } => {
                match data.settle(COMPLETION_WAIT, || data.search(&loc, query)) {
                    Lookup::Ready(hits) => items.extend(reg::name_completions(&c, &hits)),
                    Lookup::Pending => incomplete = true,
                    Lookup::Unavailable => {}
                }
            }
        }
    }
    let index = LineIndex::new(text);
    CompletionList {
        is_incomplete: incomplete,
        items: items.into_iter().map(|c| item(&index, c)).collect(),
    }
}

fn item(index: &LineIndex, c: ide::Completion) -> CompletionItem {
    CompletionItem {
        label: c.label,
        kind: Some(match c.kind {
            ide::CompletionKind::Field => CompletionItemKind::FIELD,
            ide::CompletionKind::Value => CompletionItemKind::VALUE,
        }),
        detail: Some(c.detail),
        documentation: Some(Documentation::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value: c.doc,
        })),
        sort_text: Some(c.sort),
        text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
            index.range(c.replace.start, c.replace.end),
            c.text,
        ))),
        insert_text_format: Some(if c.snippet {
            InsertTextFormat::SNIPPET
        } else {
            InsertTextFormat::PLAIN_TEXT
        }),
        ..Default::default()
    }
}

/// Hover at byte `offset` of manifest `text` (in directory `dir`, for its `velt.lock.json`): a
/// field's documentation, or what the registry says about a dependency.
pub fn hover(
    text: &str,
    offset: u32,
    data: &RegistryData,
    dir: Option<&Path>,
    local: bool,
) -> Option<Hover> {
    let dependency = reg::dependency_at(text, offset).filter(|_| !local);
    let (markdown, range) = match dependency {
        Some(dep) => {
            let loc = locations_for(text, dir)?;
            let index = match data.index(&loc, &dep.name) {
                Lookup::Ready(index) => index,
                Lookup::Pending | Lookup::Unavailable
                    if dep.source != vpm::manifest::ide::registry::DependencySource::Registry =>
                {
                    None
                }
                Lookup::Pending | Lookup::Unavailable => return None,
            };
            let locked = locked(dir).remove(&dep.name);
            let text = reg::hover(&dep, index.as_ref(), locked.as_deref());
            (text, dep.name_range)
        }
        None => {
            let h = ide::hover(text, offset, local)?;
            (h.markdown, h.range)
        }
    };
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: markdown,
        }),
        range: Some(LineIndex::new(text).range(range.start, range.end)),
    })
}

/// Quick fixes for bytes `lo..hi` of manifest `text` at `uri` (in directory `dir`): move a
/// requirement to the newest version.
pub fn code_actions(
    uri: &Url,
    text: &str,
    (lo, hi): (u32, u32),
    data: &RegistryData,
    dir: Option<&Path>,
) -> Vec<CodeActionOrCommand> {
    let Some(loc) = locations_for(text, dir) else {
        return vec![];
    };
    let index = LineIndex::new(text);
    // A fix needs data that has arrived; one still on its way is offered on a later ask.
    let mut waiting = false;
    let mut lookup = known_index(data, &loc, &mut waiting);
    let locked = locked(dir);
    let fixes = reg::fixes(text, lo, hi, &mut lookup, &|name| locked.get(name).cloned());
    fixes
        .into_iter()
        .map(|fix| {
            let edit = TextEdit::new(index.range(fix.range.start, fix.range.end), fix.text);
            CodeActionOrCommand::CodeAction(CodeAction {
                title: fix.title,
                kind: Some(CodeActionKind::QUICKFIX),
                edit: Some(WorkspaceEdit::new(HashMap::from([(
                    uri.clone(),
                    vec![edit],
                )]))),
                ..Default::default()
            })
        })
        .collect()
}
