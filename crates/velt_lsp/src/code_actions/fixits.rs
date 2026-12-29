//! Fixes recognized by a diagnostic's message and notes alone: `mut` removal.

use velt_common::{Diagnostic, Span};

use crate::analysis::Analysis;

/// Message of the parser's `mut` diagnostic.
const MUT_MESSAGE: &str = "`mut` is not needed: mutation is inferred";

/// `(title, edits)` of the fix for `d` (primary label `span`), if it is one of these.
pub fn for_diagnostic(
    analysis: &Analysis,
    d: &Diagnostic,
    span: Span,
) -> Option<(String, Vec<(Span, String)>)> {
    if d.message == MUT_MESSAGE {
        return Some((
            "Remove `mut`".into(),
            vec![(remove_mut(analysis, span), String::new())],
        ));
    }
    None
}

/// `mut` plus the whitespace after it.
fn remove_mut(analysis: &Analysis, span: Span) -> Span {
    let rest = &analysis.text()[span.hi as usize..];
    let ws = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    Span::new(span.file, span.lo, span.hi + ws as u32)
}
