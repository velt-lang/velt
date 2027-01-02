//! Definitions added after a module's others, collected by a kept check's reload (`crate::kept_more`,
//! docs/internals/design/dev-warm-front-end.md "A definition more").

use velt_syntax::ast::ItemKind;

use crate::ctx::Ctx;
use crate::hir::DefId;

use super::{collect_items, declare, jsx_written, nested, sigs, Added, ItemDefs};

/// Definitions that are declared, and not yet collected.
pub(crate) struct Declared {
    items: ItemDefs,
    at: Added,
    /// How many errors there were before.
    reported: usize,
}

/// Declares the definitions of the modules `had`, of each from its item of that number on, which a reload adds
/// after the bodies' check: from here on their names are found, by imports too. `Err`: one of a name its module has
/// already.
pub(crate) fn declare_more(cx: &mut Ctx, had: &[(usize, usize)]) -> Result<Declared, String> {
    let mut out = Declared {
        items: ItemDefs::new(),
        at: Added {
            unit: None,
            defs: cx.info.len() as u32,
            extensions: cx.extensions.len(),
            aliases: cx.aliases.len(),
            overrides: cx.generic_overrides.len(),
            modules: cx.modules.len(),
        },
        reported: cx.diags.len(),
    };
    for &(m, from) in had {
        let module = cx.modules[m];
        for item in &module.ast.items[from..] {
            if let Some((_, name)) = crate::kept_more::named(&item.kind) {
                // Code checked before found this name elsewhere: it would find the new one now.
                let there = cx.scopes[m].items.contains_key(name)
                    || cx.lookup_item(m, name).is_some()
                    || (cx.lookup_type_item_at(m, name, item.span)).is_some();
                if there {
                    return Err(format!("`{name}` is there already"));
                }
                if item.exported && all_of(cx, m) {
                    return Err(format!(
                        "`{name}` is exported by a module that is imported whole"
                    ));
                }
            }
            declare::declare_item(cx, m, item, &mut out.items);
        }
        nested::declare_nested_from(cx, &mut out.items, m, from);
        jsx_written::declare_from(cx, m, from, &mut out.items);
    }
    cx.export_memo.borrow_mut().changed();
    Ok(out)
}

/// Collects what [`declare_more`] declared. `Err`: something the cold check reports of one.
pub(crate) fn collect_more(cx: &mut Ctx, more: Declared) -> Result<Vec<DefId>, String> {
    let Declared {
        items,
        at,
        reported,
    } = more;
    // (As for std's modules that are added: `collect_added_in`.)
    cx.unflattened_synth_ifaces();
    cx.shapes_done = false;
    collect_items(cx, &items, at);
    sigs::fill_deferred(cx, at.defs);
    cx.added_defs.push((at.defs, cx.info.len() as u32));
    match cx.diags.len() == reported {
        true => Ok(items),
        false => Err("something is reported of a definition more".into()),
    }
}

/// Does a module import or export everything module `m` exports (`import * as ns`, `export *`)?
fn all_of(cx: &Ctx, m: usize) -> bool {
    let path = &cx.modules[m].path;
    (cx.modules.iter()).any(|by| {
        let whole = |spec: &str| {
            (by.ast.items.iter()).any(|it| match &it.kind {
                ItemKind::Import(i) => i.from == *spec && (i.all || i.namespace.is_some()),
                _ => false,
            })
        };
        (by.imports.iter()).any(|(spec, to)| to == path && whole(spec))
    })
}
