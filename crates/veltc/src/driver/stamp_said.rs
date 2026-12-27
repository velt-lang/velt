//! What a build said, kept in its stamp (`stamp.rs`): the warnings of a build that made its program,
//! as data, so an unchanged build that isn't made again says them again: the text, `--json` and
//! `velt test`'s document are made of the session's diagnostics either way.
//!
//! A warning names its places by the file and the offsets in it. The files are read again for that:
//! the stamp says they are unchanged, and the hash kept here is of the text the offsets are for.

use std::path::Path;

use serde_json::{json, Map, Value};
use velt_common::{Applicability, Diagnostic, FileId, Fix, Label, Severity, SourceMap, Span};
use vpm::probe::content_hash;

use super::Session;

/// What the stamp of a build that said nothing has for it.
pub(super) const NOTHING: &str = "-";

/// `sess`'s diagnostics as one line, or `None` when they can't be told from the files a stamp
/// records: a place in code no file holds (a generated module, `virtual_root`), what a generator
/// reported (what it read isn't known then), an error.
pub(super) fn line(sess: &Session, virtual_root: Option<&Path>) -> Option<String> {
    if sess.diagnostics.is_empty() {
        return Some(NOTHING.to_string());
    }
    if sess.has_errors() || !sess.generator_reports.is_empty() {
        return None;
    }
    let mut files = Files {
        sm: &sess.sm,
        virtual_root,
        named: vec![],
    };
    let said: Option<Vec<Value>> = (sess.diagnostics.iter()).map(|d| files.told(d)).collect();
    let said = said?;
    // A file named relative to the working directory is said so: another directory's build says
    // another text.
    let relative = files.named.iter().any(|(id, _)| {
        let path = &sess.sm.get(*id).path;
        !path.is_absolute()
    });
    let dir = match relative {
        true => Some(current_dir()?),
        false => None,
    };
    let mut kept: Vec<Value> = vec![];
    for (id, hash) in &files.named {
        kept.push(json!([sess.sm.get(*id).path.to_str()?, hash]));
    }
    // `serde_json` writes line breaks as `\n`: it is one line.
    Some(json!({ "dir": dir, "files": kept, "said": said }).to_string())
}

/// The diagnostics [`line`] wrote, with the files they name; `None` when this build would say them
/// in other words, or a file isn't what it was.
pub(super) fn read(line: &str) -> Option<(SourceMap, Vec<Diagnostic>)> {
    let mut sm = SourceMap::new();
    if line == NOTHING {
        return Some((sm, vec![]));
    }
    let kept: Value = serde_json::from_str(line).ok()?;
    let dir = kept.get("dir")?;
    if !dir.is_null() && dir.as_str() != current_dir().as_deref() {
        return None;
    }
    for file in kept.get("files")?.as_array()? {
        let (path, hash) = (file.get(0)?.as_str()?, file.get(1)?.as_str()?);
        let text = std::fs::read_to_string(path).ok()?;
        (content_hash(text.as_bytes()) == hash).then_some(())?;
        sm.add(path, text);
    }
    let said = kept.get("said")?.as_array()?;
    let said: Option<Vec<Diagnostic>> = said.iter().map(|d| diagnostic(d, &sm)).collect();
    Some((sm, said?))
}

fn current_dir() -> Option<String> {
    std::env::current_dir().ok()?.to_str().map(String::from)
}

/// The files the diagnostics name, in the order they are named first.
struct Files<'a> {
    sm: &'a SourceMap,
    virtual_root: Option<&'a Path>,
    named: Vec<(FileId, String)>,
}

impl Files<'_> {
    fn told(&mut self, d: &Diagnostic) -> Option<Value> {
        let severity = match d.severity {
            Severity::Error => return None,
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        let mut labels = vec![];
        for l in &d.labels {
            labels.push(json!([self.place(l.span)?, l.message]));
        }
        let mut fixes = vec![];
        for f in &d.fixes {
            let mut edits = vec![];
            for (span, text) in &f.edits {
                edits.push(json!([self.place(*span)?, text]));
            }
            let applicability = match f.applicability {
                Applicability::Safe => "safe",
                Applicability::Review => "review",
                Applicability::Manual => "manual",
            };
            fixes.push(json!([f.title, applicability, edits]));
        }
        let mut told = Map::new();
        told.insert("severity".into(), json!(severity));
        told.insert("message".into(), json!(d.message));
        told.insert("labels".into(), json!(labels));
        told.insert("notes".into(), json!(d.notes));
        told.insert("code".into(), json!(d.code.as_deref()));
        told.insert("fixes".into(), json!(fixes));
        Some(Value::Object(told))
    }

    /// `span` as `[file, lo, hi]`.
    fn place(&mut self, span: Span) -> Option<Value> {
        let known = self.named.iter().position(|(id, _)| *id == span.file);
        let at = match known {
            Some(at) => at,
            None => {
                let there = (span.file.0 as usize) < self.sm.files().count();
                let file = there.then(|| self.sm.get(span.file))?;
                let generated = file.path.starts_with(crate::generate::GENERATED_DIR);
                // Offsets of a file with room for edits (`velt dev`) are not those of its text.
                let as_written = file.is_written(file.text());
                if generated || !as_written || self.virtual_root == Some(file.path.as_path()) {
                    return None;
                }
                let hash = content_hash(file.text().as_bytes());
                self.named.push((span.file, hash));
                self.named.len() - 1
            }
        };
        Some(json!([at, span.lo, span.hi]))
    }
}

fn diagnostic(d: &Value, sm: &SourceMap) -> Option<Diagnostic> {
    let texts = |v: &Value| -> Option<Vec<String>> {
        (v.as_array()?.iter())
            .map(|t| t.as_str().map(String::from))
            .collect()
    };
    let mut labels = vec![];
    for l in d.get("labels")?.as_array()? {
        labels.push(Label {
            span: span(l.get(0)?, sm)?,
            message: l.get(1)?.as_str()?.to_string(),
        });
    }
    let mut fixes = vec![];
    for f in d.get("fixes")?.as_array()? {
        let mut edits = vec![];
        for e in f.get(2)?.as_array()? {
            edits.push((span(e.get(0)?, sm)?, e.get(1)?.as_str()?.to_string()));
        }
        fixes.push(Fix {
            title: f.get(0)?.as_str()?.to_string(),
            edits,
            applicability: match f.get(1)?.as_str()? {
                "safe" => Applicability::Safe,
                "review" => Applicability::Review,
                "manual" => Applicability::Manual,
                _ => return None,
            },
        });
    }
    Some(Diagnostic {
        severity: match d.get("severity")?.as_str()? {
            "warning" => Severity::Warning,
            "note" => Severity::Note,
            _ => return None,
        },
        message: d.get("message")?.as_str()?.to_string(),
        labels,
        notes: texts(d.get("notes")?)?,
        code: match d.get("code")? {
            Value::Null => None,
            code => Some(code.as_str()?.into()),
        },
        fixes,
    })
}

/// The span of `[file, lo, hi]`, whose ends are places in the file's text.
fn span(v: &Value, sm: &SourceMap) -> Option<Span> {
    let number = |i: usize| u32::try_from(v.get(i)?.as_u64()?).ok();
    let (file, lo, hi) = (number(0)?, number(1)?, number(2)?);
    let there = (file as usize) < sm.files().count();
    let text = there.then(|| sm.get(FileId(file)).text())?;
    let at = |i: u32| text.is_char_boundary(i as usize);
    (at(lo) && at(hi)).then_some(Span::new(FileId(file), lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(path: &Path, text: &str) -> Session {
        let mut sess = Session::new();
        sess.sm.add("generated", "not named");
        let file = sess.sm.add(path, text);
        let at = |lo, hi| Span::new(file, lo, hi);
        let fix = Fix::replace("say \"b\"", at(0, 1), "b\n", Applicability::Review);
        sess.diagnostics.push(
            Diagnostic::warning("a\nwarning with \"é\"", at(2, 4))
                .with_label(at(0, 1), "here")
                .with_note("a note")
                .with_code("some-rule")
                .with_fix(fix),
        );
        sess.diagnostics
            .push(Diagnostic::warning("plain", at(5, 5)));
        sess
    }

    fn shown(sm: &SourceMap, all: &[Diagnostic]) -> Vec<String> {
        (all.iter())
            .map(|d| format!("{}\n{:?}", d.render(sm), (&d.code, d.fixes.len())))
            .collect()
    }

    #[test]
    fn warnings_come_back_as_they_were_said() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.velt");
        let text = "a\né\nb";
        std::fs::write(&path, text).unwrap();
        let sess = session(&path, text);
        let kept = line(&sess, None).unwrap();
        assert!(!kept.contains('\n'), "{kept}");
        let (sm, said) = read(&kept).unwrap();
        assert_eq!(shown(&sm, &said), shown(&sess.sm, &sess.diagnostics));
        assert_eq!(said[0].fixes[0].edits[0].1, "b\n");
        assert_eq!(said[0].fixes[0].applicability, Applicability::Review);

        // Another text under the offsets, whose letters begin where the old ones did, and one where
        // they lie within a letter.
        for other in ["b\né\na", "é\na\nb"] {
            std::fs::write(&path, other).unwrap();
            assert!(read(&kept).is_none(), "{other}");
        }
        std::fs::remove_file(&path).unwrap();
        assert!(read(&kept).is_none());
        for cut in 1..kept.len() {
            if kept.is_char_boundary(cut) {
                assert!(read(&kept[..cut]).is_none(), "cut at {cut}");
            }
        }
    }

    #[test]
    fn what_no_file_holds_is_not_kept() {
        let path = Path::new("main.velt");
        let sess = session(path, "a\né\nb");
        assert!(line(&sess, None).is_some());
        assert!(line(&sess, Some(path)).is_none());
        let generated = Path::new(crate::generate::GENERATED_DIR).join("g.velt");
        assert!(line(&session(&generated, "a\né\nb"), None).is_none());
        let mut failed = session(path, "a\né\nb");
        let span = failed.diagnostics[1].labels[0].span;
        failed.diagnostics.push(Diagnostic::error("no", span));
        assert!(line(&failed, None).is_none());
        let mut reported = session(path, "a\né\nb");
        reported.generator_reports = reported.diagnostics.clone();
        assert!(line(&reported, None).is_none());
        // Nothing said is nothing to say.
        assert_eq!(line(&Session::new(), None).as_deref(), Some(NOTHING));
        assert!(read(NOTHING).unwrap().1.is_empty());
    }
}
