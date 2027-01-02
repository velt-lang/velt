//! Which variables of a type like `OneOrMore<string | null>` a body needs in the written-out form
//! (`expr/hidden_nothings.rs`): converting one costs a call something, and most bodies do with the
//! value as it was given.
//!
//! A body is checked without them first, and again with every one written out where that reports an
//! error ([`decide`]). A test may also go wrong without one: `typeof f === "string"` finds no member
//! that is a string in `string | null`. So a parameter, or a name of a loop's pattern, is written out
//! at once by the source: when it is used otherwise than tested for `null`, for being true or by
//! `Array.isArray`, given on, returned, or read with a check of its own (`f.length`), or than in one
//! `typeof` alone. And the whole body is when it leaves such a type as it is and asks for more than
//! whether a `typeof` is one of a value's: `typeof load() === "object"` is wrong without an error.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp, ExprKind as E, UnaryOp};
use velt_syntax::visit::{self, Visit};

use super::FnCx;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

/// How a body uses its names.
#[derive(Default)]
pub(crate) struct FlatUses<'a> {
    names: FxHashMap<&'a str, Uses>,
    /// It takes something apart into names there are already (`[f] = …`).
    taken_apart: bool,
}

#[derive(Clone, Copy, Default)]
struct Uses {
    all: u32,
    /// Those that are right, or an error, whatever the form.
    plain: u32,
    typeofs: u32,
}

impl<'a> FlatUses<'a> {
    /// Does the body need the written-out form of `name`?
    pub(crate) fn needs(&self, name: &str) -> bool {
        let Some(u) = self.names.get(name) else {
            return false;
        };
        self.taken_apart || !(u.plain == u.all || (u.typeofs == 1 && u.all == 1))
    }

    /// The uses in a function's parameters' defaults and its body.
    pub(crate) fn of_fn(
        &mut self,
        defaults: impl Iterator<Item = &'a ast::Expr>,
        body: &'a ast::Block,
    ) -> bool {
        defaults.for_each(|e| visit::walk_expr(e, self));
        visit::walk_block(body, self);
        true
    }

    /// Those of an arrow.
    pub(crate) fn of_arrow(
        &mut self,
        params: &'a [ast::ArrowParam],
        body: &'a ast::ArrowBody,
    ) -> bool {
        let defaults = params.iter().filter_map(|p| p.default.as_deref());
        match body {
            ast::ArrowBody::Block(b) => self.of_fn(defaults, b),
            ast::ArrowBody::Expr(e) => {
                defaults.for_each(|e| visit::walk_expr(e, self));
                self.give(e);
                visit::walk_expr(e, self);
                true
            }
        }
    }

    fn of(&mut self, name: &'a str) -> &mut Uses {
        self.names.entry(name).or_default()
    }

    fn give(&mut self, e: &'a ast::Expr) {
        if let Some(n) = name_of(e) {
            self.of(n).plain += 1;
        }
    }
}

impl<'a> Visit<'a> for FlatUses<'a> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            ast::StmtKind::Return(Some(e)) => self.give(e),
            ast::StmtKind::If { cond, .. } => self.give(cond),
            _ => {}
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(n) => self.of(&n.name).all += 1,
            E::Call { args, .. } | E::New { args, .. } => args.iter().for_each(|a| self.give(a)),
            E::Array(elems) => elems.iter().for_each(|a| self.give(a)),
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    match p {
                        ast::ObjectProp::KeyValue(_, v) => self.give(v),
                        ast::ObjectProp::Shorthand(n) => {
                            let uses = self.of(&n.name);
                            (uses.all, uses.plain) = (uses.all + 1, uses.plain + 1);
                        }
                        _ => {}
                    }
                }
            }
            E::Arrow {
                body: ast::ArrowBody::Expr(x),
                ..
            } => self.give(x),
            E::Binary {
                op: BinaryOp::Eq | BinaryOp::NotEq | BinaryOp::StrictEq | BinaryOp::StrictNotEq,
                lhs,
                rhs,
            } => {
                for (tested, with) in [(lhs, rhs), (rhs, lhs)] {
                    match (&tested.kind, &with.kind) {
                        (
                            E::Unary {
                                op: UnaryOp::TypeOf,
                                expr,
                            },
                            _,
                        ) if primitive_name(with) => {
                            if let Some(n) = name_of(expr) {
                                self.of(n).typeofs += 1;
                            }
                        }
                        (_, E::Lit(ast::Lit::Null | ast::Lit::Undefined)) => self.give(tested),
                        _ => {}
                    }
                }
            }
            E::Binary {
                op: BinaryOp::Nullish | BinaryOp::Or | BinaryOp::And,
                lhs,
                rhs,
            } => {
                self.give(lhs);
                self.give(rhs);
            }
            E::Unary {
                op: UnaryOp::Not,
                expr: x,
            }
            | E::Cond { cond: x, .. } => self.give(x),
            E::Member { object, .. } | E::Index { object, .. } => self.give(object),
            // `this.f = f`.
            E::Assign { target, value, .. }
                if matches!(target.kind, E::Member { .. } | E::Index { .. }) =>
            {
                self.give(value);
            }
            E::Assign { target, .. } if matches!(target.kind, E::Array(_) | E::Object(_)) => {
                self.taken_apart = true;
            }
            _ => {}
        }
    }
}

/// The variable `e` is, in parentheses or not.
fn name_of(e: &ast::Expr) -> Option<&str> {
    match &e.kind {
        E::Ident(n) => Some(&n.name),
        E::Paren(e) => name_of(e),
        _ => None,
    }
}

/// Is `e` one of `"string"`, `"number"` and `"boolean"`?
fn primitive_name(e: &ast::Expr) -> bool {
    matches!(&e.kind, E::Lit(ast::Lit::Str(s)) if matches!(s.as_str(), "string" | "number" | "boolean"))
}

/// The bodies checked again with everything written out.
#[derive(Clone, Default)]
pub(crate) struct Flat {
    all: FxHashSet<DefId>,
    /// Those whose last check left a type as it is, and whether a `typeof` may be wrong of it.
    left: FxHashMap<DefId, bool>,
}

impl Flat {
    /// Forgets the body `def`, which was edited.
    pub(crate) fn forget(&mut self, def: DefId) {
        self.all.remove(&def);
    }
}

/// What the check of one body knows of it.
#[derive(Default)]
pub(crate) struct FlatBody {
    pub all: bool,
    pub left: bool,
    /// It has a `typeof` that may be wrong of a type left as it is.
    typeofs: bool,
}

impl FnCx<'_, '_> {
    /// Starts the check of `def`'s body with what the ones before found.
    pub(super) fn decided_before(&mut self, def: DefId) {
        self.late_returns_of(def);
        self.key_body_of(def);
        self.flat.all = self.cx.flat_bodies.all.contains(&def);
    }

    /// Notes what the check of `def`'s body left as it is.
    pub(super) fn flat_done(&mut self, def: DefId) {
        let body = std::mem::take(&mut self.flat);
        if body.left {
            self.cx.flat_bodies.left.insert(def, body.typeofs);
        }
    }

    /// Notes expression `e` when it is a `typeof` that may be wrong of a type left as it is: not
    /// one compared with a primitive type's name.
    pub(crate) fn note_typeof(&mut self, e: &ast::Expr) {
        let of = |e: &ast::Expr| {
            matches!(
                &e.kind,
                E::Unary {
                    op: UnaryOp::TypeOf,
                    ..
                }
            )
        };
        self.flat.typeofs |= match &e.kind {
            E::Binary { lhs, rhs, .. } => {
                (of(lhs) && !primitive_name(rhs)) || (of(rhs) && !primitive_name(lhs))
            }
            _ => false,
        };
    }

    /// Notes a `typeof` test of a `t`: with a union as a member (`Or<string | number, boolean>`)
    /// it asks for the tag of that member as a whole.
    pub(crate) fn note_typeof_of(&mut self, t: TyId, span: Span) {
        self.flat.typeofs |= self.written_out(t, span).is_some();
    }

    /// [`Self::flat_type`] of what is written for a `t`, in a body that needs it.
    pub(crate) fn flat_expected(&mut self, t: TyId, span: Span) -> Option<TyId> {
        let flat = self.flat_type(t, span)?;
        self.flat.left |= !self.flat.all;
        self.flat.all.then_some(flat)
    }

    /// Is a value of type `t` read in the written-out form? One that may hold a nothing in a member
    /// always is, another where the body needs it.
    pub(crate) fn reads_flat(&mut self, t: TyId, span: Span) -> bool {
        self.hidden_nothing(t).is_some() || self.flat_expected(t, span).is_some()
    }
}

/// Whether `def`'s body is checked again with everything written out: its last check, which
/// reported errors when `failed`, left some type as it is.
pub(crate) fn decide(cx: &mut Ctx, def: DefId, failed: bool) -> bool {
    let left = cx.flat_bodies.left.remove(&def);
    left.is_some_and(|typeofs| failed || typeofs) && cx.flat_bodies.all.insert(def)
}
