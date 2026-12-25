//! The keys a function's code writes into the objects its variables name (`r.k = v`, `r["k"] +=
//! v`, `r.k++`), and the variables whose objects it deletes from, writes by a computed key or
//! passes to `Object.assign` as the target — closures included, by name (an over-approximation).
//! A record literal that initializes a variable whose object gets a key outside the literal keeps
//! its map (`expr/record_shaped.rs`): turning a shape into a map at once costs more than the map.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{walk_stmt, Visit};

/// What a function's code writes into the object a variable names.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecordWrites {
    /// The keys written by name or by a string literal.
    pub keys: FxHashSet<String>,
    /// Any other key may be written, or a key deleted.
    pub any: bool,
}

/// Per variable name, what `stmts` write into its object.
pub(crate) fn record_writes(stmts: &[ast::Stmt]) -> FxHashMap<String, RecordWrites> {
    let mut w = Writes::default();
    for s in stmts {
        walk_stmt(s, &mut w);
    }
    w.0
}

#[derive(Default)]
struct Writes(FxHashMap<String, RecordWrites>);

impl Writes {
    /// `target` is written (or deleted from, `any`).
    fn target(&mut self, target: &ast::Expr, any: bool) {
        let (object, key) = match &target.kind {
            E::Member { object, prop, .. } => (object, Some(prop.name.clone())),
            E::Index { object, index, .. } => match &index.kind {
                E::Lit(ast::Lit::Str(k)) => (object, Some(k.clone())),
                _ => (object, None),
            },
            E::Paren(e) => return self.target(e, any),
            _ => return,
        };
        if let E::Ident(name) = &object.kind {
            let w = self.0.entry(name.name.clone()).or_default();
            match key {
                Some(k) if !any => {
                    w.keys.insert(k);
                }
                _ => w.any = true,
            }
        }
    }
}

impl<'a> Visit<'a> for Writes {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Assign { target, .. } | E::Update { target, .. } => self.target(target, false),
            E::Unary {
                op: ast::UnaryOp::Delete,
                expr,
            } => self.target(expr, true),
            // `Object.assign(r, …)`: any key.
            E::Call { callee, args, .. } => {
                let assign = matches!(&callee.kind, E::Member { object, prop, .. }
                    if prop.name == "assign" && matches!(&object.kind, E::Ident(o) if o.name == "Object"));
                if let (true, Some(E::Ident(name))) = (assign, args.first().map(|a| &a.kind)) {
                    self.0.entry(name.name.clone()).or_default().any = true;
                }
            }
            _ => {}
        }
    }
}
