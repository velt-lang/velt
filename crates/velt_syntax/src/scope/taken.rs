//! What the declarations nested in a function use of its variables.

use velt_common::Span;

use super::Walker;
use crate::ast::*;

/// A variable of a function that a declaration nested in it (a function, a class) uses.
pub struct Taken<'a> {
    pub name: &'a str,
    /// Where it is used.
    pub at: Span,
    /// The names of the nested declarations between the variable and its use, outermost first.
    pub by: Vec<&'a Ident>,
}

/// The variables (parameters, `const`s, loops' and `catch`es') that declarations nested in a function
/// use from around them, in source order. A nearer declaration of the name is what is used.
pub fn taken_from_around(module: &Module) -> Vec<Taken<'_>> {
    crate::on_parser_thread(|| {
        let mut w = Walker::<false>::new(&|_| true);
        w.around = Some(Around::default());
        w.module(module);
        let mut taken = w.around.map(|a| a.taken).unwrap_or_default();
        taken.sort_by_key(|t| t.at.lo);
        taken
    })
}

/// What [`taken_from_around`] keeps of where the walk is.
#[derive(Default)]
pub(super) struct Around<'a> {
    /// The nested declarations the walk is in, each with how many scopes are around it.
    nested: Vec<(usize, &'a Ident)>,
    /// The names nested declarations have given, which are no variables.
    pub(super) declared: std::cell::RefCell<std::collections::HashSet<*const Ident>>,
    taken: Vec<Taken<'a>>,
}

impl<'a, const ALL: bool> Walker<'a, '_, ALL> {
    /// Notes a use of `name` at `at` in a nested declaration, if it is of a variable around that.
    pub(super) fn note_taken(&mut self, name: &'a str, at: Span) {
        if !(self.around.as_ref()).is_some_and(|a| !a.nested.is_empty()) {
            return;
        }
        let has = |s: &Vec<&'a Ident>| s.iter().any(|b| b.name == name);
        // (The first scope is the module's.)
        let Some(depth) = self.scopes.iter().rposition(has).filter(|d| *d > 0) else {
            return;
        };
        let bound = self.bound(name).map(std::ptr::from_ref);
        let Some(around) = &mut self.around else {
            return;
        };
        if bound.is_some_and(|b| around.declared.get_mut().contains(&b)) {
            return;
        }
        let inside = around.nested.iter().filter(|(outside, _)| depth < *outside);
        let by: Vec<_> = inside.map(|(_, name)| *name).collect();
        if !by.is_empty() {
            around.taken.push(Taken { name, at, by });
        }
    }

    /// A declaration in a block.
    pub(super) fn nested_item(&mut self, item: &'a Item) {
        let name = match &item.kind {
            ItemKind::Function(f) => Some(&f.sig.name),
            ItemKind::Struct(t) | ItemKind::Class(t) => Some(&t.name),
            ItemKind::Enum(e) => Some(&e.name),
            ItemKind::Interface(i) => Some(&i.name),
            _ => None,
        };
        let outside = self.scopes.len();
        if let (Some(around), Some(name)) = (&mut self.around, name) {
            around.nested.push((outside, name));
            self.item(item);
            self.around.as_mut().and_then(|a| a.nested.pop());
        } else {
            self.item(item);
        }
    }
}
