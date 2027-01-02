//! Which module-level variables a file's top-level statements change: `w += 1;`, `config.port = 80;` inside an
//! `if` too, or `routes.push(home);`. Such statements ran when the program started and never run again, so a
//! variable that is made again (velt_codegen_cl `dev/refresh.rs`) would be without what they did to it, which no
//! fresh run gives: the program restarts for it (#7377).
//!
//! By name, as the rest of what the source says ([`super::touched`]). Not what a function does to a variable, though
//! a statement calls it: that is the program's state, which goes when its initializer changes.

use velt_common::Span;
use velt_syntax::ast::{self, ArrowBody, BinaryOp, ExprKind, ItemKind, ObjectProp, StmtKind};
use velt_syntax::visit::{walk_block, Visit};

/// The variables that the statements `body` of the file `module` change, each once: by the name an import takes
/// one by too, and a class's static as `Counts.all`.
pub(super) fn by(module: &ast::Module, body: &ast::Block) -> Vec<String> {
    let mut found = Changed::default();
    walk_block(body, &mut found);
    let functions = found.functions;
    let own = |at: &Span| !functions.iter().any(|f| f.lo <= at.lo && at.hi <= f.hi);
    let mut names: Vec<String> = (found.names.into_iter())
        .filter(|(at, _)| own(at))
        .map(|(_, name)| name)
        .collect();
    for item in &module.items {
        let ItemKind::Import(import) = &item.kind else {
            continue;
        };
        // What `here.` or `here` is where the variable is declared.
        let mut declared = |here: &str, there: Option<&str>| {
            let theirs = |name: &String| match (name.strip_prefix(here)?, there) {
                ("", there) => there.map(str::to_string),
                (rest, there) => {
                    let member = rest.strip_prefix('.')?;
                    Some(there.map_or(member.to_string(), |t| format!("{t}.{member}")))
                }
            };
            let more: Vec<String> = names.iter().filter_map(theirs).collect();
            names.extend(more);
        };
        if let Some(all) = &import.namespace {
            declared(&all.name, None);
        }
        for n in &import.names {
            if let Some(here) = &n.alias {
                declared(&here.name, Some(&n.name.name));
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

#[derive(Default)]
struct Changed {
    names: Vec<(Span, String)>,
    /// The bodies of the functions written in the statements.
    functions: Vec<Span>,
}

impl Changed {
    /// `place` is assigned, or a method of it is called for what it does.
    fn note(&mut self, place: &ast::Expr) {
        match &place.kind {
            // `[a, b] = [b, a]`, `({ n: a } = o)`
            ExprKind::Array(all) => all.iter().for_each(|e| self.note(e)),
            ExprKind::Object(props) => props.iter().for_each(|p| match p {
                ObjectProp::KeyValue(_, e) | ObjectProp::Spread(e) => self.note(e),
                ObjectProp::Shorthand(n) => self.names.push((n.span, n.name.clone())),
                ObjectProp::Method(_) => {}
            }),
            ExprKind::Spread(e) | ExprKind::Paren(e) | ExprKind::Assign { target: e, .. } => {
                self.note(e)
            }
            _ => {
                let names = variable(place).into_iter().flatten();
                self.names.extend(names.map(|n| (place.span, n)));
            }
        }
    }

    /// `e` is evaluated and nobody takes its value: a call in it is there for what it does (`routes.push(home);`,
    /// `on && routes.push(home);`).
    fn done(&mut self, e: &ast::Expr) {
        match &e.kind {
            ExprKind::Call { callee, .. } => {
                if let ExprKind::Member { object, .. } = &callee.kind {
                    self.note(object);
                }
            }
            ExprKind::Await(x) | ExprKind::Paren(x) | ExprKind::NonNull(x) => self.done(x),
            ExprKind::Binary {
                op: BinaryOp::And | BinaryOp::Or | BinaryOp::Nullish,
                rhs,
                ..
            } => self.done(rhs),
            ExprKind::Cond { then, els, .. } => {
                self.done(then);
                self.done(els);
            }
            _ => {}
        }
    }
}

impl<'a> Visit<'a> for Changed {
    fn function(&mut self, _: &'a ast::FnSig, body: &'a ast::Block) {
        self.functions.push(body.span);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let StmtKind::Expr(e) = &s.kind {
            self.done(e);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ExprKind::Assign { target, .. } | ExprKind::Update { target, .. } => self.note(target),
            ExprKind::Arrow { body, .. } => self.functions.push(match body {
                ArrowBody::Block(b) => b.span,
                ArrowBody::Expr(e) => e.span,
            }),
            _ => {}
        }
    }
}

/// `w` of `w`, `w.at[0].x`, `w!.x` and `w.get(a)` (what a method gives may be its object: `app.get(a).get(b);`);
/// `w.at` too, which is the variable where `w` is a class with a static, or a module.
fn variable(place: &ast::Expr) -> Option<Vec<String>> {
    match &place.kind {
        ExprKind::Ident(name) => Some(vec![name.name.clone()]),
        ExprKind::Member { object, prop, .. } => {
            let mut names = variable(object)?;
            if let Some(path) = names.last().filter(|_| is_path(object)) {
                names.push(format!("{path}.{}", prop.name));
            }
            Some(names)
        }
        ExprKind::Index { object: x, .. }
        | ExprKind::Paren(x)
        | ExprKind::NonNull(x)
        | ExprKind::Cast { expr: x, .. } => variable(x),
        ExprKind::Call { callee, .. } => match &callee.kind {
            ExprKind::Member { object, .. } => variable(object),
            _ => None,
        },
        _ => None,
    }
}

/// `w` or `w.at.x`.
fn is_path(e: &ast::Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) => true,
        ExprKind::Member { object, .. } => is_path(object),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::File;

    #[test]
    fn what_top_level_statements_change_is_found_and_what_functions_do_is_not() {
        let src = "let a = 1, b = 1, c = [1], d = { n: 1 }, e = 1, f = [1], g = 1, h = 1, i = [[1]], j = 1;
a += 1;
if (a > 1) { b++; }
for (const x of c) { d.n = x; }
f.push(g);
i[0]![0] = 2;
const later = () => { e = 5; h += 1; };
later();
function more(): void { j += 1; }
more();
console.log(g, e.toString());
";
        assert_eq!(
            File::of(src).changes,
            ["a", "b", "console", "d", "d.n", "f", "i"]
        );
        let own = "let a = 1;\nfunction main() { a += 1; }\n";
        assert!(File::of(own).changes.is_empty());
    }

    #[test]
    fn a_variable_is_found_however_the_statement_gets_to_it() {
        let changes = |src: &str| File::of(src).changes.join(" ");
        let app = "const app = new App();\n";
        assert_eq!(
            changes(&format!("{app}app.get(1).get(2);\n")),
            "app",
            "what a method gives"
        );
        let all = "const all = [1];\n";
        for statement in [
            "ok && all.push(1);",
            "ok || all.push(1);",
            "ok ? 0 : all.push(1);",
        ] {
            assert_eq!(changes(&format!("{all}{statement}\n")), "all");
        }
        assert_eq!(changes("let a = 1, b = 2;\n[a, b] = [b, a];\n"), "a b");
        assert_eq!(changes("let a = 1, b = 2;\n({ a, n: b } = o);\n"), "a b");
        assert_eq!(changes("class U { static n = 1; }\nU.n += 1;\n"), "U U.n");
        assert_eq!(
            changes("import { list as l } from \"./a\";\nl.push(1);\n"),
            "l list"
        );
        assert_eq!(
            changes("import * as a from \"./a\";\na.list.push(1);\n"),
            "a a.list list"
        );
    }
}
