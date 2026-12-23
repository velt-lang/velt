//! Keeps marked stretches of a document on one line, whatever the width: unsafe code must stay
//! on the line after its `// SAFETY:` comment ([`crate::safety`]).
//!
//! A stretch goes from a [`Node::KeepStart`] to the next [`Node::KeepEnd`], in printing order.
//! Every line break in it is removed. So are the breaks after it in the groups it started
//! outside of (`f(a, unsafe { x }, b)`: the list stays on the line), which would otherwise leave
//! half a broken layout; what comes after it still breaks inside its own groups.

use std::collections::HashMap;

use super::{cat, concat, group, group_broken, nil, text, Doc, Inner, LineKind, Node};

/// `doc` with its marked stretches on one line each, or `None` when one of them can't be.
pub(crate) fn keep_lines(doc: &Doc) -> Option<Doc> {
    let mut k = Keeper {
        state: State::default(),
        done: HashMap::new(),
        failed: false,
    };
    let out = k.walk(doc, false);
    (!k.failed && !k.state.active && !k.state.next).then_some(out)
}

#[derive(Clone, Copy, Default)]
struct State {
    /// Inside a stretch.
    active: bool,
    /// The last thing printed is a space: a removed line break adds none.
    spaced: bool,
    /// The line of the last stretch ended (a forced break or a line comment came after it).
    line_over: bool,
    /// An end-of-line comment waits for the end of the line: the next line break stays one, or
    /// the comment would move past what follows.
    comment: bool,
    /// The next line break starts a stretch ([`Node::KeepNext`]).
    next: bool,
}

struct Keeper {
    state: State,
    /// Results for documents entered outside a stretch: the layouts of a conditional share
    /// theirs, and nested conditionals would otherwise be walked again for each.
    done: HashMap<*const Inner, (Doc, State)>,
    failed: bool,
}

impl Keeper {
    /// `flat`: the enclosing group was entered inside a stretch, so its own lines stay flat.
    fn walk(&mut self, doc: &Doc, flat: bool) -> Doc {
        if !self.state.active && !self.state.next && !flat {
            if !doc.0.marked {
                return self.pass(doc);
            }
            let key = std::rc::Rc::as_ptr(&doc.0);
            if let Some((out, state)) = self.done.get(&key) {
                self.state = *state;
                return out.clone();
            }
            let out = self.node(doc, flat);
            self.done.insert(key, (out.clone(), self.state));
            return out;
        }
        self.node(doc, flat)
    }

    fn node(&mut self, doc: &Doc, flat: bool) -> Doc {
        let active = self.state.active;
        match doc.node() {
            Node::Nil => nil(),
            Node::KeepStart => {
                self.start();
                nil()
            }
            Node::KeepNext => {
                self.failed |= active;
                self.state.next = true;
                nil()
            }
            Node::Line(_) if self.state.next => {
                self.start();
                super::hardline()
            }
            Node::KeepEnd => {
                self.state.active = false;
                nil()
            }
            Node::Text(s) => {
                let comment = s.trim_start().starts_with("//");
                // Nothing on the source line of a stretch is a line comment or spans lines.
                self.failed |= active && (comment || s.contains('\n'));
                self.state.line_over |= comment;
                self.state.spaced = s.ends_with(' ');
                doc.clone()
            }
            Node::Concat(parts) => self.concat(parts, flat),
            Node::Indent(d) => {
                let inner = self.walk(d, flat);
                // Nothing of its own is left on a further line: what breaks in it (the unsafe
                // block) is indented from the line it starts on.
                match active && !self.state.active && !self.state.line_over {
                    true => inner,
                    false => super::indent(inner),
                }
            }
            Node::Group { contents, broken } => {
                if !active && !self.state.next && !doc.0.marked {
                    return self.pass(doc);
                }
                let contents = self.walk(contents, active);
                match *broken && !active {
                    true => group_broken(contents),
                    false => group(contents),
                }
            }
            Node::Conditional(states) => self.conditional(doc, states),
            Node::Fill(parts) if active || self.state.next || doc.0.marked => {
                let parts = parts.iter().map(|p| self.walk(p, flat)).collect();
                match active {
                    true => concat(parts),
                    false => super::fill(parts),
                }
            }
            Node::Fill(_) => self.pass(doc),
            Node::Line(LineKind::Hard) if !active => self.line_break(),
            Node::Line(_) if !active && flat && self.state.comment => self.line_break(),
            Node::Line(kind) => match (active || flat, kind) {
                (true, LineKind::Soft) => nil(),
                (true, _) => self.space(),
                (false, _) => {
                    self.state.spaced = false;
                    doc.clone()
                }
            },
            Node::IfBreak { flat: d, .. } if active || flat => self.walk(d, flat),
            Node::IfBreak { .. } => doc.clone(),
            Node::LineSuffix(_) => {
                self.failed |= active;
                self.state.comment = true;
                doc.clone()
            }
            Node::BreakParent if active => nil(),
            Node::BreakParent => doc.clone(),
            Node::OwnLine if active || flat => {
                self.failed |= active;
                self.state.line_over = true;
                self.state.comment = false;
                super::fresh_line()
            }
            Node::OwnLine => nil(),
            // The line of a stretch starts after its comment, so this comes before one.
            Node::FreshLine => {
                self.failed |= active;
                doc.clone()
            }
        }
    }

    fn start(&mut self) {
        self.state = State {
            active: true,
            spaced: true,
            ..State::default()
        };
    }

    fn line_break(&mut self) -> Doc {
        self.state.line_over = true;
        self.state.comment = false;
        super::hardline()
    }

    /// `doc` as it is: after a stretch, or with none in it.
    fn pass(&mut self, doc: &Doc) -> Doc {
        self.state.line_over |= doc.breaks();
        self.state.spaced = false;
        doc.clone()
    }

    fn space(&mut self) -> Doc {
        if self.state.spaced {
            return nil();
        }
        self.state.spaced = true;
        text(" ")
    }

    fn concat(&mut self, parts: &[Doc], flat: bool) -> Doc {
        let entered = self.state.active;
        let mut out = Vec::with_capacity(parts.len());
        for (i, part) in parts.iter().enumerate() {
            // `{ return unsafe { x }; }`: nothing but the brace is left for another line.
            let closes = entered
                && !self.state.active
                && !self.state.line_over
                && !self.state.comment
                && matches!(part.node(), Node::Line(LineKind::Hard))
                && matches!(parts.get(i + 1).map(Doc::node), Some(Node::Text(s)) if s.starts_with('}'));
            out.push(match closes {
                true => self.space(),
                false => self.walk(part, flat),
            });
        }
        concat(out)
    }

    /// Entered inside a stretch, the first layout (the one on one line) is taken; otherwise
    /// each layout keeps its stretches.
    fn conditional(&mut self, doc: &Doc, states: &[Doc]) -> Doc {
        if self.state.active {
            return states.first().map_or_else(nil, |s| self.walk(s, true));
        }
        if !self.state.next && !doc.0.marked {
            return self.pass(doc);
        }
        let before = self.state;
        let mut out = Vec::with_capacity(states.len());
        for s in states {
            self.state = before;
            out.push(self.walk(s, false));
        }
        super::conditional(out)
    }
}

/// `unsafe { value }`, which breaks inside the braces.
pub(crate) fn unsafe_block(value: Doc) -> Doc {
    group(cat![
        "unsafe {",
        super::indent(cat![super::line(), value]),
        super::line(),
        "}"
    ])
}
