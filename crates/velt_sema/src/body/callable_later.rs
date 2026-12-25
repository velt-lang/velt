//! A function cast to a callable object type whose members an `Object.assign` gives later (#6287,
//! sigx's `createServerFn`):
//!
//! ```ts
//! const wrapper = callWith() as ServerFnCallable<unknown[], unknown>;
//! const descriptor = Object.freeze({ … });
//! return Object.assign(wrapper, { with: callWith, __sigx: descriptor, __sigxKey: "" });
//! ```
//!
//! TypeScript's value is the function, given its members in place by the `Object.assign`; a Velt
//! callable object has every member from the start (`expr::callables`). So the block is checked
//! as
//!
//! ```ts
//! const <hidden> = callWith();
//! const descriptor = Object.freeze({ … });
//! const wrapper: ServerFnCallable<unknown[], unknown> = Object.assign(<hidden>, { … });
//! return wrapper;
//! ```
//!
//! The function is still evaluated where it was; only the object is made where the members are,
//! which nothing can tell apart when no statement in between names the variable, none awaits or
//! yields (nor makes a function that does), and the members don't name it either. It is done only
//! where the call gives a plain function (`FnCx::gives_plain_function`): the cast as written
//! refuses such a block, so no program that compiles is checked another way. A closure written
//! before the declaration then uses the variable as one declared later (`forward_consts`), whose
//! type is now written. The value must be a call: a function the program names is refused as a cast
//! (`expr::callables`), and a literal's parameters may take their types from the cast. Anything
//! else is checked as written.

use std::borrow::Cow;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast::{self, ExprKind as E, StmtKind as S};
use velt_syntax::own_returns;
use velt_syntax::scope::free_in_expr;
use velt_syntax::visit::{walk_expr, walk_stmt, Visit};

use super::forward_consts::block_names;
use super::FnCx;
use crate::hir::TyKind;

impl FnCx<'_, '_> {
    /// `stmts` with each declaration of the shape of the module docs split; `stmts` itself when
    /// there is none.
    pub(super) fn callable_later<'s>(&mut self, stmts: &'s [ast::Stmt]) -> Cow<'s, [ast::Stmt]> {
        // The names an `Object.assign(name, { … })` statement gives members to: a block without
        // one, nearly every block, is left after one pass over its statements.
        let targets: FxHashSet<&str> = (stmts.iter())
            .filter_map(|s| assign_parts(s).map(|(n, _)| n))
            .collect();
        if targets.is_empty() {
            return Cow::Borrowed(stmts);
        }
        // Each split declaration's `Object.assign`, and the other way round.
        let mut assign_of_decl: FxHashMap<usize, usize> = FxHashMap::default();
        let mut decl_of_assign: FxHashMap<usize, usize> = FxHashMap::default();
        for i in 0..stmts.len() {
            let Some((name, value, ty)) = cast_decl(&stmts[i]) else {
                continue;
            };
            if !targets.contains(name) {
                continue;
            }
            if let Some(at) = self.later_assign(stmts, i, (name, value, ty)) {
                assign_of_decl.insert(i, at);
                decl_of_assign.insert(at, i);
            }
        }
        if assign_of_decl.is_empty() {
            return Cow::Borrowed(stmts);
        }
        let mut out = Vec::with_capacity(stmts.len() + assign_of_decl.len());
        for (i, s) in stmts.iter().enumerate() {
            if assign_of_decl.contains_key(&i) {
                out.push(hidden_decl(s));
                continue;
            }
            match decl_of_assign.get(&i) {
                Some(&d) => out.extend(assigned(&stmts[d], s)),
                None => out.push(s.clone()),
            }
        }
        Cow::Owned(out)
    }

    /// The position of the `Object.assign` of declaration `i` (`const name = value as ty;`),
    /// when they have the shape and the cast as written would be refused.
    fn later_assign(
        &mut self,
        stmts: &[ast::Stmt],
        i: usize,
        (name, value, ty): (&str, &ast::Expr, &ast::TypeExpr),
    ) -> Option<usize> {
        // A trial: a type with errors is reported where the cast is checked, once.
        let target = self.trial_with(|cx| cx.resolve(ty))?;
        if !self.cx.is_callable_object(target) {
            return None;
        }
        if !self.gives_plain_function(stmts, i, value) {
            return None;
        }
        let at = (i + 1..stmts.len()).find(|&k| stmt_mentions(&stmts[k], name))?;
        let (_, members) = assign_parts(&stmts[at]).filter(|(n, _)| *n == name)?;
        let quiet = !stmts[i + 1..at].iter().any(suspends);
        (quiet && !members.iter().any(|m| prop_mentions(m, name))).then_some(at)
    }

    /// Does the call `value`, cast in declaration `i` of `stmts`, give a plain
    /// function, whose cast without its members is refused as written? A call that gives another
    /// type (`map.get(k) as C`, of a `C | undefined`, or an `any`) is a cast that narrows or
    /// converts, left as written.
    ///
    /// The block's variables have no types yet, so a trial tells only for a call that names none
    /// of them. Otherwise what tells is the function called: a `const` of the block that gives a
    /// function written there (sigx's `callWith`).
    fn gives_plain_function(&mut self, stmts: &[ast::Stmt], i: usize, value: &ast::Expr) -> bool {
        let names = free_in_expr(value);
        let local = block_names(stmts);
        if !names.iter().any(|n| local.iter().any(|l| l.name == n.name)) {
            let t = self.trial_type(value);
            return t.is_some_and(|t| matches!(self.cx.ty.kind(t), TyKind::FnPtr { .. }));
        }
        let E::Call { callee, .. } = &value.kind else {
            return false;
        };
        let E::Ident(f) = &strip(callee).kind else {
            return false;
        };
        (stmts[..i].iter()).any(|s| declares_maker(s, &f.name))
    }
}

/// Does `s` declare `f` as a `const` that gives a function written there, whatever the types are:
/// `(o) => (...args) => …`, or a block that ends in a `return` and whose every `return` gives an
/// arrow? With neither its type nor its result written, which may say something else.
fn declares_maker(s: &ast::Stmt, f: &str) -> bool {
    let S::Var(v) = &s.kind else {
        return false;
    };
    let own = matches!(&v.pattern.kind, ast::PatternKind::Ident(n) if n.name == f);
    let Some(init) = v.init.as_ref().filter(|_| own && v.ty.is_none()) else {
        return false;
    };
    let E::Arrow {
        ret: None,
        is_async: false,
        body,
        ..
    } = &strip(init).kind
    else {
        return false;
    };
    let arrow = |e: &ast::Expr| matches!(strip(e).kind, E::Arrow { .. });
    match body {
        ast::ArrowBody::Expr(e) => arrow(e),
        ast::ArrowBody::Block(b) => {
            matches!(b.stmts.last(), Some(s) if matches!(s.kind, S::Return(_)))
                && (own_returns(&b.stmts).iter())
                    .all(|s| matches!(&s.kind, S::Return(Some(e)) if arrow(e)))
        }
    }
}

/// `const name = value as T;` with a call as the value (`callWith() as T`): the name, the call and
/// `T`. Not a literal, whose parameters may take their types from the cast, nor a function the
/// program names (`expr::callables` refuses a cast of one).
fn cast_decl(s: &ast::Stmt) -> Option<(&str, &ast::Expr, &ast::TypeExpr)> {
    let S::Var(v) = &s.kind else {
        return None;
    };
    if v.kind != ast::VarKind::Const || v.ty.is_some() || v.c_const || v.c_global.is_some() {
        return None;
    }
    let ast::PatternKind::Ident(name) = &v.pattern.kind else {
        return None;
    };
    let E::Cast { expr, ty } = &strip(v.init.as_ref()?).kind else {
        return None;
    };
    let value = strip(expr);
    if !matches!(value.kind, E::Call { .. }) {
        return None;
    }
    Some((name.name.as_str(), value, ty))
}

/// The variable and the members of `return Object.assign(name, { … });` or
/// `Object.assign(name, { … });`.
fn assign_parts(s: &ast::Stmt) -> Option<(&str, &[ast::ObjectProp])> {
    let e = match &s.kind {
        S::Return(Some(e)) | S::Expr(e) => strip(e),
        _ => return None,
    };
    let E::Call {
        callee,
        type_args,
        args,
        optional: false,
    } = &e.kind
    else {
        return None;
    };
    let assign = matches!(&callee.kind, E::Member { object, prop, optional: false }
        if matches!(&object.kind, E::Ident(o) if o.name == "Object") && prop.name == "assign");
    let [target, source] = &args[..] else {
        return None;
    };
    let (E::Ident(name), E::Object(members)) = (&strip(target).kind, &strip(source).kind) else {
        return None;
    };
    if !assign || !type_args.is_empty() {
        return None;
    }
    (members.iter())
        .all(|m| {
            matches!(
                m,
                ast::ObjectProp::KeyValue(..) | ast::ObjectProp::Shorthand(_)
            )
        })
        .then_some((name.name.as_str(), members.as_slice()))
}

/// `const <hidden> = value;` in place of declaration `s` (`cast_decl`).
fn hidden_decl(s: &ast::Stmt) -> ast::Stmt {
    let S::Var(v) = &s.kind else {
        unreachable!("ICE: callable_later: not a declaration");
    };
    let E::Cast { expr, .. } = &strip(v.init.as_ref().expect("ICE: callable_later: init")).kind
    else {
        unreachable!("ICE: callable_later: not a cast");
    };
    let mut d = v.clone();
    let name = hidden(v);
    d.pattern = ast::Pattern {
        id: ast::NodeId(u32::MAX),
        span: name.span,
        kind: ast::PatternKind::Ident(name),
    };
    d.init = Some((**expr).clone());
    ast::Stmt {
        kind: S::Var(d),
        span: s.span,
    }
}

/// `const name: T = Object.assign(<hidden>, { … });` for the `Object.assign` statement `s` of
/// declaration `decl`, followed by `return name;` when `s` returned it.
fn assigned(decl: &ast::Stmt, s: &ast::Stmt) -> Vec<ast::Stmt> {
    let S::Var(v) = &decl.kind else {
        unreachable!("ICE: callable_later: not a declaration");
    };
    let E::Cast { ty, .. } = &strip(v.init.as_ref().expect("ICE: callable_later: init")).kind
    else {
        unreachable!("ICE: callable_later: not a cast");
    };
    let (returned, call) = match &s.kind {
        S::Return(Some(e)) => (true, strip(e)),
        S::Expr(e) => (false, strip(e)),
        _ => unreachable!("ICE: callable_later: not an Object.assign"),
    };
    let mut call = call.clone();
    if let E::Call { args, .. } = &mut call.kind {
        let span = args[0].span;
        args[0] = ast::Expr {
            kind: E::Ident(ast::Ident {
                name: hidden(v).name,
                span,
            }),
            ..args[0].clone()
        };
    }
    let mut d = v.clone();
    d.ty = Some((**ty).clone());
    d.init = Some(call);
    d.span = s.span;
    let mut out = vec![ast::Stmt {
        kind: S::Var(d),
        span: s.span,
    }];
    if returned {
        let ast::PatternKind::Ident(name) = &v.pattern.kind else {
            unreachable!("ICE: callable_later: not a name");
        };
        let read = ast::Expr {
            kind: E::Ident(name.clone()),
            ..out_expr(s)
        };
        out.push(ast::Stmt {
            kind: S::Return(Some(read)),
            span: s.span,
        });
    }
    out
}

/// The returned expression of `s`, for its id and span.
fn out_expr(s: &ast::Stmt) -> ast::Expr {
    match &s.kind {
        S::Return(Some(e)) => e.clone(),
        _ => unreachable!("ICE: callable_later: not a return"),
    }
}

/// The hidden variable holding the function of declaration `v`, at the call that made it (a span
/// of its own: a variable's span is its name in the tables of `forward_consts`).
fn hidden(v: &ast::VarDecl) -> ast::Ident {
    let span = match v.init.as_ref().map(|e| &strip(e).kind) {
        Some(E::Cast { expr, .. }) => strip(expr).span,
        _ => v.span,
    };
    ast::Ident {
        name: format!("#fn{}", span.lo),
        span,
    }
}

fn strip(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        E::Paren(x) => strip(x),
        _ => e,
    }
}

/// Does statement `s` name `name` anywhere (in its closures too)?
fn stmt_mentions(s: &ast::Stmt, name: &str) -> bool {
    let mut f = Names::new(name);
    walk_stmt(s, &mut f);
    f.found
}

/// Does member `m` name `name`?
fn prop_mentions(m: &ast::ObjectProp, name: &str) -> bool {
    match m {
        ast::ObjectProp::KeyValue(_, e) => {
            let mut f = Names::new(name);
            walk_expr(e, &mut f);
            f.found
        }
        ast::ObjectProp::Shorthand(i) => i.name == name,
        _ => true,
    }
}

/// Does `s` await or yield anywhere, also in a function it makes (which keeps the check
/// simple: such a function may run before the members are given)?
fn suspends(s: &ast::Stmt) -> bool {
    let mut f = Names::new("");
    walk_stmt(s, &mut f);
    f.suspends
}

/// The names and suspensions a walk finds.
struct Names<'n> {
    name: &'n str,
    found: bool,
    suspends: bool,
}

impl<'n> Names<'n> {
    fn new(name: &'n str) -> Self {
        Names {
            name,
            found: false,
            suspends: false,
        }
    }
}

impl<'a> Visit<'a> for Names<'_> {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(i) if !self.name.is_empty() && i.name == self.name => self.found = true,
            E::Await(_) | E::Yield { .. } => self.suspends = true,
            _ => {}
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        let awaits = match &s.kind {
            S::ForOf { is_await, .. } => *is_await,
            S::Var(v) => v.kind == ast::VarKind::AwaitUsing,
            _ => false,
        };
        self.suspends |= awaits;
    }
}
