//! Lays out a [`Doc`] within a line width: a port of prettier's `printDocToString` / `fits`
//! (command stack, flat/break modes, re-measuring after hard lines, conditional groups, fills,
//! line suffixes). Trailing spaces are trimmed at every newline.

use super::{Doc, LineKind, Node};

/// Spaces per indentation level.
const INDENT_WIDTH: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Flat,
    Break,
}

#[derive(Clone, Copy)]
struct Cmd<'d> {
    indent: usize,
    mode: Mode,
    doc: &'d Doc,
    /// For a [`Node::Fill`]: the index of the part to print next.
    fill_at: usize,
}

impl<'d> Cmd<'d> {
    fn with(self, mode: Mode, doc: &'d Doc) -> Cmd<'d> {
        Cmd {
            indent: self.indent,
            mode,
            doc,
            fill_at: 0,
        }
    }
}

/// Renders `doc` so that lines stay within `width` columns where the layout allows it.
pub(crate) fn render(doc: &Doc, width: usize) -> String {
    let mut r = Renderer {
        width: width as isize,
        out: String::new(),
        pos: 0,
        cmds: vec![Cmd {
            indent: 0,
            mode: Mode::Break,
            doc,
            fill_at: 0,
        }],
        suffixes: vec![],
        remeasure: false,
    };
    r.run();
    trim_end_spaces(&mut r.out);
    r.out
}

struct Renderer<'d> {
    width: isize,
    out: String,
    /// Current column.
    pos: isize,
    cmds: Vec<Cmd<'d>>,
    /// Pending line-suffix content, flushed before the next newline.
    suffixes: Vec<Cmd<'d>>,
    /// Set after a hard line printed in flat mode: the following groups must be measured again.
    remeasure: bool,
}

impl<'d> Renderer<'d> {
    fn run(&mut self) {
        while let Some(cmd) = self.cmds.pop() {
            self.step(cmd);
            if self.cmds.is_empty() && !self.suffixes.is_empty() {
                let pending: Vec<_> = self.suffixes.drain(..).rev().collect();
                self.cmds.extend(pending);
            }
        }
    }

    fn step(&mut self, cmd: Cmd<'d>) {
        match cmd.doc.node() {
            Node::Nil
            | Node::BreakParent
            | Node::KeepStart
            | Node::KeepEnd
            | Node::KeepNext
            | Node::OwnLine => {}
            Node::FreshLine => {
                let line = self.out.rsplit('\n').next().unwrap_or("");
                if !line.trim_start().is_empty() || !self.suffixes.is_empty() {
                    self.line(cmd, LineKind::Hard);
                }
            }
            Node::Text(s) => self.text(s),
            Node::Concat(parts) => self
                .cmds
                .extend(parts.iter().rev().map(|p| cmd.with(cmd.mode, p))),
            Node::Indent(d) => self.cmds.push(Cmd {
                indent: cmd.indent + INDENT_WIDTH,
                mode: cmd.mode,
                doc: d,
                fill_at: 0,
            }),
            Node::Group { contents, broken } => self.group(cmd, contents, *broken),
            Node::Conditional(states) => self.conditional(cmd, states),
            Node::Fill(parts) => self.fill(cmd, parts),
            Node::Line(kind) => self.line(cmd, *kind),
            Node::IfBreak { broken, flat } => {
                let d = if cmd.mode == Mode::Break {
                    broken
                } else {
                    flat
                };
                self.cmds.push(cmd.with(cmd.mode, d));
            }
            Node::LineSuffix(d) => self.suffixes.push(cmd.with(cmd.mode, d)),
        }
    }

    fn text(&mut self, s: &str) {
        self.out.push_str(s);
        self.pos = match s.rfind('\n') {
            Some(nl) => text_width(&s[nl + 1..]),
            None => self.pos + text_width(s),
        };
    }

    fn group(&mut self, cmd: Cmd<'d>, contents: &'d Doc, broken: bool) {
        if cmd.mode == Mode::Flat && !self.remeasure {
            let mode = if broken { Mode::Break } else { Mode::Flat };
            self.cmds.push(cmd.with(mode, contents));
            return;
        }
        self.remeasure = false;
        let next = cmd.with(Mode::Flat, contents);
        if !broken && fits(next, &self.cmds, self.width - self.pos) {
            self.cmds.push(next);
        } else {
            self.cmds.push(cmd.with(Mode::Break, contents));
        }
    }

    fn conditional(&mut self, cmd: Cmd<'d>, states: &'d [Doc]) {
        let Some(first) = states.first() else {
            return;
        };
        if cmd.mode == Mode::Flat && !self.remeasure {
            self.cmds.push(cmd.with(Mode::Flat, first));
            return;
        }
        self.remeasure = false;
        let rem = self.width - self.pos;
        for state in states {
            let attempt = cmd.with(Mode::Flat, state);
            if fits(attempt, &self.cmds, rem) {
                self.cmds.push(attempt);
                return;
            }
        }
        let last = states.last().unwrap_or(first);
        self.cmds.push(cmd.with(Mode::Break, last));
    }

    /// One content of a fill and the separator after it (prettier's algorithm): the content
    /// breaks if it does not fit by itself; the separator breaks if the next content does not
    /// fit after it on the same line. The rest of the fill is pushed as a continuation.
    fn fill(&mut self, cmd: Cmd<'d>, parts: &'d [Doc]) {
        let at = cmd.fill_at;
        if cmd.mode == Mode::Flat && !self.remeasure {
            let rest = parts.get(at..).unwrap_or_default();
            self.cmds
                .extend(rest.iter().rev().map(|p| cmd.with(Mode::Flat, p)));
            return;
        }
        let Some(content) = parts.get(at) else {
            return;
        };
        let rem = self.width - self.pos;
        let content_fits = fits_flat(&[content], rem);
        let content_mode = if content_fits {
            Mode::Flat
        } else {
            Mode::Break
        };
        let Some(separator) = parts.get(at + 1) else {
            self.cmds.push(cmd.with(content_mode, content));
            return;
        };
        let separator_flat = match parts.get(at + 2) {
            Some(_) => {
                self.cmds.push(Cmd {
                    fill_at: at + 2,
                    ..cmd
                });
                fits_flat(&[content, separator, &parts[at + 2]], rem)
            }
            None => content_fits,
        };
        let separator_mode = if separator_flat {
            Mode::Flat
        } else {
            Mode::Break
        };
        self.cmds.push(cmd.with(separator_mode, separator));
        self.cmds.push(cmd.with(content_mode, content));
    }

    fn line(&mut self, cmd: Cmd<'d>, kind: LineKind) {
        if cmd.mode == Mode::Flat {
            match kind {
                LineKind::Space => {
                    self.out.push(' ');
                    self.pos += 1;
                    return;
                }
                LineKind::Soft => return,
                LineKind::Hard => self.remeasure = true,
            }
        }
        if !self.suffixes.is_empty() {
            self.cmds.push(cmd);
            let pending: Vec<_> = self.suffixes.drain(..).rev().collect();
            self.cmds.extend(pending);
            return;
        }
        trim_end_spaces(&mut self.out);
        self.out.push('\n');
        self.out.extend(std::iter::repeat_n(' ', cmd.indent));
        self.pos = cmd.indent as isize;
    }
}

/// Does `next` fit in `width` columns, up to the first line break (continuing into the `rest` of
/// the command stack, in their own modes, when `next` ends first)?
fn fits(next: Cmd<'_>, rest: &[Cmd<'_>], width: isize) -> bool {
    fits_stack(vec![(next.mode, next.doc)], rest, width, false)
}

/// Do `docs`, laid out flat one after the other, fit in `width` columns? A content with a
/// forced break never does (prettier's `mustBeFlat`), so a fill puts it on its own line.
fn fits_flat(docs: &[&Doc], width: isize) -> bool {
    let stack = docs.iter().rev().map(|d| (Mode::Flat, *d)).collect();
    fits_stack(stack, &[], width, true)
}

fn fits_stack<'d>(
    mut stack: Vec<(Mode, &'d Doc)>,
    rest: &[Cmd<'d>],
    mut width: isize,
    must_be_flat: bool,
) -> bool {
    let mut rest_idx = rest.len();
    while width >= 0 {
        let Some((mode, doc)) = stack.pop() else {
            if rest_idx == 0 {
                return true;
            }
            rest_idx -= 1;
            stack.push((rest[rest_idx].mode, rest[rest_idx].doc));
            continue;
        };
        match doc.node() {
            Node::Nil
            | Node::BreakParent
            | Node::LineSuffix(_)
            | Node::KeepStart
            | Node::KeepEnd
            | Node::KeepNext
            | Node::OwnLine => {}
            Node::FreshLine => return true,
            Node::Text(s) => match s.find('\n') {
                Some(nl) => return width - text_width(&s[..nl]) >= 0,
                None => width -= text_width(s),
            },
            Node::Concat(parts) => stack.extend(parts.iter().rev().map(|p| (mode, p))),
            Node::Indent(d) => stack.push((mode, d)),
            Node::Group { contents, broken } => {
                if must_be_flat && *broken {
                    return false;
                }
                let mode = if *broken { Mode::Break } else { mode };
                stack.push((mode, contents));
            }
            Node::Fill(parts) => stack.extend(parts.iter().rev().map(|p| (mode, p))),
            Node::Conditional(states) => {
                let state = if mode == Mode::Break {
                    states.last()
                } else {
                    states.first()
                };
                if let Some(d) = state {
                    stack.push((mode, d));
                }
            }
            Node::Line(kind) => {
                if mode == Mode::Break || *kind == LineKind::Hard {
                    return true;
                }
                if *kind == LineKind::Space {
                    width -= 1;
                }
            }
            Node::IfBreak { broken, flat } => {
                stack.push((mode, if mode == Mode::Break { broken } else { flat }));
            }
        }
    }
    false
}

fn text_width(s: &str) -> isize {
    s.chars().count() as isize
}

fn trim_end_spaces(out: &mut String) {
    let trimmed = out.trim_end_matches([' ', '\t']).len();
    out.truncate(trimmed);
}
