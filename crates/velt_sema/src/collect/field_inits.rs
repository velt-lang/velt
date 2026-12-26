//! Class fields without an initializer: one whose type takes `undefined` holds that until it is
//! assigned, as in JavaScript (#6834); any other needs a constructor that assigns it.

use velt_common::Diagnostic;
use velt_syntax::ast::{self, ExprKind as X, StmtKind as S};
use velt_syntax::visit::{walk_expr, walk_stmt, Visit};

use crate::any_defaults::takes_undefined;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId};

/// Fields without a default need a constructor of this class to initialize them, but for those
/// that are `undefined` until assigned.
pub(super) fn check_field_inits(cx: &mut Ctx, d: DefId) {
    let a = cx.adt(d).expect("ICE: adt");
    if a.kind != AdtKind::Class {
        return;
    }
    let (class, start, module) = (a.name.clone(), a.own_fields_start, a.module);
    let decl = a.decl.get();
    let has_ctor = a.own_ctor.is_some();
    let ctor = decl.and_then(|c| c.constructor.as_ref());
    let unset: Vec<usize> = (start..a.fields.len())
        .filter(|&i| !a.fields[i].has_default)
        .collect();
    let names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
    let mut missing = vec![];
    for i in unset {
        let f = &cx.adt(d).expect("ICE: adt").fields[i];
        let (ty, name, span) = (f.ty, f.name.clone(), f.span);
        if has_ctor {
            // What the constructor assigns, `body::ctor` looks at: a slot of a `T | undefined` that
            // nothing assigned reads as `undefined`. One of an `any` doesn't, and gets it first where
            // the constructor may leave it out or read it before.
            let left = cx.dynamic(ty).is_some()
                && !cx.scopes[module].is_std
                && ctor.is_some_and(|c| !assigned_first(&c.body.stmts, &name, &names));
            if left {
                cx.adt_mut(d).fields[i].has_default = true;
            }
            continue;
        }
        match takes_undefined(cx, ty) {
            true => cx.adt_mut(d).fields[i].has_default = true,
            false => missing.push((name, span)),
        }
    }
    for (name, span) in missing {
        cx.error(
            Diagnostic::error(
                format!("field `{name}` of class `{class}` has no default value"),
                span,
            )
            .with_note("give it a default (`= value`) or initialize it in a `constructor`"),
        );
    }
}

/// Do the statements `stmts` assign `this.<name>` on every path before anything may read it? `fields`:
/// the names of the class's fields. Decided by the shape of the code alone: `false` where it isn't
/// plain (a loop, a `switch`, a `try`).
fn assigned_first(stmts: &[ast::Stmt], name: &str, fields: &[String]) -> bool {
    for s in stmts {
        let mut look = Look::new(name, fields);
        walk_stmt(s, &mut look);
        if look.leaves || look.reads {
            return assigns(s, name, fields);
        }
    }
    false
}

/// [`assigned_first`] of the one statement `s`.
fn assigns(s: &ast::Stmt, name: &str, fields: &[String]) -> bool {
    let reads = |e: &ast::Expr| {
        let mut look = Look::new(name, fields);
        walk_expr(e, &mut look);
        look.reads
    };
    match &s.kind {
        S::Expr(e) => match &e.kind {
            X::Assign {
                op: None,
                target,
                value,
            } => is_field(target, name) && !reads(value),
            _ => false,
        },
        S::Block(b) => assigned_first(&b.stmts, name, fields),
        S::If {
            cond,
            then,
            els: Some(els),
        } => {
            !reads(cond) && assigned_first(&then.stmts, name, fields) && assigns(els, name, fields)
        }
        _ => false,
    }
}

/// Is `e` `this.<name>`?
fn is_field(e: &ast::Expr, name: &str) -> bool {
    matches!(&e.kind, X::Member { object, prop, .. }
        if matches!(object.kind, X::This) && prop.name == name)
}

/// Does code name `this.<name>`, or `this` in a way that may lead to it, and may it `return`?
struct Look<'n> {
    name: &'n str,
    fields: &'n [String],
    /// The `this` of each `this.x` of another field.
    others: Vec<velt_common::Span>,
    reads: bool,
    leaves: bool,
}

impl<'n> Look<'n> {
    fn new(name: &'n str, fields: &'n [String]) -> Self {
        let others = vec![];
        Look {
            name,
            fields,
            others,
            reads: false,
            leaves: false,
        }
    }
}

impl<'a> Visit<'a> for Look<'_> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        self.leaves |= matches!(s.kind, S::Return(_));
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            X::Member { object, prop, .. }
                if matches!(object.kind, X::This)
                    && prop.name != self.name
                    && self.fields.contains(&prop.name) =>
            {
                self.others.push(object.span);
            }
            X::This => self.reads |= !self.others.contains(&e.span),
            _ => {}
        }
    }
}
