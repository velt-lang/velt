//! `const [f, g] = [(x) => … g(…) …, (n) => … f(…) …];` (#4418): an array literal of closures
//! destructured into names, element by element, is the declarations `const f = …; const g = …;`
//! of a block. The closures can then use each other's names as closures in declarations of their
//! own do (`forward_consts`), and each name has its closure's own type, as TypeScript gives the
//! names of such a destructuring. Making a closure runs no code and reads no name, so evaluating
//! the elements one by one, each bound before the next is made, is what JavaScript does with
//! the array.
//!
//! The shape: a `const` or `let` without a type, an array pattern and an array literal (no
//! spread), where every element is a closure or some closure reads a name the pattern binds
//! (#4585). The pattern's elements may be names, holes, names with a default (taken when the
//! literal has no element there, or an `undefined` one), nested array patterns of an array
//! literal element, and a rest (the array of the elements left). An element that is no closure
//! is evaluated where JavaScript evaluates it, so it must not read a name the pattern binds
//! outside a function (JavaScript would read it before its declaration; TypeScript reports
//! TS2448). Anything else is checked as written.

use std::borrow::Cow;

use velt_syntax::ast::{self, ExprKind as E, PatternKind as P};

/// `stmts` with each declaration of that shape (module docs) replaced by one declaration per
/// name, in order; `stmts` itself when there is none.
pub(super) fn split(stmts: &[ast::Stmt]) -> Cow<'_, [ast::Stmt]> {
    let fits = |s: &ast::Stmt| matches!(&s.kind, ast::StmtKind::Var(v) if split_decl(v).is_some());
    if !stmts.iter().any(fits) {
        return Cow::Borrowed(stmts);
    }
    let mut out = Vec::with_capacity(stmts.len() + 1);
    for s in stmts {
        let decls = match &s.kind {
            ast::StmtKind::Var(v) => split_decl(v),
            _ => None,
        };
        match decls {
            Some(decls) => out.extend(decls.into_iter().map(|d| ast::Stmt {
                kind: ast::StmtKind::Var(Box::new(d)),
                span: s.span,
            })),
            None => out.push(s.clone()),
        }
    }
    Cow::Owned(out)
}

/// One declaration per name of `v` when it has the shape of the module docs (also a module's
/// `let [f, g] = [...]`, `module_destructure`, whose names are the module's own).
pub(crate) fn split_decl(v: &ast::VarDecl) -> Option<Vec<ast::VarDecl>> {
    if !matches!(v.kind, ast::VarKind::Const | ast::VarKind::Let)
        || !matches!(v.pattern.kind, P::Array { .. })
        || v.ty.is_some()
        || v.c_const
        || v.c_global.is_some()
    {
        return None;
    }
    let init = strip(v.init.as_ref()?);
    let mut names = vec![];
    bound(&v.pattern, &mut names);
    let mut parts = Parts::default();
    parts.pattern(&v.pattern, init, &names)?;
    let all_closures = parts.closures == parts.decls.len() && parts.decls.len() >= 2;
    if !(all_closures || parts.reads_names) {
        return None;
    }
    let decls = parts.decls.into_iter().map(|(p, e)| ast::VarDecl {
        kind: v.kind,
        span: p.span.to(e.span),
        pattern: p,
        ty: None,
        init: Some(e),
        c_const: false,
        c_global: None,
    });
    Some(decls.collect())
}

/// The declarations a pattern of the shape splits into, in order.
#[derive(Default)]
struct Parts {
    decls: Vec<(ast::Pattern, ast::Expr)>,
    /// How many of `decls` hold a closure.
    closures: usize,
    /// Some closure reads a name the pattern binds.
    reads_names: bool,
}

impl Parts {
    /// The declarations of array pattern `p` taking apart array literal `init`, or `None` when
    /// they don't have the shape.
    fn pattern(&mut self, p: &ast::Pattern, init: &ast::Expr, names: &[&str]) -> Option<()> {
        let P::Array { elems, rest } = &p.kind else {
            return None;
        };
        let E::Array(values) = &init.kind else {
            return None;
        };
        if values.iter().any(|e| matches!(e.kind, E::Spread(_))) {
            return None;
        }
        for (k, elem) in elems.iter().enumerate() {
            let value = values.get(k).map(strip);
            match (&elem.kind, value) {
                (P::Ident(_), Some(e)) => self.bind(elem, e, names)?,
                (P::Wildcard, Some(e)) => self.dropped(e, names)?,
                (P::Wildcard, None) => {}
                (P::Default { pattern, value: d }, e) => {
                    let P::Ident(_) = pattern.kind else {
                        return None;
                    };
                    match e {
                        Some(e) if !is_undefined(e) => {
                            // A closure is never `undefined`; another value might be.
                            closure(e).then_some(())?;
                            self.bind(pattern, e, names)?;
                        }
                        Some(e) => {
                            self.dropped(e, names)?;
                            self.bind(pattern, strip(d), names)?;
                        }
                        None => self.bind(pattern, strip(d), names)?,
                    }
                }
                (P::Array { .. }, Some(e)) => self.pattern(elem, e, names)?,
                _ => return None,
            }
        }
        let left = values.get(elems.len()..).unwrap_or_default();
        match rest {
            Some(r) => {
                for e in left {
                    self.value(e, names)?;
                }
                let span = left.first().map_or(p.span, |e| e.span);
                let mk = |kind| ast::Expr {
                    id: ast::NodeId(u32::MAX),
                    kind,
                    span,
                };
                let array = mk(E::Array(left.to_vec()));
                // No element left: `[] as never[]`, TypeScript's type for that rest.
                let array = match left.is_empty() {
                    false => array,
                    true => mk(E::Cast {
                        expr: Box::new(array),
                        ty: Box::new(never_array(span)),
                    }),
                };
                let pat = ast::Pattern {
                    id: p.id,
                    kind: P::Ident(r.clone()),
                    span: r.span,
                };
                self.decls.push((pat, array));
            }
            None => {
                for e in left {
                    self.dropped(e, names)?;
                }
            }
        }
        Some(())
    }

    /// `name = e` as a declaration of its own.
    fn bind(&mut self, name: &ast::Pattern, e: &ast::Expr, names: &[&str]) -> Option<()> {
        self.value(e, names)?;
        self.closures += usize::from(closure(e));
        self.decls.push((name.clone(), e.clone()));
        Some(())
    }

    /// An element no name takes: only a closure or a literal, which evaluating has no effect
    /// of, is left out.
    fn dropped(&mut self, e: &ast::Expr, names: &[&str]) -> Option<()> {
        self.value(e, names)?;
        (closure(e) || matches!(e.kind, E::Lit(_))).then_some(())
    }

    /// Checks element `e`: a closure may read the names, another value may not.
    fn value(&mut self, e: &ast::Expr, names: &[&str]) -> Option<()> {
        let (outside, inside) = reads(e, names);
        self.reads_names |= inside && closure(e);
        (!outside && (closure(e) || !inside)).then_some(())
    }
}

/// The names pattern `p` binds.
fn bound<'a>(p: &'a ast::Pattern, out: &mut Vec<&'a str>) {
    match &p.kind {
        P::Ident(id) => out.push(&id.name),
        P::Wildcard => {}
        P::Object { fields, rest } => {
            fields.iter().for_each(|(_, f)| bound(f, out));
            out.extend(rest.iter().map(|r| r.name.as_str()));
        }
        P::Array { elems, rest } => {
            elems.iter().for_each(|e| bound(e, out));
            out.extend(rest.iter().map(|r| r.name.as_str()));
        }
        P::Default { pattern, .. } => bound(pattern, out),
    }
}

/// Whether `e` reads one of `names` outside the functions written in it, and inside one.
fn reads(e: &ast::Expr, names: &[&str]) -> (bool, bool) {
    #[derive(Default)]
    struct Find<'n> {
        names: &'n [&'n str],
        reads: Vec<velt_common::Span>,
        fns: Vec<velt_common::Span>,
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Find<'_> {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                E::Arrow { .. } | E::Function(_) => self.fns.push(e.span),
                E::Ident(id) if self.names.contains(&id.name.as_str()) => self.reads.push(e.span),
                _ => {}
            }
        }
    }
    let mut find = Find {
        names,
        ..Find::default()
    };
    velt_syntax::visit::walk_expr(e, &mut find);
    let inside = |r: &velt_common::Span| find.fns.iter().any(|f| f.lo <= r.lo && r.hi <= f.hi);
    let outside = find.reads.iter().any(|r| !inside(r));
    (outside, find.reads.iter().any(inside))
}

/// `e` without parentheses.
fn strip(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        E::Paren(inner) => strip(inner),
        _ => e,
    }
}

/// Is `e` the literal `undefined`?
fn is_undefined(e: &ast::Expr) -> bool {
    matches!(e.kind, E::Lit(ast::Lit::Undefined))
}

/// Is `e` an arrow or a function expression (in parentheses or not)?
fn closure(e: &ast::Expr) -> bool {
    matches!(strip(e).kind, E::Arrow { .. } | E::Function(_))
}

/// The type `never[]`.
fn never_array(span: velt_common::Span) -> ast::TypeExpr {
    let never = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: "never".into(),
                span,
            }],
            args: vec![],
        },
        span,
    };
    ast::TypeExpr {
        kind: ast::TypeExprKind::Array(Box::new(never)),
        span,
    }
}
