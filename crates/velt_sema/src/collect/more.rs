//! Functions added after a module's others, collected by a kept check's reload (crate `kept`,
//! docs/internals/design/dev-warm-front-end.md "A function more").

use velt_syntax::ast::ItemKind;

use crate::ctx::Ctx;
use crate::hir::DefId;

use super::{collect_items, declare, sigs, Added, ItemDefs};

/// Collects the functions of module `m` from its item `from` on, which a reload adds after the bodies' check.
/// `Err`: one of a name the module has already, or one the cold check reports something of.
pub(crate) fn collect_more(cx: &mut Ctx, m: usize, from: usize) -> Result<Vec<DefId>, String> {
    let reported = cx.diags.len();
    let at = Added {
        unit: None,
        defs: cx.info.len() as u32,
        extensions: cx.extensions.len(),
        aliases: cx.aliases.len(),
        overrides: cx.generic_overrides.len(),
        modules: cx.modules.len(),
    };
    let mut items = ItemDefs::new();
    let module = cx.modules[m];
    for item in &module.ast.items[from..] {
        if let ItemKind::Function(f) = &item.kind {
            let name = &f.sig.name.name;
            // Code checked before found this name elsewhere: it would find the function now.
            let there = cx.scopes[m].items.contains_key(name)
                || cx.lookup_item(m, name).is_some()
                || (cx.lookup_type_item_at(m, name, f.sig.name.span)).is_some();
            if there {
                return Err(format!("`{name}` is there already"));
            }
            if item.exported && all_of(cx, m) {
                return Err(format!(
                    "`{name}` is exported by a module that is imported whole"
                ));
            }
        }
        declare::declare_item(cx, m, item, &mut items);
    }
    let made = items.clone();
    cx.export_memo.borrow_mut().changed();
    collect_items(cx, &items, at);
    sigs::fill_deferred(cx, at.defs);
    cx.added_defs.push((at.defs, cx.info.len() as u32));
    match cx.diags.len() == reported {
        true => Ok(made),
        false => Err("something is reported of a function more".into()),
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
