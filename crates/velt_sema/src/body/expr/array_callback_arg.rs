//! The array parameter of an array method's callback (#1441): Node passes the array the method
//! was called on after the element and its index (`xs.map((x, i, arr) => …)`, the fourth argument
//! of `reduce` and `reduceRight`, after the accumulator), and a typed array, a `Map` or a `Set` the
//! same way (`map.forEach((value, key, map) => …)`; a `Set` gives the value twice). The standard
//! library's callbacks take no such parameter, so an arrow that declares it is checked without it,
//! the parameter declared at the start of its body as the array itself:
//! `xs.map((x, i) => { const arr = xs; … })`; a function value that takes it is called from an
//! arrow that passes it (`xs.map(show)`: `xs.map((#a0, #a1) => show(#a0, #a1, xs))`). An array
//! that is no variable, that a closure may assign, or whose name a parameter has, is evaluated
//! once, first, into a hidden local the parameter names, as the call's receiver.
//!
//! A rest parameter holds the arguments from its place on, the array among them (#6506):
//! `xs.map((x, ...r) => …)` is `xs.map((x, #a1) => { const r = [#a1, xs]; … })`, a tuple as in
//! TypeScript, or of the type written for it.

use velt_common::Span;
use velt_syntax::ast;

use super::assign_paths::is_pure_place;
use super::callback::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

/// The methods whose callback takes the array third (after the element and its index).
const THIRD: [&str; 10] = [
    "map",
    "filter",
    "forEach",
    "some",
    "every",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flatMap",
];

/// The methods whose callback takes the array fourth (after the accumulator).
const FOURTH: [&str; 2] = ["reduce", "reduceRight"];

/// JavaScript's arguments of a callback.
#[derive(Clone, Copy)]
struct Passed {
    /// How many std's callback takes.
    std: usize,
    /// The place of the array, the last of JavaScript's.
    array: usize,
    /// How many of JavaScript's a function value takes.
    given: usize,
}

impl FnCx<'_, '_> {
    /// `recv.m((…, arr) => body, …)` on an array whose callback declares the array parameter:
    /// the call with the arrow rewritten as the module docs say, `None` for another call.
    pub(super) fn array_param_callback(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return None;
        };
        let at = match prop.name.as_str() {
            m if THIRD.contains(&m) => 2,
            m if FOURTH.contains(&m) => 3,
            _ => return None,
        };
        let (first, rest) = args.split_first()?;
        let mut given = at + 1;
        let rewrite: fn(&ast::Expr, Passed, &ast::Expr) -> ast::Expr = match &first.kind {
            ast::ExprKind::Arrow { params, .. } => {
                let last = params.last()?;
                // A `Set`'s second argument is its value again, which std doesn't pass either.
                let mut twice = || {
                    let set = self.peek_ty(object).is_some_and(|t| self.is_std_set(t));
                    set && prop.name == "forEach" && params.len() == 2
                };
                let more = last.rest || params.len() == at + 1 || twice();
                if !more || params.len() > at + 1 || last.default.is_some() {
                    return None;
                }
                with_array_param
            }
            _ => {
                // One that a call or an index gives (`xs.map(wrap(f))`).
                let made = matches!(
                    super::method_value::strip_parens(first).kind,
                    ast::ExprKind::Call { .. }
                        | ast::ExprKind::Index { .. }
                        | ast::ExprKind::Cond { .. }
                        | ast::ExprKind::NonNull(_)
                ) && !self.cx.scopes[self.module].is_std;
                let t = match made {
                    true => self.remembered_type(first)?,
                    false => self.peek_ty(first)?,
                };
                let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(t) else {
                    return None;
                };
                // `(...a) => …` takes every argument.
                let (n, rest) = (params.len(), *rest);
                let twice = n == 2
                    && prop.name == "forEach"
                    && self.peek_ty(object).is_some_and(|t| self.is_std_set(t));
                if n > at + 1 || (n < at + 1 && !rest && !twice) {
                    return None;
                }
                given = if rest { at + 1 } else { n };
                if made {
                    return self.made_callback(callee, type_args, args, exp, span);
                }
                passing_array
            }
        };
        if is_pure_place(object) {
            let t = self.peek_ty(object)?;
            let passed = self.passes_array(t, &prop.name, (at, given), first)?;
            let held = match &first.kind {
                ast::ExprKind::Arrow { params, body, .. } => {
                    self.collection_may_change(object, params)
                        && !self.plain_sum_over_field(object, t, params, body)
                }
                // A function value that is given the set or map may change it: the walk is on
                // another reference to it.
                _ => {
                    self.is_std_set(t)
                        || self.is_std_map(t)
                        || self.collection_may_change(object, &[])
                }
            };
            if !held {
                let arrow = rewrite(first, passed, object);
                let call = self.call_with(callee, object, prop, type_args, arrow, rest, exp, span);
                return Some(call);
            }
            let array = self.expr(object, None, Want::Borrow);
            let array = self.share_if_place(array);
            let walked = |cx: &mut Self, given: &ast::Expr, v: &ast::Expr| {
                let arrow = rewrite(first, passed, given);
                cx.call_with(callee, v, prop, type_args, arrow, rest, exp, span)
            };
            return Some(self.with_temp("#array", array, object.span, span, |cx, v| {
                if matches!(first.kind, ast::ExprKind::Arrow { .. }) {
                    return walked(cx, v, v);
                }
                let given = cx.expr(v, None, Want::Borrow);
                let given = cx.share_if_place(given);
                cx.with_temp("#given", given, object.span, span, |cx, given| {
                    walked(cx, given, v)
                })
            }));
        }
        let recv = self.expr(object, None, Want::Move);
        let passed = self.passes_array(recv.ty, &prop.name, (at, given), first);
        Some(self.with_temp("#array", recv, object.span, span, |cx, v| {
            let arrow = match passed {
                Some(passed) => rewrite(first, passed, v),
                None => first.clone(),
            };
            cx.call_with(callee, v, prop, type_args, arrow, rest, exp, span)
        }))
    }

    /// Can `array`, read in the body of a callback with the parameters `params`, be something else
    /// than the collection the method was called on? A parameter may have its name, and a
    /// variable that a closure assigns, a field or an element may change while the method runs.
    fn collection_may_change(&mut self, array: &ast::Expr, params: &[ast::ArrowParam]) -> bool {
        let ast::ExprKind::Ident(name) = &super::method_value::strip_parens(array).kind else {
            return true;
        };
        let hidden = |p: &ast::ArrowParam| p.pattern.is_some() || p.name.name == name.name;
        params.iter().any(hidden) || self.closures_may_assign(&name.name)
    }

    /// Is `array` (of type `t`) a field of primitives, and `body` arithmetic on the parameters
    /// `params` alone (`(s, x, i, all) => s + x + all.length`)? Nothing runs then that could give
    /// the field another value while the method walks it, and a second reference to the array
    /// would cost more than such a body.
    fn plain_sum_over_field(
        &mut self,
        array: &ast::Expr,
        t: TyId,
        params: &[ast::ArrowParam],
        body: &ast::ArrowBody,
    ) -> bool {
        let (ast::ExprKind::Member { object, prop, .. }, ast::ArrowBody::Expr(body)) =
            (&array.kind, body)
        else {
            return false;
        };
        let names = |n: &str| params.iter().any(|p| p.name.name == n);
        let root = match &object.kind {
            ast::ExprKind::This => true,
            ast::ExprKind::Ident(o) => !names(&o.name),
            _ => false,
        };
        let plain = (params.iter()).all(|p| p.pattern.is_none() && p.default.is_none() && !p.rest);
        let elem = self.cx.ty.array_elem(t);
        root && plain
            && elem.is_some_and(|e| self.is_primitive(e))
            && arithmetic(body, &names)
            && !self.is_getter_member(object, prop)
    }

    /// `recv.m(f, …)` with a function `f` that an expression makes, once, after the receiver: the
    /// call with `f` in a hidden variable. `None` where the receiver is none of those that pass it
    /// more than std does.
    fn made_callback(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member { object, prop, .. } = &callee.kind else {
            return None;
        };
        let t = match is_pure_place(object) {
            true => self.peek_ty(object)?,
            false => self.remembered_type(object)?,
        };
        self.passes_array(t, &prop.name, (2, 3), &args[0])?;
        let with_fn = |cx: &mut Self, object: &ast::Expr| {
            let f = cx.expr(&args[0], None, Want::Move);
            cx.with_temp("#fn", f, args[0].span, span, |cx, f| {
                let mut args = args.to_vec();
                args[0] = f.clone();
                let (first, rest) = args.split_first().expect("ICE: a callback");
                let first = first.clone();
                cx.call_with(callee, object, prop, type_args, first, rest, exp, span)
            })
        };
        if is_pure_place(object) {
            return Some(with_fn(self, object));
        }
        let recv = self.expr(object, None, Want::Move);
        Some(self.with_temp("#array", recv, object.span, span, with_fn))
    }

    /// What std passes the callback `f` of method `name` of a `t`, where JavaScript passes the
    /// value itself as argument `at` and `f` takes more than std gives; `None` for another type.
    fn passes_array(
        &self,
        t: TyId,
        name: &str,
        (at, given): (usize, usize),
        f: &ast::Expr,
    ) -> Option<Passed> {
        let array = self.cx.ty.array_elem(t).is_some() || self.typed_array_receiver(t);
        let map = name == "forEach" && self.is_std_map(t);
        let set = name == "forEach" && self.is_std_set(t);
        let passed = Passed {
            std: if set { 1 } else { at },
            array: at,
            given,
        };
        let takes = match &f.kind {
            ast::ExprKind::Arrow { params, .. } if !params.last().is_some_and(|p| p.rest) => {
                params.len()
            }
            _ => at + 1,
        };
        ((array || map || set) && takes > passed.std).then_some(passed)
    }

    /// The call `object.prop(arrow, ...rest)`.
    #[allow(clippy::too_many_arguments)]
    fn call_with(
        &mut self,
        callee: &ast::Expr,
        object: &ast::Expr,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        arrow: ast::Expr,
        rest: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let callee = ast::Expr {
            kind: ast::ExprKind::Member {
                object: Box::new(object.clone()),
                prop: prop.clone(),
                optional: false,
            },
            ..callee.clone()
        };
        let args: Vec<ast::Expr> = std::iter::once(arrow).chain(rest.iter().cloned()).collect();
        self.call(&callee, type_args, &args, false, exp, span)
    }
}

/// The arrow `arrow` with the parameters std passes; its body declares the others first: the array,
/// and a rest parameter (module docs).
fn with_array_param(arrow: &ast::Expr, passed: Passed, whole: &ast::Expr) -> ast::Expr {
    let mut arrow = arrow.clone();
    let at_span = arrow.span;
    let ast::ExprKind::Arrow { params, body, .. } = &mut arrow.kind else {
        return arrow;
    };
    let params = params.as_mut_vec();
    let mut decls = vec![];
    let rest = params.pop_if(|p| p.rest);
    // The parameters by name, for a rest parameter and a `Set`'s second one: one that is a pattern
    // is taken apart in the body then.
    let own: Vec<ast::ArrowParam> = std::mem::take(params);
    let own_count = own.len();
    let renames = rest.is_some() || own_count.min(passed.array) > passed.std;
    let mut late = vec![];
    for (k, p) in own.into_iter().enumerate() {
        if k < passed.std && (p.pattern.is_none() || !renames) {
            params.push(p);
        } else {
            if k < passed.std {
                params.push(plain_param(k, p.name.span));
            }
            late.push((k, p));
        }
    }
    if rest.is_some() {
        for k in params.len()..passed.std {
            params.push(plain_param(k, at_span));
        }
    }
    let names: Vec<ast::Ident> = params.iter().map(|p| p.name.clone()).collect();
    // JavaScript's argument `k`: std's, the array, or a `Set`'s value again.
    let arg = |k: usize, span: Span| match k {
        k if k == passed.array => synth(whole.kind.clone(), span),
        k => synth(
            ast::ExprKind::Ident(ast::Ident {
                span,
                ..names[k.min(passed.std - 1)].clone()
            }),
            span,
        ),
    };
    if let Some(p) = rest {
        let span = p.name.span;
        let values: Vec<ast::Expr> = (own_count..=passed.array).map(|k| arg(k, span)).collect();
        // `[#a0, #a1, #array] as [typeof #a0, typeof #a1, typeof #array]`: a tuple.
        let whole = ast::Ident {
            name: "#whole".into(),
            span,
        };
        let mut elems = values;
        let init = match &p.ty {
            Some(_) => synth(ast::ExprKind::Array(elems), span),
            None => {
                if let Some(last) = elems.last_mut() {
                    let value =
                        std::mem::replace(last, synth(ast::ExprKind::Ident(whole.clone()), span));
                    decls.push(declared(whole.clone(), None, None, value, span));
                }
                let types = (elems.iter())
                    .filter_map(|e| match &e.kind {
                        ast::ExprKind::Ident(i) => Some(ast::TypeExpr {
                            kind: ast::TypeExprKind::Query(vec![i.clone()]),
                            span,
                        }),
                        _ => None,
                    })
                    .collect();
                let ty = ast::TypeExpr {
                    kind: ast::TypeExprKind::Tuple {
                        elems: types,
                        readonly: false,
                    },
                    span,
                };
                let expr = Box::new(synth(ast::ExprKind::Array(elems), span));
                synth(
                    ast::ExprKind::Cast {
                        expr,
                        ty: Box::new(ty),
                    },
                    span,
                )
            }
        };
        decls.push(declared(
            p.name,
            p.pattern.map(|p| *p),
            p.ty.map(|t| *t),
            init,
            span,
        ));
    }
    for (k, p) in late {
        let span = p.name.span;
        decls.push(declared(
            p.name,
            p.pattern.map(|p| *p),
            p.ty.map(|t| *t),
            arg(k, span),
            span,
        ));
    }
    let block = match std::mem::replace(body, ast::ArrowBody::Block(Box::new(empty(at_span)))) {
        // In a block of its own, where the body may declare the array's name again.
        ast::ArrowBody::Block(b) => {
            let span = b.span;
            decls.push(ast::Stmt {
                kind: ast::StmtKind::Block(*b),
                span,
            });
            ast::Block { stmts: decls, span }
        }
        ast::ArrowBody::Expr(e) => {
            let span = e.span;
            decls.push(ast::Stmt {
                kind: ast::StmtKind::Return(Some(*e)),
                span,
            });
            ast::Block { stmts: decls, span }
        }
    };
    *body = ast::ArrowBody::Block(Box::new(block));
    arrow
}

/// Does `e` only compute with numbers written there, the variables `names` and their `length`?
fn arithmetic(e: &ast::Expr, names: &dyn Fn(&str) -> bool) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(_) => true,
        ast::ExprKind::Ident(i) => names(&i.name),
        ast::ExprKind::Paren(e) => arithmetic(e, names),
        ast::ExprKind::Binary { lhs, rhs, .. } => arithmetic(lhs, names) && arithmetic(rhs, names),
        ast::ExprKind::Member { object, prop, .. } => {
            prop.name == "length"
                && matches!(&object.kind, ast::ExprKind::Ident(i) if names(&i.name))
        }
        _ => false,
    }
}

/// The parameter `#a<k>`.
fn plain_param(k: usize, span: Span) -> ast::ArrowParam {
    ast::ArrowParam {
        name: ast::Ident {
            name: format!("#a{k}"),
            span,
        },
        pattern: None,
        ty: None,
        default: None,
        optional: false,
        rest: false,
    }
}

/// `const name: ty = init;`, or of `pattern`.
fn declared(
    name: ast::Ident,
    pattern: Option<ast::Pattern>,
    ty: Option<ast::TypeExpr>,
    init: ast::Expr,
    span: Span,
) -> ast::Stmt {
    let pattern = pattern.unwrap_or(ast::Pattern {
        id: ast::NodeId(u32::MAX),
        span: name.span,
        kind: ast::PatternKind::Ident(name),
    });
    ast::Stmt {
        kind: ast::StmtKind::Var(Box::new(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern,
            ty: ty.map(Box::new),
            init: Some(init),
            span,
            c_const: false,
            c_global: None,
        })),
        span,
    }
}

/// The arrow `(#a0, …) => f(#a0, …, array)` with std's parameters, of the function value `f`; a
/// `Set`'s value is passed twice.
fn passing_array(f: &ast::Expr, passed: Passed, array: &ast::Expr) -> ast::Expr {
    let span = f.span;
    let params: Vec<ast::ArrowParam> = (0..passed.std).map(|k| plain_param(k, span)).collect();
    let mut args: Vec<ast::Expr> = (0..passed.array)
        .map(|k| {
            let name = params[k.min(passed.std - 1)].name.clone();
            synth(ast::ExprKind::Ident(name), span)
        })
        .collect();
    args.push(synth(array.kind.clone(), span));
    args.truncate(passed.given);
    let call = synth(
        ast::ExprKind::Call {
            callee: Box::new(f.clone()),
            type_args: vec![],
            args,
            optional: false,
        },
        span,
    );
    synth(
        ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: params.into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(call)),
            is_async: false,
        },
        span,
    )
}

fn empty(span: Span) -> ast::Block {
    ast::Block {
        stmts: vec![],
        span,
    }
}
