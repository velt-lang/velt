//! Recursive arrow constants (#750): `const fact = (n: number): number => n <= 1 ? 1 : n *
//! fact(n - 1);` names itself in its own initializer. As a closure value its environment would
//! hold the closure itself (a reference cycle), so such a constant is checked as the function
//! `function fact(n: number): number { return …; }` instead: at module level a module function,
//! in a body a nested function, which `crate::nested_closures` makes a recursive closure group
//! when it uses the enclosing function's locals (members reach themselves through
//! `Intrinsic::ClosureSibling`, no cycle). The parameter types come from the arrow, or, when it
//! writes none, from the constant's function type annotation
//! (`const fib: (n: number) => number = (n) => …`). An arrow using `this` keeps the enclosing
//! `this`, which a function would not: it stays a closure.
//!
//! So are the arrow constants of a module that call each other (#5932): `const isEven = (n:
//! number): boolean => … isOdd(n - 1);` and `const isOdd = (n: number): boolean => … isEven(n -
//! 1);`, also through functions and other constants ([`calling_each_other`]). As closure values,
//! the type of each would need the other's first. One that writes no result type is one of them
//! where its result follows from those that do; in a cycle of such arrows alone it stays a
//! closure, which is reported, as TypeScript does (TS7022, TS7023).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_syntax::ast;

use crate::nested_closures::scan;
use crate::ownership::components;

/// The function the arrow constant `v` declares when the arrow is not generic, names the
/// constant in its body, and has (or gets from `v`'s annotation) typed parameters.
pub(super) fn recursive_arrow(v: &ast::VarDecl) -> Option<ast::FnDecl> {
    let f = plain_arrow(v)?;
    let scan = scan::scan_fn(&f);
    (scan.refs.contains(&f.sig.name.name) && !scan.this).then_some(f)
}

/// The function the arrow constant `v` declares when the arrow is not generic and has (or gets
/// from `v`'s annotation) typed parameters.
pub(super) fn plain_arrow(v: &ast::VarDecl) -> Option<ast::FnDecl> {
    let ast::PatternKind::Ident(name) = &v.pattern.kind else {
        return None;
    };
    if v.kind != ast::VarKind::Const {
        return None;
    }
    let ast::ExprKind::Arrow {
        type_params,
        params,
        ret,
        throws,
        body,
        is_async,
    } = &v.init.as_ref()?.kind
    else {
        return None;
    };
    if !type_params.is_empty() {
        return None;
    }
    // The annotation's parameter and result types, for an arrow that writes none.
    let written = match v.ty.as_ref().map(|t| &t.kind) {
        None => None,
        Some(ast::TypeExprKind::Function {
            params: tys,
            ret: r,
            throws: th,
            rest: false,
        }) if tys.len() == params.len() => Some((tys, r, th)),
        Some(_) => return None,
    };
    let params = params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let ty = match (&p.ty, written) {
                (Some(t), None) => t.clone(),
                (None, Some((tys, _, _))) if p.default.is_none() && !p.optional => {
                    Box::new(tys[i].clone())
                }
                _ => return None,
            };
            if p.rest {
                return None;
            }
            Some(ast::Param {
                span: p.name.span.to(ty.span),
                name: p.name.clone(),
                pattern: p.pattern.clone(),
                ty: *ty,
                default: p.default.clone(),
                decorators: vec![],
                optional: p.optional,
                rest: false,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let (ret, throws) = match written {
        Some((_, r, th)) if ret.is_none() && throws.is_none() => (Some((**r).clone()), th.clone()),
        Some(_) => return None,
        None => (ret.as_deref().cloned(), throws.clone()),
    };
    let body = match body {
        ast::ArrowBody::Block(b) => b.clone(),
        ast::ArrowBody::Expr(e) => Box::new(ast::Block {
            stmts: vec![ast::Stmt {
                kind: ast::StmtKind::Return(Some((**e).clone())),
                span: e.span,
            }],
            span: e.span,
        }),
    };
    Some(ast::FnDecl {
        sig: ast::FnSig {
            name: name.clone(),
            generics: vec![],
            params,
            ret,
            throws,
            is_async: *is_async,
            is_unsafe: false,
            is_decorator: false,
            decorators: vec![],
            generator: None,
            host: None,
            c: None,
            is_generator: false,
            this_param: None,
            span: v.span,
        },
        body: (*body).into(),
        overloads: vec![],
    })
}

/// The arrow constants of `m` (by item) that become functions as they call each other: those
/// without a type of their own, with typed parameters, on a cycle of the module's functions and
/// constants, whose results are written or follow from written ones.
pub(super) fn calling_each_other(m: &ast::Module) -> FxHashSet<usize> {
    let arrows: Vec<usize> = (m.items.iter().enumerate())
        .filter(|(_, i)| matches!(&i.kind, ast::ItemKind::Var(v) if typed_arrow(v).is_some()))
        .map(|(j, _)| j)
        .collect();
    if arrows.is_empty() {
        return FxHashSet::default();
    }
    let named: FxHashMap<&str, usize> = (m.items.iter().enumerate())
        .filter_map(|(j, i)| match &i.kind {
            ast::ItemKind::Function(f) => Some((f.sig.name.name.as_str(), j)),
            ast::ItemKind::Var(v) if v.init.is_some() => match &v.pattern.kind {
                ast::PatternKind::Ident(n) => Some((n.name.as_str(), j)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    // Only what an arrow reaches is scanned.
    let mut stays = FxHashSet::default();
    let mut scanned: FxHashSet<usize> = FxHashSet::default();
    let mut edges: Vec<Vec<u32>> = vec![vec![]; m.items.len()];
    let mut todo = arrows.clone();
    while let Some(j) = todo.pop() {
        if !scanned.insert(j) {
            continue;
        }
        let s = match &m.items[j].kind {
            ast::ItemKind::Function(f) => scan::scan_fn(f),
            ast::ItemKind::Var(ast::VarDecl { init: Some(e), .. }) => scan::scan_expr(e),
            _ => continue,
        };
        if s.this {
            stays.insert(j);
        }
        let to = (s.refs.iter())
            .filter(|n| !s.binds.contains(*n))
            .filter_map(|n| named.get(n.as_str()).copied());
        for k in to {
            todo.push(k);
            edges[j].push(k as u32);
        }
    }
    let cyclic = on_cycles(&edges);
    if !arrows.iter().any(|&j| cyclic[j]) {
        return FxHashSet::default();
    }
    // Without those whose result is written, a cycle left is one of results that need each other.
    let known = |j: usize| match &m.items[j].kind {
        ast::ItemKind::Function(f) => f.sig.ret.is_some(),
        ast::ItemKind::Var(v) => v.ty.is_some() || typed_arrow(v) == Some(true),
        _ => false,
    };
    let open: Vec<Vec<u32>> = (edges.iter().enumerate())
        .map(|(j, to)| match known(j) {
            true => vec![],
            false => to.clone(),
        })
        .collect();
    let open = on_cycles(&open);
    (arrows.into_iter())
        .filter(|j| cyclic[*j] && !open[*j] && !stays.contains(j))
        .collect()
}

/// Which nodes of the graph with these `edges` are on a cycle with another.
fn on_cycles(edges: &[Vec<u32>]) -> Vec<bool> {
    let (part_of, parts) = components(edges);
    let mut size = vec![0; parts];
    part_of.iter().for_each(|&c| size[c as usize] += 1);
    part_of.iter().map(|&c| size[c as usize] > 1).collect()
}

/// Is `v` a constant without a type that is an arrow with the type of each parameter written,
/// and is its result's written too?
fn typed_arrow(v: &ast::VarDecl) -> Option<bool> {
    match v.init.as_ref().map(|e| &e.kind) {
        Some(ast::ExprKind::Arrow {
            type_params,
            params,
            ret,
            ..
        }) if v.kind == ast::VarKind::Const
            && v.ty.is_none()
            && matches!(v.pattern.kind, ast::PatternKind::Ident(_))
            && type_params.is_empty()
            && params.iter().all(|p| p.ty.is_some() && !p.rest) =>
        {
            Some(ret.is_some())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use velt_common::FileId;

    use super::*;

    fn decl(src: &str) -> ast::VarDecl {
        let (m, d) = velt_syntax::parse_file(FileId(0), src);
        assert!(d.is_empty(), "{d:?}");
        match m.items.into_iter().next().map(|i| i.kind) {
            Some(ast::ItemKind::Var(v)) => v,
            _ => panic!("not a constant"),
        }
    }

    #[test]
    fn lifts_arrows_naming_themselves() {
        let f = recursive_arrow(&decl(
            "const fact = (n: number): number => n <= 1 ? 1 : n * fact(n - 1);",
        ))
        .expect("lifted");
        assert_eq!(f.sig.name.name, "fact");
        assert!(f.sig.ret.is_some());
        // The parameter types from the annotation.
        let src = "const fib: (n: number) => number = (n) => n < 2 ? n : fib(n - 1) + fib(n - 2);";
        let f = recursive_arrow(&decl(src)).expect("lifted");
        assert!(f.sig.ret.is_some() && f.sig.params.len() == 1);
    }

    #[test]
    fn leaves_other_arrows_alone() {
        assert!(recursive_arrow(&decl("const f = (n: number): number => n + 1;")).is_none());
        assert!(recursive_arrow(&decl("const f = (n): number => f(n);")).is_none());
        assert!(recursive_arrow(&decl("let f = (n: number): number => f(n);")).is_none());
        assert!(
            recursive_arrow(&decl("const f = (n: number): number => this.k + f(n);")).is_none()
        );
        let src = "const f: (n: number, m: number) => number = (n) => f(n, n);";
        assert!(recursive_arrow(&decl(src)).is_none());
    }

    fn cyclic(src: &str) -> Vec<usize> {
        let (m, d) = velt_syntax::parse_file(FileId(0), src);
        assert!(d.is_empty(), "{d:?}");
        let mut c: Vec<usize> = calling_each_other(&m).into_iter().collect();
        c.sort_unstable();
        c
    }

    #[test]
    fn lifts_arrows_calling_each_other() {
        let (even, odd) = (
            "const even = (n: number): boolean => n === 0 || odd(n - 1);",
            "const odd = (n: number): boolean => n !== 0 && even(n - 1);",
        );
        assert_eq!(cyclic(&format!("{even}\n{odd}")), [0, 1]);
        // One result follows from the other; through a function; beside one that only calls them.
        let odd = "const odd = (n: number) => n !== 0 && even(n - 1);";
        assert_eq!(cyclic(&format!("{even}\n{odd}")), [0, 1]);
        let odd = "function odd(n: number) { return n !== 0 && even(n - 1); }";
        assert_eq!(cyclic(&format!("{even}\n{odd}")), [0]);
        // A constant with a type stays one; `even`'s result follows from it.
        let even = "const even = (n: number) => n === 0 || odd(n - 1);";
        let odd = "const odd: (n: number) => boolean = (n) => n !== 0 && even(n - 1);";
        assert_eq!(cyclic(&format!("{even}\n{odd}")), [0]);
        let user = "const both = (n: number): boolean => even(n) && odd(n);";
        assert_eq!(cyclic(&format!("{even}\n{odd}\n{user}")), [0]);
    }

    #[test]
    fn leaves_arrows_whose_results_need_each_other() {
        let even = "const even = (n: number) => n === 0 || odd(n - 1);";
        let odd = "const odd = (n: number) => n !== 0 && even(n - 1);";
        assert!(cyclic(&format!("{even}\n{odd}")).is_empty());
        // `odd` here is the parameter.
        let even = "const even = (odd: number): boolean => odd === 0;";
        let odd = "const odd = (n: number): boolean => even(n);";
        assert!(cyclic(&format!("{even}\n{odd}")).is_empty());
    }
}
