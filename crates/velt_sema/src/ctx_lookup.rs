//! Name lookup at module level and at a source position.

use velt_common::Span;

use crate::ctx::{Ctx, Item};

impl Ctx<'_> {
    /// Name lookup at module level: own items and imports, then the prelude.
    /// A module-level name that is only a type does not hide a prelude value of its name
    /// (`type Map = …` next to `new Map()`, `crate::type_meanings`).
    pub fn lookup_item(&self, module: usize, name: &str) -> Option<Item> {
        if let Some(global) = name.strip_prefix(crate::global_this::GLOBAL_READ) {
            return self.prelude_or_hook(global);
        }
        let own = self.scopes[module].items.get(name).copied();
        let Some(it) = own else {
            return self.prelude_or_hook(name);
        };
        match self.meaning(it) {
            crate::type_meanings::Meaning::Type => self.global_value(name).unwrap_or(own),
            _ => own,
        }
    }

    /// Name lookup at a source position of `module`: the innermost nested item whose block
    /// contains `at`, then module level.
    /// A nested type that is only a type (an interface, a type alias) does not hide a value of
    /// its name further out (`crate::type_meanings`). No item is what a nested declaration names by
    /// a variable of an enclosing function, which is reported (`crate::taken_names`).
    pub fn lookup_item_at(&self, module: usize, name: &str, at: Span) -> Option<Item> {
        if self.is_taken(at) {
            return None;
        }
        let file = self.modules[module].file;
        let mut nested = self
            .nested
            .iter()
            .filter(|n| n.module == module && n.name == name && at.file == file)
            .filter(|n| n.lo <= at.lo && at.hi <= n.hi)
            .peekable();
        if nested.peek().is_none() {
            return self.lookup_item(module, name);
        }
        self.nested_value_item(nested.collect(), module, name)
    }

    /// "`T` is imported with `import type`", once per use (in `module`).
    pub(crate) fn type_only_value(&mut self, module: usize, name: &str, at: Span) {
        let via_export = self.scopes[module].via_export_type.contains(name);
        let msg = match via_export {
            true => format!(
                "`{name}` is exported only as a type by the module it is imported from and cannot \
                 be used as a value"
            ),
            false => {
                format!("`{name}` is imported with `import type` and cannot be used as a value")
            }
        };
        let reported = self
            .all_diags()
            .any(|d| d.message == msg && d.labels.first().is_some_and(|l| l.span == at));
        if !reported {
            let note = match via_export {
                true => "that module exports it with `export type`, or exports again a name it \
                         imports with `import type`"
                    .to_string(),
                false => format!("import it as a value: `import {{ {name} }} from …`"),
            };
            self.error(velt_common::Diagnostic::error(msg, at).with_note(note));
        }
    }
}
