//! The `// SAFETY:` rule (`velt_syntax::unsafe_sites`): unsafe code stands on the line right
//! after its comment, or the program doesn't compile. A layout that breaks a long line can move
//! `unsafe` to a line further down, so [`lost`] compares a formatted file with its source, and
//! the printer then keeps the lines it names together up to their last `unsafe`
//! ([`crate::doc::keep_lines`]).

use velt_common::FileId;
use velt_syntax::ast::Module;
use velt_syntax::unsafe_sites::{find, safety_comment, SiteKind};

/// A source line below a safety comment whose unsafe code must stay on one line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeptLine {
    /// Byte offset of the start of the line.
    pub start: u32,
    /// Byte offset of the last unsafe code on it that the comment covers.
    pub last: u32,
}

/// The lines of `src` (parsed as `module`) with unsafe code that has its safety comment there
/// but not in `out`, the formatted file.
pub(crate) fn lost(module: &Module, src: &str, out: &str) -> Vec<KeptLine> {
    if !src.contains("SAFETY:") && !src.contains("Unsafe:") {
        return vec![];
    }
    let before = sites(module, src);
    if !before.iter().any(|(_, covered)| *covered) {
        return vec![];
    }
    let (formatted, _) = velt_syntax::parse_file_unpacked(FileId(0), out);
    // Formatting keeps the AST, so both have the same unsafe code in the same order.
    let after = sites(&formatted, out);
    let mut lines: Vec<KeptLine> = vec![];
    for (i, &(lo, covered)) in before.iter().enumerate() {
        if covered && !after.get(i).is_some_and(|(_, covered)| *covered) {
            let start = line_start(src, lo);
            if lines.iter().all(|l| l.start != start) {
                lines.push(KeptLine { start, last: lo });
            }
        }
    }
    for line in &mut lines {
        let on_it = before
            .iter()
            .filter(|&&(lo, covered)| covered && line_start(src, lo) == line.start);
        line.last = on_it.map(|&(lo, _)| lo).max().unwrap_or(line.last);
    }
    lines
}

/// Where each piece of unsafe code of `module` is in `src`, and whether it has its comment.
fn sites(module: &Module, src: &str) -> Vec<(u32, bool)> {
    find(module)
        .sites
        .iter()
        .map(|s| {
            let function = matches!(s.kind, SiteKind::Function(_));
            let covered = safety_comment(src, s.span.lo as usize, function);
            (s.span.lo, covered)
        })
        .collect()
}

fn line_start(src: &str, at: u32) -> u32 {
    let before = src.get(..at as usize).unwrap_or("");
    before.rfind('\n').map_or(0, |nl| nl as u32 + 1)
}
