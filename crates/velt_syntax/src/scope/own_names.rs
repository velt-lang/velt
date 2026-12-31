//! The names a function uses of its surroundings, its own among them: what a function expression that calls
//! itself, and a nested function, take from what is around them.

use std::collections::HashSet;

use super::{Use, Walker};
use crate::ast::*;

/// Where the function expression `name` first names itself: with no nearer declaration of the name.
pub(crate) fn own_name_in<'a>(
    name: &str,
    params: &'a [ArrowParam],
    ret: Option<&'a TypeExpr>,
    body: &'a ArrowBody,
) -> Option<&'a Ident> {
    let mut w = Walker::<true>::new(&|_| true);
    w.arrow(params, ret, body);
    first(&w.uses, name)
}

/// Where the function expression `f` first names itself, as [`own_name_in`] finds it.
pub fn own_name_of(f: &FnDecl) -> Option<&Ident> {
    if f.sig.name.name.is_empty() {
        return None;
    }
    first(&uses_of(f), &f.sig.name.name)
}

/// Where the function expression `f` writes to its own name, in source order.
pub(crate) fn own_name_assigned(f: &FnDecl) -> Vec<&Ident> {
    let mut w = Walker::<true>::new(&|_| true);
    w.function(f, None);
    let own = |id: &&Ident| {
        let is_it = |(used, bound): &Use| bound.is_none() && used.span == id.span;
        id.name == f.sig.name.name && w.uses.iter().any(is_it)
    };
    let mut found: Vec<&Ident> = w.assigned.iter().copied().filter(own).collect();
    found.sort_by_key(|id| id.span.lo);
    found.dedup_by_key(|id| id.span);
    found
}

impl<'a, const ALL: bool> Walker<'a, '_, ALL> {
    /// The names that `target` of an assignment, a pattern perhaps, writes to.
    pub(super) fn assigns(&mut self, target: &'a Expr) {
        use ExprKind as E;
        if !ALL {
            return;
        }
        match &target.kind {
            E::Ident(id) => self.assigned.push(id),
            E::Paren(x) | E::NonNull(x) | E::Spread(x) | E::Cast { expr: x, .. } => self.assigns(x),
            // (`x = 1` in a pattern: `x` with a default.)
            E::Assign { target, .. } => self.assigns(target),
            E::Array(xs) => xs.iter().for_each(|x| self.assigns(x)),
            E::Object(props) => {
                for p in props {
                    match p {
                        ObjectProp::Shorthand(id) => self.assigned.push(id),
                        ObjectProp::KeyValue(_, x) | ObjectProp::Spread(x) => self.assigns(x),
                        ObjectProp::Method(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
}

/// The names function `f` uses of what is around it, its own name among them.
pub fn names_used_by(f: &FnDecl) -> HashSet<&str> {
    let uses = uses_of(f).into_iter();
    uses.filter(|(_, bound)| bound.is_none())
        .map(|(id, _)| used_name(id))
        .collect()
}

/// Does expression `e` use the `name` around it?
pub fn expr_uses(e: &Expr, name: &str) -> bool {
    let mut w = Walker::<true>::new(&|_| true);
    w.expr(e);
    first(&w.uses, name).is_some()
}

fn uses_of(f: &FnDecl) -> Vec<Use<'_>> {
    let mut w = Walker::<true>::new(&|_| true);
    w.function(f, None);
    w.uses
}

/// The first of `uses` that is of `name` and that nothing walked declares.
fn first<'a>(uses: &[Use<'a>], name: &str) -> Option<&'a Ident> {
    let free = uses
        .iter()
        .filter(|(id, bound)| bound.is_none() && used_name(id) == name);
    free.map(|(id, _)| *id).min_by_key(|id| id.span.lo)
}

/// The variable that `id` uses: `k` of the computed keys `[k]` and `[k.a]`, too.
fn used_name(id: &Ident) -> &str {
    let key = crate::computed_key_name(id).and_then(|k| k.split('.').next());
    key.unwrap_or(&id.name)
}
