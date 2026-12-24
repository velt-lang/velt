//! `const o = { v }` or `const o = [v]` that the function only prints (`console.log(o)`,
//! `JSON.stringify(o)`), where `v` is a value that a test narrowed and that may have changed since
//! (`checked_copies`): no type sees what it holds, so it holds the value as it is, like a literal
//! written in the call (`mark_shown`, #6099). Any other use of `o` needs the type the test left
//! (`o.v.length`, `list.push(o)`), so the literal takes the checked value there, as before.

use velt_syntax::{ast, visit};

use super::switch::cases::strip_parens;
use super::FnCx;

/// The uses of variable `name` in a body, from offset `lo`, where it is declared, to `hi`, where the
/// block around it ends (another variable of the same name inside counts too).
struct Uses<'n> {
    name: &'n str,
    lo: u32,
    hi: u32,
    /// All of them, and those that print it.
    all: usize,
    shown: usize,
}

impl Uses<'_> {
    fn is_it(&self, e: &ast::Expr) -> bool {
        matches!(&strip_parens(e).kind, ast::ExprKind::Ident(id) if id.name == self.name)
    }
}

impl<'a> visit::Visit<'a> for Uses<'_> {
    /// `typeof o` in a type, which then has the type of what `o` holds.
    fn ty(&mut self, t: &'a ast::TypeExpr) {
        if let ast::TypeExprKind::Query(path) = &t.kind {
            self.all += usize::from(path.first().is_some_and(|p| p.name == self.name));
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::ExprKind as E;
        // A literal around the declaration is no use.
        if e.span.lo < self.lo || e.span.lo >= self.hi {
            return;
        }
        match &e.kind {
            E::Ident(id) if id.name == self.name => self.all += 1,
            // `{ o }`: no expression of its own.
            E::Object(props) => {
                let named = |p: &&ast::ObjectProp| matches!(p, ast::ObjectProp::Shorthand(k) if k.name == self.name);
                self.all += props.iter().filter(named).count();
            }
            E::Call { callee, args, .. } if prints(callee) => {
                self.shown += args.iter().filter(|a| self.is_it(a)).count();
            }
            _ => {}
        }
    }
}

/// Is `callee` a method of `console`, or `JSON.stringify`?
fn prints(callee: &ast::Expr) -> bool {
    let ast::ExprKind::Member { object, prop, .. } = &callee.kind else {
        return false;
    };
    match &object.kind {
        ast::ExprKind::Ident(o) if o.name == "console" => true,
        ast::ExprKind::Ident(o) => o.name == "JSON" && prop.name == "stringify",
        _ => false,
    }
}

impl FnCx<'_, '_> {
    /// Is `init`, the untyped initializer of the variable `name`, an object or array literal of a
    /// value that may have changed, which the function only prints (module docs)?
    pub(super) fn only_shown(&mut self, init: &ast::Expr, name: &ast::Ident) -> bool {
        if !self.has_breakable_narrowing() || !self.literal_reads_cleared(init) {
            return false;
        }
        if ["console", "JSON"].iter().any(|g| self.is_local_name(g)) {
            return false;
        }
        let mut uses = Uses {
            name: &name.name,
            lo: init.span.hi,
            hi: match self.f.scopes.last().map_or(0, |s| s.hi) {
                0 => u32::MAX,
                hi => hi,
            },
            all: 0,
            shown: 0,
        };
        self.walk_body(&mut uses) && uses.all > 0 && uses.all == uses.shown
    }

    /// Is `e` an object or array literal with a value that a test narrowed and that may have
    /// changed since?
    fn literal_reads_cleared(&mut self, e: &ast::Expr) -> bool {
        match &strip_parens(e).kind {
            ast::ExprKind::Object(props) => props.iter().any(|p| match p {
                ast::ObjectProp::KeyValue(_, v) => self.part_reads_cleared(v),
                ast::ObjectProp::Shorthand(k) => {
                    let e = ast::Expr {
                        id: ast::NodeId(u32::MAX),
                        kind: ast::ExprKind::Ident(k.clone()),
                        span: k.span,
                    };
                    self.may_read_cleared(&e)
                }
                _ => false,
            }),
            ast::ExprKind::Array(xs) => xs.iter().any(|x| self.part_reads_cleared(x)),
            _ => false,
        }
    }

    fn part_reads_cleared(&mut self, e: &ast::Expr) -> bool {
        self.literal_reads_cleared(e) || self.value_may_read_cleared(e)
    }
}
