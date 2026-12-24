//! Which numbers of a function may be fractions or `NaN`, by what is written: a quotient, `1.5`,
//! `Math.random()`, and a variable that is given one (`let x = n / 2`). `s[i]` of a string with such
//! an index tests that it is whole (`expr/str_index_uses.rs`). Any other index, a parameter or a
//! field among them, is taken to be whole, so that a scanner's `src[this.pos]` costs no test.
//! Found when it is asked.

use rustc_hash::FxHashSet;
use velt_syntax::{ast, visit};

use super::switch::cases::strip_parens;
use super::FnCx;
use crate::defs::FnSource;

/// Each value written for each variable: its initializer, a default, what is assigned.
#[derive(Default)]
struct Given<'a>(Vec<(&'a str, &'a ast::Expr)>);

impl<'a> visit::Visit<'a> for Given<'a> {
    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (ast::PatternKind::Ident(id), Some(init)) = (&v.pattern.kind, &v.init) {
            self.0.push((&id.name, init));
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if let ast::ExprKind::Assign { target, value, op } = &e.kind {
            if let ast::ExprKind::Ident(id) = &strip_parens(target).kind {
                // `x /= 2` is a quotient too.
                let value = if *op == Some(ast::BinaryOp::Div) {
                    e
                } else {
                    value
                };
                self.0.push((&id.name, value));
            }
        }
    }
}

/// May the number `e` be a fraction or `NaN`, when the variables `known` says may?
fn may_be_fraction(e: &ast::Expr, known: &dyn Fn(&str) -> bool) -> bool {
    use ast::{BinaryOp as B, ExprKind as E, UnaryOp as U};
    match &e.kind {
        E::Paren(x) => may_be_fraction(x, known),
        E::Lit(l) => matches!(l, ast::Lit::Float { .. }),
        E::Ident(id) => matches!(id.name.as_str(), "NaN" | "Infinity") || known(&id.name),
        E::Unary {
            op: U::Neg | U::Plus,
            expr,
        } => may_be_fraction(expr, known),
        E::Assign { op, value, .. } => *op == Some(B::Div) || may_be_fraction(value, known),
        E::Cond { then, els, .. } => may_be_fraction(then, known) || may_be_fraction(els, known),
        E::Binary { op, lhs, rhs } => match op {
            B::Div => true,
            B::Add | B::Sub | B::Mul | B::Rem | B::Pow => {
                may_be_fraction(lhs, known) || may_be_fraction(rhs, known)
            }
            _ => false,
        },
        E::Call { callee, args, .. } => match &callee.kind {
            E::Ident(id) => id.name == "parseFloat",
            E::Member { object, prop, .. } => {
                matches!(&object.kind, E::Ident(m) if m.name == "Math")
                    && match prop.name.as_str() {
                        "floor" | "ceil" | "round" | "trunc" | "sign" | "imul" | "clz32" => false,
                        "abs" | "max" | "min" => args.iter().any(|a| may_be_fraction(a, known)),
                        _ => true,
                    }
            }
            _ => false,
        },
        _ => false,
    }
}

/// The variables that may hold a fraction: those given one, or given another of them.
fn fraction_names(given: Given) -> FxHashSet<String> {
    let mut names: FxHashSet<&str> = FxHashSet::default();
    loop {
        let more: Vec<&str> = (given.0.iter())
            .filter(|(n, e)| !names.contains(n) && may_be_fraction(e, &|x| names.contains(x)))
            .map(|(n, _)| *n)
            .collect();
        if more.is_empty() {
            return names.into_iter().map(str::to_string).collect();
        }
        names.extend(more);
    }
}

impl FnCx<'_, '_> {
    /// May the number `e` be a fraction or `NaN`, by what is written (module docs)?
    pub(super) fn may_be_fraction(&self, e: &ast::Expr) -> bool {
        may_be_fraction(e, &|name| self.fraction_names().contains(name))
    }

    fn fraction_names(&self) -> &FxHashSet<String> {
        self.fractions.get_or_init(|| {
            let mut given = Given::default();
            match self.body_def.map(|d| self.cx.fn_info(d)) {
                Some(f) => {
                    let body = match f.source.get() {
                        Some(FnSource::Decl(d)) => {
                            super::driver::decl_body(self.cx.modules[f.module], d)
                        }
                        Some(FnSource::Default(_, b)) => b,
                        None => return Default::default(),
                    };
                    visit::walk_block(body, &mut given);
                }
                None => visit::walk_module(&self.cx.modules[self.module].ast, &mut given),
            }
            fraction_names(given)
        })
    }
}
