//! Which module-level variables a file's top-level statements change: `w += 1;`, `config.port = 80;` inside an
//! `if` too, or `routes.push(home);`. Such statements ran when the program started and never run again, so a
//! variable that is made again (velt_codegen_cl `dev/refresh.rs`) would be without what they did to it, which no
//! fresh run gives: the program restarts for it (#7377).
//!
//! By name, as the rest of what the source says ([`super::touched`]). Not what a function does to a variable, though
//! a statement calls it: that is the program's state, which goes when its initializer changes.

use velt_common::Span;
use velt_syntax::ast::{self, ArrowBody, ExprKind, StmtKind};
use velt_syntax::visit::{walk_block, Visit};

/// The variables that the statements `body` of a file change, each once.
pub(super) fn by(body: &ast::Block) -> Vec<String> {
    let mut found = Changed::default();
    walk_block(body, &mut found);
    let functions = found.functions;
    let own = |at: &Span| !functions.iter().any(|f| f.lo <= at.lo && at.hi <= f.hi);
    let mut names: Vec<String> = (found.names.into_iter())
        .filter(|(at, _)| own(at))
        .map(|(_, name)| name.to_string())
        .collect();
    names.sort();
    names.dedup();
    names
}

#[derive(Default)]
struct Changed<'a> {
    names: Vec<(Span, &'a str)>,
    /// The bodies of the functions written in the statements.
    functions: Vec<Span>,
}

impl<'a> Changed<'a> {
    /// `place` is assigned, or a method of it is called for what it does.
    fn note(&mut self, place: &'a ast::Expr) {
        if let Some(name) = variable(place) {
            self.names.push((place.span, name));
        }
    }
}

impl<'a> Visit<'a> for Changed<'a> {
    fn function(&mut self, _: &'a ast::FnSig, body: &'a ast::Block) {
        self.functions.push(body.span);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        // `routes.push(home);`: a call whose value nobody takes is there for what it does.
        let StmtKind::Expr(e) = &s.kind else { return };
        if let ExprKind::Call { callee, .. } = &awaited(e).kind {
            if let ExprKind::Member { object, .. } = &callee.kind {
                self.note(object);
            }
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

fn awaited(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ExprKind::Await(x) | ExprKind::Paren(x) => awaited(x),
        _ => e,
    }
}

/// `w` of `w`, `w.at[0].x` and `w!.x`.
fn variable(place: &ast::Expr) -> Option<&str> {
    match &place.kind {
        ExprKind::Ident(name) => Some(&name.name),
        ExprKind::Member { object, .. } | ExprKind::Index { object, .. } => variable(object),
        ExprKind::Paren(x) | ExprKind::NonNull(x) => variable(x),
        ExprKind::Cast { expr, .. } => variable(expr),
        _ => None,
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
        assert_eq!(File::of(src).changes, ["a", "b", "console", "d", "f", "i"]);
        let own = "let a = 1;\nfunction main() { a += 1; }\n";
        assert!(File::of(own).changes.is_empty());
    }
}
