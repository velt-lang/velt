//! `velt fmt`: an opinionated formatter for Velt source (prettier/rustfmt style).

//!
//! The source is parsed with `velt_syntax`; files with parse errors are refused. The AST is
//! turned into a Wadler/prettier-style document ([`doc`]) by [`print`], which is laid out within
//! [`MAX_WIDTH`] columns. Comments are not in the AST: [`comments`] re-scans them from the source
//! and the printer interleaves them by byte position. Spellings the AST drops (number formats,
//! `===`, function-type parameter names) are recovered from the source by [`source`].
//!
//! Style: 2-space indent, width 100, double quotes (single quotes kept when the text contains
//! `"`), semicolons, trailing commas in broken lists (none after a rest parameter or element),
//! spaces around binary operators and inside object braces, at most one blank line between
//! statements, a blank line between top-level items. Template literals are printed verbatim.
//! Formatting is idempotent and preserves the AST.

mod comments;
mod doc;
mod print;
mod safety;
mod source;

use velt_common::{Diagnostic, Diagnostics, FileId, Span};
use velt_syntax::ast::Module;

use safety::KeptLine;

pub use comments::count as count_comments;

/// Target line width.
pub const MAX_WIDTH: usize = 100;

/// The message of the error [`format_source`] returns for a file with a `this: T` parameter,
/// which the AST does not keep yet.
pub const NO_THIS_PARAMS: &str = "`velt fmt` does not format files with `this` parameters yet";

/// The message of the error [`format_source`] returns when it finds no layout that keeps a
/// piece of unsafe code on the line after its `// SAFETY:` comment.
pub const SAFETY_LINE: &str =
    "`velt fmt` can't keep this unsafe code on the line after its `// SAFETY:` comment";

/// Formats one source file. Returns the parse diagnostics instead if the file does not parse,
/// or a [`NO_THIS_PARAMS`] error if it has a `this: T` parameter (diagnostic spans refer to
/// `FileId(0)`), or a [`SAFETY_LINE`] one. Unsafe code with a safety comment keeps it: the
/// formatted program compiles exactly when `src` does.
pub fn format_source(src: &str) -> Result<String, Diagnostics> {
    // Unpacked: every element of an array literal is printed as written.
    let (module, diags) = velt_syntax::parse_file_unpacked(FileId(0), src);
    if diags.iter().any(|d| d.is_error()) {
        return Err(diags);
    }
    if src.contains("this") {
        if let Some(at) = velt_syntax::first_this_param(src) {
            let d = Diagnostic::error(NO_THIS_PARAMS, Span::new(FileId(0), at.start, at.end))
                .with_note("the formatter would drop it; the file is left as written");
            return Err(vec![d]);
        }
    }
    // The module moves to the printing thread so that its (recursive) drop happens there too.
    let out = on_big_stack(move || print_module(module, src)).map_err(|line| {
        let at = Span::new(FileId(0), line.last, line.last + "unsafe".len() as u32);
        vec![Diagnostic::error(SAFETY_LINE, at)
            .with_note("give the `unsafe` a variable of its own; the file is left as written")]
    })?;
    Ok(if uses_crlf(src) { to_crlf(&out) } else { out })
}

/// How often a file with kept lines is printed again: what such a line pulls up to it is laid out
/// as part of it only once it is there (more unsafe code, a comment).
const KEPT_PASSES: usize = 6;

/// `module`, the parse of `src`, printed; the first line that can't be kept if there is one.
fn print_module(module: Module, src: &str) -> Result<String, KeptLine> {
    let (mut out, kept) = print_once(&module, src)?;
    let Some(first) = kept else {
        return Ok(out);
    };
    for _ in 0..KEPT_PASSES {
        let (module, _) = velt_syntax::parse_file_unpacked(FileId(0), &out);
        let (again, _) = print_once(&module, &out).map_err(|_| first)?;
        if again == out {
            break;
        }
        out = again;
    }
    Ok(out)
}

/// One pass of [`print_module`], with the first of the lines the usual layout would break, which
/// are kept.
fn print_once(module: &Module, src: &str) -> Result<(String, Option<KeptLine>), KeptLine> {
    let comments = comments::scan(src);
    let code = comments::blanked(src, &comments);
    let doc = print::Printer::new(src, &code, comments, vec![]).module(module);
    let out = doc::render(&doc, MAX_WIDTH);
    let lost = safety::lost(module, src, &out);
    let Some(first) = lost.first().copied() else {
        return Ok((out, None));
    };
    let doc = print::Printer::new(src, &code, comments::scan(src), lost).module(module);
    let kept = doc::keep_lines(&doc).map(|doc| doc::render(&doc, MAX_WIDTH));
    match kept {
        Some(out) if safety::lost(module, src, &out).is_empty() => Ok((out, Some(first))),
        _ => Err(first),
    }
}

/// Stack for printing. Printing recurses along the AST, which can be deep (the parser bounds
/// most nesting, but not left-nested operator or postfix chains); like the parser, run on a
/// thread whose stack is reserved, not committed, until used.
const PRINTER_STACK_BYTES: usize = 256 << 20;

fn on_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        let spawned = std::thread::Builder::new()
            .name("velt-fmt".into())
            .stack_size(PRINTER_STACK_BYTES)
            .spawn_scoped(s, f);
        match spawned {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(e) => panic!("ICE: cannot start the formatter thread: {e}"),
        }
    })
}

/// Does the file use Windows line endings (judged by its first line)?
fn uses_crlf(src: &str) -> bool {
    src.find('\n').is_some_and(|nl| src[..nl].ends_with('\r'))
}

/// `\n` → `\r\n`, leaving existing `\r\n` (verbatim template text) alone.
fn to_crlf(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 16);
    let mut prev = '\0';
    for c in s.chars() {
        if c == '\n' && prev != '\r' {
            out.push('\r');
        }
        out.push(c);
        prev = c;
    }
    out
}
