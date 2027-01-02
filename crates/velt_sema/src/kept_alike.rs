//! An edit of texts and numbers that name nothing, seen in the two parses of its file (`crate::kept`): the source
//! rewrites and scans go by names and by what is written, so they make of the new text what they made of the old
//! one, with the new values in it. What they made then is known, and is given these instead of asking them all.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp, ExprKind as E, Lit};
use velt_syntax::visit::{self, Visit};
use velt_syntax::Value;

use crate::kept_again::may_name;
use crate::SourceModule;

/// `made`, what the source rewrites made of the module `old`, as they make it of `new`, another parse of its file.
/// `None`: they are to be asked. `globals`: the program has properties of `globalThis`, whose key may be a constant of
/// a module that names no `globalThis` itself.
pub(crate) fn rewritten(
    old: &SourceModule,
    new: &SourceModule,
    made: &SourceModule,
    globals: bool,
) -> Option<SourceModule> {
    let alike = velt_syntax::alike(&old.ast, &new.ast, old.file)?;
    let mut read = Read::default();
    visit::walk_module(&old.ast, &mut read);
    if globals {
        read.constants(&old.ast);
    }
    let names_nothing = |v: &Value| match v {
        Value::Lit(Lit::Str(s)) | Value::Text(s) => !may_name(s),
        Value::Quasis(all) => !all.iter().any(|s| may_name(s)),
        Value::Lit(_) => true,
    };
    let plain = |(at, was, now): (Span, &Value, &Value)| {
        // (One the walk doesn't come to may stand anywhere.)
        let known = matches!(was, Value::Text(_)) || read.values.contains(&at);
        known && !read.keys.contains(&at) && names_nothing(was) && names_nothing(now)
    };
    if !alike.values().all(plain) {
        return None;
    }
    Some(made.with_ast(alike.put(&made.ast)?))
}

/// The values of a module, by place, and those among them that may say which member is meant.
#[derive(Default)]
struct Read {
    values: FxHashSet<Span>,
    keys: FxHashSet<Span>,
}

impl Read {
    /// Each constant of the module `m` that may be a key where it is imported.
    fn constants(&mut self, m: &ast::Module) {
        for item in &m.items {
            let ast::ItemKind::Var(v) = &item.kind else {
                continue;
            };
            if let (Some(_), Some(init)) = (crate::global_this::const_key(v, true), &v.init) {
                let mut its = Read::default();
                visit::walk_expr(init, &mut its);
                its.expr(init);
                self.keys.extend(its.values);
            }
        }
    }

    fn key(&mut self, e: &ast::Expr) {
        self.keys.insert(e.span);
        if let E::Paren(e) | E::NonNull(e) | E::Cast { expr: e, .. } = &e.kind {
            self.key(e);
        }
    }
}

/// Is `callee` a member of `Object` or `Reflect`?
fn of_objects(callee: &ast::Expr) -> bool {
    let E::Member { object, .. } = &callee.kind else {
        return false;
    };
    matches!(&object.kind, E::Ident(o) if matches!(crate::global_this::global_spelling(&o.name), "Object" | "Reflect"))
}

impl<'a> Visit<'a> for Read {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Lit(_) | E::Template { .. } => _ = self.values.insert(e.span),
            E::Index { index, more, .. } => {
                self.key(index);
                more.iter().for_each(|k| self.key(k));
            }
            E::Binary {
                op: BinaryOp::In,
                lhs,
                ..
            } => self.key(lhs),
            // `Object.defineProperty(o, "a b", ..)`, `Reflect.get(o, "a b")`
            E::Call { callee, args, .. } if of_objects(callee) => {
                args.iter().for_each(|a| self.key(a))
            }
            _ => {}
        }
    }
}
