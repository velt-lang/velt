//! The functions, constants and types a save adds to the program, for a reload from the check kept without them
//! (docs/internals/design/dev-warm-front-end.md "A definition more"). Kept code finds a module's items by where they
//! stand among them, so the new ones come last there, wherever they are written. Their definitions are made as the
//! bodies' check would find them (`collect::collect_more`), after all others.
//!
//! One the save takes out stays in its place among them, where no code names it: whoever asks for the reload has
//! seen to that. What its check left is undone, as that of an edited body is, and its definition is left empty,
//! as that of a closure an edit takes out (`body/recheck.rs`).

use std::sync::Arc;

use velt_syntax::ast::{Item, ItemKind, PatternKind};

use crate::collect::{collect_more, declare_more, Declared};
use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::kept_reload::{code_at, declares, find_code, hash_of};
use crate::type_meanings::{type_key, type_only_key};
use crate::SourceModule;

/// Stands before the name of a definition that is new among those a reload is given: a function's own, `const X`,
/// or `type T` for an interface too.
pub const MORE: char = '+';

/// Stands before the name of one that is gone.
pub const GONE: char = '-';

/// The new definitions, and those that are gone.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct More {
    /// The module and the name of each new one.
    names: Vec<(usize, String)>,
    /// What the new ones say outside their bodies, once they are declared: two saves with the same have the same
    /// definitions, but for the code in them.
    says: u64,
    /// The module and the name of each that is gone.
    gone: Vec<(usize, String)>,
}

impl More {
    /// Those of `edited`, and the others.
    pub(crate) fn of(
        cx: &Ctx,
        edited: &[(String, String)],
    ) -> Result<(More, Vec<(String, String)>), String> {
        let (mut more, mut rest) = (More::default(), vec![]);
        for (module, name) in edited {
            let found = |name: &str, to: &mut Vec<(usize, String)>| {
                let m = cx.modules.iter().position(|m| m.path == *module);
                let m = m.ok_or_else(|| format!("no module `{module}`"))?;
                to.push((m, name.to_string()));
                Ok::<(), String>(())
            };
            match (name.strip_prefix(MORE), name.strip_prefix(GONE)) {
                (Some(name), _) => found(name, &mut more.names)?,
                (_, Some(name)) => found(name, &mut more.gone)?,
                _ => rest.push((module.clone(), name.clone())),
            }
        }
        Ok((more, rest))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.names.is_empty() && self.gone.is_empty()
    }

    /// The modules that have one.
    pub(crate) fn modules(&self) -> impl Iterator<Item = usize> + '_ {
        self.names.iter().chain(&self.gone).map(|(m, _)| *m)
    }

    /// Is `item` of module `m` one of them?
    fn has(&self, m: usize, item: &Item) -> bool {
        let name = named(&item.kind);
        name.is_some_and(|(kind, name)| {
            (self.names.iter()).any(|(of, n)| *of == m && n.strip_prefix(kind) == Some(name))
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

    /// Puts those that are gone back where they stood among the items of `modules`, new versions of those `cx`
    /// has, and gives the definitions with code of their own. `Err`: one that declares others in its code.
    pub(crate) fn put_back(
        &self,
        cx: &Ctx,
        modules: &mut [(usize, SourceModule)],
    ) -> Result<Vec<DefId>, String> {
        let mut out = vec![];
        for (m, module) in modules {
            let old = cx.modules[*m];
            let gone: Vec<&String> = (self.gone.iter())
                .filter(|(of, _)| of == m)
                .map(|(_, n)| n)
                .collect();
            if gone.is_empty() {
                continue;
            }
            let items = &mut Arc::make_mut(&mut module.ast).items;
            for (i, item) in old.ast.items.iter().enumerate() {
                let Some((kind, name)) = named(&item.kind) else {
                    continue;
                };
                let full = format!("{kind}{name}");
                if !gone.contains(&&full) || i > items.len() {
                    continue;
                }
                items.insert(i, item.clone());
                if kind != "type " {
                    let (def, _, at) = find_code(cx, &old.path, &full)?;
                    let code = code_at(&old.ast, at).ok_or("not found in its module")?;
                    if declares(code) {
                        return Err(format!("`{name}` declares others in its code, and is gone"));
                    }
                    out.push(def);
                }
            }
        }
        Ok(out)
    }

    /// Declares them in the edited modules, which `cx` has by now; `old`: what these were.
    pub(crate) fn declare(
        &mut self,
        cx: &mut Ctx,
        old: &[(usize, &SourceModule)],
    ) -> Result<Option<Declared>, String> {
        for (m, name) in &self.gone {
            let name = name.rsplit(' ').next().unwrap_or(name);
            let scope = &mut cx.scopes[*m];
            for key in [name.to_string(), type_key(name), type_only_key(name)] {
                scope.items.remove(&key);
            }
            scope.type_only.remove(name);
            cx.export_memo.borrow_mut().changed();
        }
        if self.names.is_empty() {
            return Ok(None);
        }
        self.says = self.outside_bodies(cx);
        let grown = old
            .iter()
            .filter(|(m, _)| self.names.iter().any(|(of, _)| of == m));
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
