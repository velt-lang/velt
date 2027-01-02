//! The imports and exports that are only of types: they go, as TypeScript takes them out.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, ItemKind};
use velt_syntax::scope;

use crate::cuts::{is_statements, Cuts, What};
use crate::{scan, Imported};

pub(crate) fn imports<'a>(module: &'a ast::Module, cuts: &mut Cuts<'a>) {
    let used = used(module, cuts);
    let types = only_types(module);
    let src = cuts.src();
    for item in &module.items {
        let ItemKind::Import(i) = &item.kind else {
            continue;
        };
        // The parser makes `export default x` one too.
        let text = &src[item.span.lo as usize..item.span.hi as usize];
        if !text.starts_with("import") && !text.starts_with("export") {
            continue;
        }
        if i.from_span.lo < i.from_span.hi {
            cuts.put(i.from_span.lo, i.from_span.hi, What::Specifier(&i.from));
        }
        if i.type_only {
            cuts.cut_whole(item.span);
            continue;
        }
        let keeps = |n: &ast::ImportName| {
            !n.type_only
                && match (item.exported, i.from.is_empty()) {
                    (false, _) => used.contains(&n.alias.as_ref().unwrap_or(&n.name).span.lo),
                    (true, true) => !types.contains(n.name.name.as_str()),
                    (true, false) => true,
                }
        };
        let space = i.namespace.as_ref().filter(|_| !item.exported);
        let keeps_space = space.is_some_and(|n| used.contains(&n.span.lo));
        let some = !i.names.is_empty() || space.is_some();
        let kept = i.names.iter().any(keeps) || keeps_space;
        if some && !kept && !(item.exported && i.namespace.is_some()) {
            cuts.cut_whole(item.span);
            continue;
        }
        if !i.from.is_empty() {
            let names = i.names.iter().filter(|n| keeps(n));
            cuts.imports.push(Imported {
                from: i.from.clone(),
                span: i.from_span,
                names: names.map(|n| (n.name.name.clone(), n.name.span)).collect(),
            });
        }
        let mut at = item.span.lo + "import".len() as u32;
        for n in &i.names {
            let hi = n.alias.as_ref().unwrap_or(&n.name).span.hi;
            if !keeps(n) {
                let lo = if n.type_only {
                    type_word(src, at, n.name.span.lo)
                } else {
                    n.name.span.lo
                };
                cuts.cut(lo, scan::next(src, hi, ",").unwrap_or(hi));
            }
            at = hi;
        }
        if let (Some(n), false) = (space, keeps_space) {
            // `import a, * as b`: `a` stays, or all had gone.
            cuts.cut(scan::skip(src, at), n.span.hi);
        }
    }
}

/// Where the `type` before the name at `name` starts.
fn type_word(src: &str, mut at: u32, name: u32) -> u32 {
    loop {
        at = scan::skip(src, at);
        match scan::word(src, at) {
            _ if at >= name => return name,
            Some((lo, "type")) => return lo,
            Some((_, word)) => at += word.len() as u32,
            None => at += 1,
        }
    }
}

/// Where the names are declared that something uses as a value.
fn used(module: &ast::Module, cuts: &Cuts) -> FxHashSet<u32> {
    // What stands in a type is none, `typeof x` too.
    let mut gone: Vec<(u32, u32)> = vec![];
    for e in &cuts.edits {
        if matches!(e.what, What::Blank | What::First(_) | What::Last(_)) {
            gone.push((e.lo, e.hi));
        }
    }
    gone.sort_unstable();
    let mut end = 0;
    for g in &mut gone {
        end = end.max(g.1);
        g.1 = end;
    }
    let stays = |s: Span| {
        let i = gone.partition_point(|g| g.0 <= s.lo);
        i == 0 || gone[i - 1].1 <= s.lo
    };
    let (uses, _) = scope::uses(module);
    let mut used: FxHashSet<u32> = uses
        .into_iter()
        .filter(|(at, _)| stays(at.span))
        .filter_map(|(_, declared)| Some(declared?.span.lo))
        .collect();
    // `export { a }` and `export default a` use an import.
    let mut exported = FxHashSet::default();
    for item in &module.items {
        if let ItemKind::Import(i) = &item.kind {
            if item.exported && i.from.is_empty() && !i.type_only {
                let values = i.names.iter().filter(|n| !n.type_only);
                exported.extend(values.map(|n| n.name.name.as_str()));
            }
        }
    }
    for item in &module.items {
        if let ItemKind::Import(i) = &item.kind {
            let names = i.names.iter().map(|n| n.alias.as_ref().unwrap_or(&n.name));
            let all = names.chain(&i.namespace);
            used.extend(
                all.filter(|n| exported.contains(n.name.as_str()))
                    .map(|n| n.span.lo),
            );
        }
    }
    used
}

/// The names the module declares as a type and not as a value.
fn only_types(module: &ast::Module) -> FxHashSet<&str> {
    let (mut types, mut values) = (FxHashSet::default(), FxHashSet::default());
    for item in &module.items {
        match &item.kind {
            ItemKind::TypeAlias(t) => types.insert(t.name.name.as_str()),
            ItemKind::Interface(t) => types.insert(t.name.name.as_str()),
            ItemKind::Namespace(t) => types.insert(t.name.name.as_str()),
            ItemKind::Function(f) => values.insert(f.sig.name.name.as_str()),
            ItemKind::Class(t) => values.insert(t.name.name.as_str()),
            ItemKind::Enum(e) => values.insert(e.name.name.as_str()),
            ItemKind::Import(i) if !item.exported => {
                for n in &i.names {
                    let name = n.alias.as_ref().unwrap_or(&n.name).name.as_str();
                    if i.type_only || n.type_only {
                        types.insert(name);
                    }
                }
                false
            }
            _ => false,
        };
    }
    // A `const` of the same name (`type A = …; const A = …`), in the statements or an item.
    types.retain(|t| !values.contains(t) && !declares_var(module, t));
    types
}

fn declares_var(module: &ast::Module, name: &str) -> bool {
    let is =
        |v: &ast::VarDecl| matches!(&v.pattern.kind, ast::PatternKind::Ident(i) if i.name == name);
    module.items.iter().any(|item| match &item.kind {
        ItemKind::Var(v) => is(v),
        ItemKind::Function(f) if is_statements(&f.sig, &f.body) => {
            let mut stmts = f.body.stmts.iter();
            stmts.any(|s| matches!(&s.kind, ast::StmtKind::Var(v) if is(v)))
        }
        _ => false,
    })
}
