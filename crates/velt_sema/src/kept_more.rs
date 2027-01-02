//! The functions, constants and types a save adds to the program, for a reload from the check kept without them
//! (docs/internals/design/dev-warm-front-end.md "A definition more"). Kept code finds a module's items by where they
//! stand among them, so the new ones come last there, wherever they are written. Their definitions are made as the
//! bodies' check would find them (`collect::collect_more`), after all others.

use std::sync::Arc;

use velt_syntax::ast::{ExprKind, Item, ItemKind, PatternKind};

use crate::collect::{collect_more, declare_more, Declared};
use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::kept_reload::hash_of;
use crate::SourceModule;

/// Stands before the name of a definition that is new among those a reload is given: a function's own, `const X`,
/// or `type T` for an interface too.
pub const MORE: &str = "+";

/// The new definitions.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct More {
    /// The module and the name of each.
    names: Vec<(usize, String)>,
    /// What they say outside their bodies, once they are declared: two saves with the same have the same definitions,
    /// but for the code in them.
    says: u64,
}

impl More {
    /// Those of `edited`, and the others.
    pub(crate) fn of(
        cx: &Ctx,
        edited: &[(String, String)],
    ) -> Result<(More, Vec<(String, String)>), String> {
        let (mut more, mut rest) = (More::default(), vec![]);
        for (module, name) in edited {
            match name.strip_prefix(MORE) {
                Some(name) => {
                    let m = cx.modules.iter().position(|m| m.path == *module);
                    let m = m.ok_or_else(|| format!("no module `{module}`"))?;
                    more.names.push((m, name.to_string()));
                }
                None => rest.push((module.clone(), name.clone())),
            }
        }
        Ok((more, rest))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The modules that have one.
    pub(crate) fn modules(&self) -> impl Iterator<Item = usize> + '_ {
        self.names.iter().map(|(m, _)| *m)
    }

    /// Is `item` of module `m` one of them?
    fn has(&self, m: usize, item: &Item) -> bool {
        let name = named(&item.kind);
        name.is_some_and(|(kind, name)| {
            (self.names.iter()).any(|(of, n)| *of == m && n.strip_prefix(kind) == Some(name))
        })
    }

    /// Will what the new ones add be refused after the check? In a program that views objects as other types, that is
    /// the views of a new type, and of those a call makes (`component<Props>(…)`): the program's facts tell of its
    /// views as one. So such a save goes to the cold check at once.
    fn adds_views(&self, cx: &Ctx) -> bool {
        let may = |item: &Item| match &item.kind {
            ItemKind::Interface(_) | ItemKind::TypeAlias(_) => true,
            ItemKind::Var(v) => {
                (v.init.as_ref()).is_some_and(|e| matches!(e.kind, ExprKind::Call { .. }))
            }
            _ => false,
        };
        cx.object_impls.views.asked()
            && self.modules().any(|m| {
                let items = cx.modules[m].ast.items.iter();
                items.filter(|i| self.has(m, i)).any(may)
            })
    }

    /// Puts them after the other items of their modules.
    pub(crate) fn put_last(&self, modules: &mut [(usize, SourceModule)]) {
        for (m, module) in modules {
            let new = |item: &Item| self.has(*m, item);
            if module.ast.items.iter().any(new) {
                // (A stable order: only that of new and old.)
                Arc::make_mut(&mut module.ast).items.sort_by_key(new);
            }
        }
    }

    fn outside_bodies(&self, cx: &Ctx) -> u64 {
        let mut all = vec![];
        let mut modules: Vec<usize> = self.modules().collect();
        modules.dedup();
        for m in modules {
            for item in cx.modules[m].ast.items.iter().filter(|i| self.has(m, i)) {
                let says = match &item.kind {
                    ItemKind::Function(f) => hash_of(&(&f.sig, &f.overloads)),
                    ItemKind::Var(v) => hash_of(&(&v.pattern, &v.ty)),
                    kind => hash_of(kind),
                };
                all.push((says, item.exported));
            }
        }
        hash_of(&all)
    }

    /// Declares them in the edited modules, which `cx` has by now; `old`: what these were.
    pub(crate) fn declare(
        &mut self,
        cx: &mut Ctx,
        old: &[(usize, &SourceModule)],
    ) -> Result<Option<Declared>, String> {
        if self.is_empty() {
            return Ok(None);
        }
        if self.adds_views(cx) {
            return Err("a new type or constant may add views of objects".into());
        }
        self.says = self.outside_bodies(cx);
        let grown = old
            .iter()
            .filter(|(m, _)| self.modules().any(|of| of == *m));
        let had: Vec<_> = grown.map(|(m, was)| (*m, was.ast.items.len())).collect();
        declare_more(cx, &had).map(Some)
    }
}

/// Makes the definitions of those [`More::declare`]d, and gives those with code of their own.
pub(crate) fn collect(cx: &mut Ctx, more: Option<Declared>) -> Result<Vec<DefId>, String> {
    let Some(more) = more else {
        return Ok(vec![]);
    };
    let mut made = collect_more(cx, more)?;
    made.retain(|&d| cx.try_fn(d).is_some() || cx.global(d).is_some());
    Ok(made)
}

/// What a reload calls a definition that may be new: what stands before its name, and the name.
pub(crate) fn named(item: &ItemKind) -> Option<(&'static str, &str)> {
    match item {
        ItemKind::Function(f) => Some(("", &f.sig.name.name)),
        ItemKind::Interface(i) => Some(("type ", &i.name.name)),
        ItemKind::TypeAlias(t) => Some(("type ", &t.name.name)),
        ItemKind::Var(v) => match &v.pattern.kind {
            PatternKind::Ident(id) => Some(("const ", &id.name)),
            _ => None,
        },
        _ => None,
    }
}
