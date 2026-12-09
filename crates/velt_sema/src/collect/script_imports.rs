//! A top-level `const` or `let` of the root file with the name of one of its imports (#2336):
//! `import { v } from "./b"; const v = 2;`. The parser moves the root file's top-level statements
//! into a generated `main` (`velt_syntax` `parser::script`), where such a variable would shadow
//! the import; TypeScript reports TS2440 and Node a `SyntaxError`, as a module constant of
//! another module is refused here ("defined multiple times").

use velt_common::Diagnostic;
use velt_syntax::ast;

use super::exports::bound_name;
use crate::ctx::Ctx;

/// Reports each top-level variable of module `m`'s script statements named like an import.
pub(super) fn script_import_clashes(cx: &mut Ctx, m: usize) {
    if m != cx.root {
        return;
    }
    let modules = cx.modules.clone();
    let module = &modules[m];
    let mut imported: Vec<&ast::Ident> = vec![];
    for item in &module.ast.items {
        let ast::ItemKind::Import(imp) = &item.kind else {
            continue;
        };
        if item.exported || imp.from.is_empty() {
            continue;
        }
        // A type-only import binds no value: a variable may take its name, as in TypeScript.
        if !imp.type_only {
            imported.extend(imp.namespace.iter());
        }
        let values = imp.names.iter().filter(|n| !n.type_only);
        imported.extend(values.map(bound_name));
    }
    if imported.is_empty() {
        return;
    }
    for f in crate::module_scripts::script_fns(module) {
        for s in &f.body.stmts {
            let ast::StmtKind::Var(v) = &s.kind else {
                continue;
            };
            let mut names = vec![];
            pattern_names(&v.pattern, &mut names);
            for n in names {
                let Some(import) = imported.iter().find(|i| i.name == n.name) else {
                    continue;
                };
                let msg = format!(
                    "import declaration conflicts with local declaration of `{}`",
                    n.name
                );
                cx.error(
                    Diagnostic::error(msg, n.span)
                        .with_label(import.span, "imported here")
                        .with_note(
                            "TypeScript reports this too (TS2440), and JavaScript refuses the \
                             module: rename the variable, or import the name under another name \
                             (`import { v as w }`)",
                        ),
                );
            }
        }
    }
}

fn pattern_names<'a>(p: &'a ast::Pattern, out: &mut Vec<&'a ast::Ident>) {
    use ast::PatternKind as P;
    match &p.kind {
        P::Ident(id) => out.push(id),
        P::Wildcard => {}
        P::Object { fields, rest } => {
            fields.iter().for_each(|(_, p)| pattern_names(p, out));
            out.extend(rest.iter());
        }
        P::Array { elems, rest } => {
            elems.iter().for_each(|p| pattern_names(p, out));
            out.extend(rest.iter());
        }
        P::Default { pattern, .. } => pattern_names(pattern, out),
    }
}
