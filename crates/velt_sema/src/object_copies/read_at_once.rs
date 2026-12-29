//! Spreads into an object literal of which only a field is read, where it is written:
//! `{ b: "p", ...part }.b`. No one sees that object, so it is none that could show what a copy left
//! out ([`super::derived`]). What the read itself gives is checked as for any other literal.

use rustc_hash::FxHashSet;

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, ObjectProp};
use velt_syntax::visit::{self, Visit};

use super::derived::SpreadInto;
use crate::ctx::Ctx;

#[derive(Default)]
struct Reads {
    /// The spreads of the literals a member is read of.
    read: FxHashSet<Span>,
    /// Those of the literals a method is called of, which gets the object as `this`.
    called: FxHashSet<Span>,
}

impl<'a> Visit<'a> for Reads {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Member { object, .. } => self.read.extend(spreads_of(object)),
            E::Call { callee, .. } => {
                if let E::Member { object, .. } = &callee.kind {
                    self.called.extend(spreads_of(object));
                }
            }
            _ => {}
        }
    }
}

/// The spreads of `e` when it is an object literal without a method or accessor of its own.
fn spreads_of(mut e: &ast::Expr) -> Vec<Span> {
    while let E::Paren(x) = &e.kind {
        e = x;
    }
    let E::Object(props) = &e.kind else {
        return vec![];
    };
    if props.iter().any(|p| matches!(p, ObjectProp::Method(_))) {
        return vec![];
    }
    let spread = |p: &ObjectProp| match p {
        ObjectProp::Spread(e) => Some(e.span),
        _ => None,
    };
    props.iter().filter_map(spread).collect()
}

/// Marks those of `spreads` whose literal only has a field read (module docs).
pub(super) fn mark(cx: &Ctx, spreads: &mut [SpreadInto]) {
    let mut reads = Reads::default();
    let files: FxHashSet<_> = spreads.iter().map(|s| s.at.file).collect();
    for m in cx.modules.iter().filter(|m| files.contains(&m.file)) {
        visit::walk_module(&m.ast, &mut reads);
    }
    for s in spreads {
        s.read_at_once = reads.read.contains(&s.at) && !reads.called.contains(&s.at);
    }
}
