//! AST → [`Doc`]: the formatting rules. One file per concern: [`items`] and [`decls`] (top-level
//! declarations), [`stmt`], [`for_loop`], [`expr`], [`binary`], [`call`] (arguments, last-argument hugging),
//! [`chain`] (member chains), [`literals`] (objects, arrays, strings), [`func`] (signatures,
//! parameters, arrows), [`switch`], [`patterns`], [`types`], [`jsx`], [`jsx_children`] and
//! [`jsx_layout`] (JSX elements and their children), [`script`] (top-level statements); [`lists`]
//! places comments inside line-per-entry bodies and delimited lists.
//!
//! Comments are interleaved by byte position: every node flushes the not-yet-printed comments
//! that precede it, and list printers attach the comments that end an entry's line to that entry.

mod binary;
mod call;
mod chain;
mod decls;
mod expr;
mod for_loop;
mod func;
mod items;
mod jsx;
mod jsx_children;
mod jsx_layout;
mod lists;
mod literals;
mod patterns;
mod script;
mod stmt;
mod switch;
#[cfg(test)]
mod thread_cpu;
mod types;

use std::collections::HashSet;

use velt_syntax::ast::Module;

use crate::comments::{Comment, Comments};
use crate::doc::{
    cat, concat, fresh_line, hardline, keep_end, keep_next, keep_start, nil, own_line, text, Doc,
};
use crate::safety::KeptLine;

/// Builds the document for one source file.
pub(crate) struct Printer<'a> {
    src: &'a str,
    /// `src` with spaces in place of its comments, at the same offsets: what the AST doesn't keep
    /// (a parameter's name in a function type, `declare`, `!:`) is looked up here, so a comment in
    /// between, or its words, can't hide or fake it.
    code: &'a str,
    comments: Comments,
    /// Start offsets of the elements that are the body of an arrow passed to a call directly
    /// inside `{…}` (`{xs.map((x) => <li />)}`): their parentheses always break (prettier).
    broken_jsx_bodies: HashSet<u32>,
    /// End offsets of the declarators written with `var` (which the AST reads as `let`): a
    /// further declarator right after one (`var a = 1, b = 2`, printed as its own declaration)
    /// keeps `var`. Keyed by position, so nested declarations printed in between don't matter.
    var_ends: HashSet<u32>,
    /// Name offsets of the `readonly` abstract properties of the class being printed (getters
    /// without a setter, `decls::abstract_property`).
    readonly_properties: HashSet<u32>,
    /// End offsets of the array and object literals that are assignment targets ending in a rest
    /// element (`patterns::note_rest_targets`).
    rest_targets: HashSet<u32>,
    /// Start offset of the element whose comments are printed in parentheses with it
    /// (`jsx::expr_on_same_line`): the expressions that start with it leave them to it.
    commented_element: Option<u32>,
    /// The lines below safety comments that must not break before their last `unsafe`.
    kept_lines: Vec<KeptLine>,
}

impl<'a> Printer<'a> {
    pub(crate) fn new(
        src: &'a str,
        code: &'a str,
        comments: Vec<Comment>,
        kept_lines: Vec<KeptLine>,
    ) -> Self {
        Printer {
            src,
            code,
            comments: Comments::new(comments),
            broken_jsx_bodies: HashSet::new(),
            var_ends: HashSet::new(),
            readonly_properties: HashSet::new(),
            rest_targets: HashSet::new(),
            commented_element: None,
            kept_lines,
        }
    }

    /// The whole file: items separated by blank lines, ending with a newline.
    pub(crate) fn module(&mut self, module: &Module) -> Doc {
        let end = self.src.len() as u32;
        let entries = script::entries(module);
        let body = self.lines(
            &entries,
            end,
            script::Top::range,
            script::blank_before,
            |p, t| match t {
                script::Top::Item(i) => p.item(i),
                script::Top::Stmt(s) => p.stmt(s),
            },
        );
        if body.is_nil() {
            return nil();
        }
        cat![body, hardline()]
    }

    /// Comments printed before a node: each followed by a newline (line comments and comments
    /// that ended their line in the source) or a space.
    fn leading_doc(&self, comments: &[Comment]) -> Doc {
        let start = self.keep_after(comments.last());
        // The rule wants the comment on lines of its own.
        let fresh = match comments.first() {
            Some(c) if !start.is_nil() && self.starts_line(c.lo) => fresh_line(),
            Some(c) if c.needs_newline() && self.starts_line(c.lo) => own_line(),
            _ => nil(),
        };
        let parts: Vec<Doc> = comments
            .iter()
            .map(|c| {
                let after = if c.needs_newline() {
                    hardline()
                } else {
                    text(" ")
                };
                cat![text(c.text.clone()), after]
            })
            .collect();
        cat![fresh, concat(parts), start]
    }

    /// Nothing but whitespace before `at` on its line?
    fn starts_line(&self, at: u32) -> bool {
        let before = self.src.get(..at as usize).unwrap_or("");
        let line = before.rsplit('\n').next().unwrap_or("");
        line.trim_start().is_empty()
    }

    /// The start of a kept line, if `comment`, printed just before, is the end of the safety
    /// comment above one.
    fn keep_after(&self, comment: Option<&Comment>) -> Doc {
        let above = |c: &Comment, l: &KeptLine| {
            let gap = self.src.get(c.hi as usize..l.start as usize);
            gap.is_some_and(|gap| gap.trim().is_empty())
        };
        match comment {
            Some(c) if self.kept_lines.iter().any(|l| above(c, l)) => keep_start(),
            _ => nil(),
        }
    }

    /// [`keep_after`](Self::keep_after) for a comment at the end of a list or block, whose
    /// closing bracket starts the line.
    fn keep_below(&self, comment: Option<&Comment>) -> Doc {
        match self.keep_after(comment).is_nil() {
            true => nil(),
            false => keep_next(),
        }
    }

    /// The end of a kept line, if its last unsafe code is within `lo..hi`, printed next.
    fn keep_until(&self, lo: u32, hi: u32) -> Doc {
        match self.kept_lines.iter().any(|l| (lo..hi).contains(&l.last)) {
            true => keep_end(),
            false => nil(),
        }
    }

    /// Is `at` on a kept line, up to its last unsafe code?
    fn on_kept_line(&self, at: u32) -> bool {
        self.kept_lines
            .iter()
            .any(|l| (l.start..=l.last).contains(&at))
    }

    /// Does the expression at `lo` start a kept line, with the safety comment printed before it?
    fn starts_kept_line(&self, lo: u32) -> bool {
        self.on_kept_line(lo) && self.starts_line(lo)
    }

    /// Flushes the comments before `pos` and prefixes them to `doc`.
    fn with_leading(&mut self, pos: u32, doc: impl FnOnce(&mut Self) -> Doc) -> Doc {
        if self.commented_element == Some(pos) {
            return doc(self);
        }
        let leading = self.comments.take_before(pos);
        let doc = doc(self);
        if leading.is_empty() {
            return doc;
        }
        cat![self.leading_doc(&leading), doc]
    }
}
