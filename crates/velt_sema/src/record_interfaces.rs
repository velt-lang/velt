//! `interface Events extends EventMap { change: [n: number] }` where `EventMap` is a record of
//! the module (`Record<string, V>`, an object type or interface with an index signature, or an
//! alias of one): in TypeScript an interface with the record's index signature, so it is the
//! object type `EventMap & { change: [n: number] }` spells out, the record viewed with the named
//! members (`crate::intersection_records`). Rewritten before collection, with
//! `crate::interface_merge`. One with methods or call signatures stays an interface, whose
//! `extends` is then an error (#937).

use rustc_hash::FxHashSet;
use velt_syntax::ast::{self, ItemKind, TypeExprKind};

/// Does an interface of `items` extend a record?
pub(crate) fn needed(items: &[ast::Item]) -> bool {
    let extends =
        |i: &ast::Item| matches!(&i.kind, ItemKind::Interface(d) if !d.extends.is_empty());
    if !items.iter().any(extends) {
        return false;
    }
    let records = records(items);
    (items.iter()).any(|i| matches!(&i.kind, ItemKind::Interface(d) if is_view(d, &records)))
}

/// Makes the interfaces of `items` that extend a record the object types they spell out.
pub(crate) fn rewrite(items: &mut [ast::Item]) {
    // An interface may extend one rewritten before (`interface B extends A`).
    loop {
        let records = records(items);
        let mut changed = false;
        for item in items.iter_mut() {
            let ItemKind::Interface(d) = &mut item.kind else {
                continue;
            };
            if is_view(d, &records) {
                item.kind = ItemKind::TypeAlias(as_alias(d, item.span));
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

/// The names of `items`' type aliases without type parameters that are records with `string`
/// keys, `Record` itself unless the module declares one.
fn records(items: &[ast::Item]) -> FxHashSet<String> {
    let mut out = FxHashSet::default();
    let declares = |i: &ast::Item| match &i.kind {
        ItemKind::TypeAlias(a) => a.name.name == "Record",
        ItemKind::Interface(d) => d.name.name == "Record",
        _ => false,
    };
    if !items.iter().any(declares) {
        out.insert("Record".to_string());
    }
    loop {
        let before = out.len();
        for i in items {
            if let ItemKind::TypeAlias(a) = &i.kind {
                if a.generics.is_empty() && is_record(&a.ty, &out) {
                    out.insert(a.name.name.clone());
                }
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// Is `t` a record with `string` keys, `records` being the names of some?
fn is_record(t: &ast::TypeExpr, records: &FxHashSet<String>) -> bool {
    match &t.kind {
        TypeExprKind::IndexSig { .. } => true,
        TypeExprKind::Intersection(ts) => ts.iter().any(|t| is_record(t, records)),
        TypeExprKind::Named { path, args } => match (path.as_slice(), args.as_slice()) {
            ([n], [key, _]) if n.name == "Record" => {
                records.contains("Record") && is_named(key, "string")
            }
            ([n], []) => records.contains(&n.name),
            _ => false,
        },
        _ => false,
    }
}

fn is_named(t: &ast::TypeExpr, name: &str) -> bool {
    matches!(&t.kind, TypeExprKind::Named { path, args }
        if args.is_empty() && matches!(path.as_slice(), [n] if n.name == name))
}

fn is_view(d: &ast::InterfaceDecl, records: &FxHashSet<String>) -> bool {
    d.methods.is_empty()
        && d.call_sigs.is_empty()
        && d.extends.iter().any(|t| is_record(t, records))
}

/// `type E = Base & { fields }` for `interface E extends Base { fields }`.
fn as_alias(d: &mut ast::InterfaceDecl, span: velt_common::Span) -> ast::TypeAlias {
    let fields: Vec<ast::ObjectTypeField> = std::mem::take(&mut d.fields)
        .into_iter()
        .map(|f| ast::ObjectTypeField {
            name: f.name,
            // An object type's optional field has the `| undefined` an interface's leaves out.
            ty: match f.optional {
                true => velt_syntax::or_undefined(f.ty),
                false => f.ty,
            },
            optional: f.optional,
            readonly: f.readonly,
            span: f.span,
            accessors: vec![],
        })
        .collect();
    let mut parts = std::mem::take(&mut d.extends);
    if !fields.is_empty() {
        let kind = TypeExprKind::Object(fields);
        parts.push(ast::TypeExpr { kind, span });
    }
    let ty = match parts.len() {
        1 => parts.remove(0),
        _ => ast::TypeExpr {
            kind: TypeExprKind::Intersection(parts),
            span,
        },
    };
    ast::TypeAlias {
        name: d.name.clone(),
        generics: std::mem::take(&mut d.generics),
        ty,
    }
}
