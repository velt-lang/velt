//! What the types that stand for no function and no generator ask of a program: whether an operation on
//! a view throws, or a text, or an instance of a generated function (`Source`'s variants).

use velt_sema::hir::{TyId, TyKind};

use super::record_views::{self, Asked};
use super::solve::{Node, Solver};
use super::{generated, texts};

impl Solver<'_, '_> {
    /// Finds what makes the answer of `t` yes, where it is such a type.
    pub(super) fn question(&mut self, t: TyId) -> bool {
        match *self.types.kind(t) {
            TyKind::Array(_) => {
                if self.array_view_throws(t) && self.viewed.may(self.p, self.types, t) {
                    self.edge(Node::Getter, Node::Value(t));
                }
                return true;
            }
            TyKind::Ptr(x) => {
                if texts::refused(self.p, self.types, x) {
                    self.yes(Node::Value(t));
                }
                if texts::by_object(self.p, self.types, x) {
                    self.edge(Node::Text, Node::Value(t));
                }
                if self.traps && texts::by_view(self.p, self.types, x, &self.viewed) {
                    self.edge(Node::Getter, Node::Value(t));
                }
                return true;
            }
            _ => {}
        }
        match record_views::asked(self.p, self.types, t) {
            Some(Asked::Read(v)) => {
                if self.records.may_have(self.p, self.types, v) {
                    self.edge(Node::Getter, Node::Value(t));
                }
                return true;
            }
            Some(Asked::Write(v)) => {
                if self.records.may_have(self.p, self.types, v) {
                    self.yes(Node::Value(t));
                }
                return true;
            }
            None => {}
        }
        if let Some((d, targs)) = generated::instance(|d| self.p.def(d), self.types, t) {
            for body in generated::bodies(self.p, self.types, d, targs) {
                self.edge(Node::Fn(body), Node::Value(t));
            }
            return true;
        }
        false
    }
}
