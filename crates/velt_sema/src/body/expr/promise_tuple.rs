//! `Promise.all([x0, …, xn])` over elements of different value types, or with values that are
//! no promises (#754): the tuple form TypeScript gives it, `Promise<[V0, …, Vn], E0 | … | En>`;
//! `Promise.allSettled` the tuple `[PromiseSettledResult<V0, E>, …]` (`E` the elements' errors);
//! `Promise.race` of such elements `Promise<V0 | … | Vn, E0 | … | En>`, and `Promise.any`
//! `Promise<V0 | … | Vn, AggregateError>`.
//! Element `i` of type `Promise<Vi, Ei>` gives `Vi`; any other value `x` is `Promise.resolve(x)`,
//! as `PerformPromiseAll` takes it; a `Promise<void>` gives `undefined`, its value in Node.
//!
//! The elements share the intrinsic of the array form through one slot type, the union `U` of
//! their value types: each is converted to a `Promise<U, E>` and the result `U[]` back to the
//! tuple, each element asserted to its own type. Both conversions are `promiseConvert`'s (the same
//! promise in JS, no microtask of their own: `coerce_generic`), so the call settles as Node's.
//! The tuple form applies only where the array form fails: a literal the array form takes
//! (promises of one value type, or of types it joins: `Promise<A | null>` with `Promise<A>`)
//! keeps its `T[]`.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

/// The names the synthesized code gives its types (`TyEnv::locals`): no source can write them.
fn value_name(i: usize) -> String {
    format!("<all value {i}>")
}
const ERROR_NAME: &str = "<all error>";
fn error_name(i: usize) -> String {
    format!("<all error {i}>")
}

/// The type arguments of a promise (or of how one settled) of `value`: its errors too, where types
/// name them (`throws::common`).
fn with_error(value: ast::TypeExpr, error: ast::TypeExpr) -> Vec<ast::TypeExpr> {
    match crate::throws::common::common().types {
        true => vec![value],
        false => vec![value, error],
    }
}

/// The names of the temporaries holding a tuple's elements (`promise_all_of_tuple`).
const TUPLE_ITEM: &str = "<all tuple item ";

/// Is `e` one of those temporaries?
fn is_tuple_item(e: &ast::Expr) -> bool {
    matches!(&e.kind, ast::ExprKind::Ident(x) if x.name.starts_with(TUPLE_ITEM))
}

impl FnCx<'_, '_> {
    /// `Promise.<method>(args)` (`all`, `allSettled`, `race`, `any`) in the tuple form, when
    /// `args` is one array literal without spreads
    /// whose elements the array form can't take (different value types, or values that are no
    /// promises) and no array is expected. `None`: the array form checks the call.
    pub(super) fn promise_all_tuple(
        &mut self,
        method: &str,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let [arg] = args else { return None };
        let lit = super::object_builtins::strip_parens(arg);
        let ast::ExprKind::Array(elems) = &lit.kind else {
            return None;
        };
        if elems.is_empty()
            || elems
                .iter()
                .any(|e| matches!(e.kind, ast::ExprKind::Spread(_)))
        {
            return None;
        }
        // An array expected (`const xs: number[] = await Promise.all([…])`) keeps the array form.
        if let Some(e) = exp {
            let core = self.cx.ty.promise_payload(e).unwrap_or(e);
            if matches!(self.cx.ty.kind(core), TyKind::Array(_)) {
                return None;
            }
        }
        // The array form first: a call it takes keeps its `T[]`, as on main.
        if self.array_form_trial == Some(arg.span) {
            return None;
        }
        // The values of a tuple (`promise_all_of_tuple`) have a tuple's types.
        let of_tuple = is_tuple_item(&elems[0]);
        // Inside a remembered trial, a call whose tuple form was checked is not checked again
        // (nor the levels inside it): its type, on a placeholder the trial's rollback drops.
        let key = (arg.span, self.named_local_types(arg));
        if self.memo_trials > 0 {
            if let Some(&ty) = self.tuple_trials.get(&key) {
                let mut h = self.error_expr(span);
                h.ty = ty;
                return Some(h);
            }
        }
        // Every trial here is remembered (`trial_memo.rs`): a nested `Promise.all` is tried once
        // per level, not once per try of each level around it. The expected types only key the
        // answers apart (`T[][]` and `T[][][]` of the error type: no source expects those).
        let error = self.cx.ty.error;
        let (array_key, resolve_key) = {
            let a = self.cx.ty.array(error);
            let aa = self.cx.ty.array(a);
            (aa, self.cx.ty.array(aa))
        };
        let outer = self.array_form_trial.replace(arg.span);
        let call = promise_call(method, arg);
        let array_form = (!of_tuple)
            .then(|| {
                self.remembered_trial(arg, array_key, |lw| lw.expr(&call, None, Want::Borrow).ty)
            })
            .flatten();
        self.array_form_trial = outer;
        if array_form.is_some() {
            return None;
        }
        // Each element's value and error type, checked on its own (rolled back).
        // Another value is `Promise.resolve(x)`'s (a `T | Promise<T>` gives a `T`, as `Awaited`).
        let mut parts: Vec<(TyId, TyId, bool)> = vec![];
        for e in elems {
            let t = self.remembered_type(e)?;
            if let TyKind::Promise(v, err) = *self.cx.ty.kind(t) {
                parts.push((v, err, true));
                continue;
            }
            let call = promise_call("resolve", e);
            let resolved =
                self.remembered_trial(e, resolve_key, |lw| lw.expr(&call, None, Want::Borrow).ty)?;
            let TyKind::Promise(v, err) = *self.cx.ty.kind(resolved) else {
                return None;
            };
            parts.push((self.cx.widened(v), err, false));
        }
        // Promises of one value type (a `Promise<never>`, `Promise.reject(e)`, fits any): the
        // array form.
        let mut values = parts
            .iter()
            .filter(|p| !self.cx.ty.is_bottom(p.0))
            .map(|p| p.0);
        let first = values.next();
        if !of_tuple && parts.iter().all(|p| p.2) && values.all(|v| Some(v) == first) {
            return None;
        }
        let unit = self.cx.ty.unit;
        let undefined = self.cx.ty.undefined();
        let errs: Vec<TyId> = parts.iter().map(|p| p.1).collect();
        let err = match errs.iter().all(|e| *e == self.cx.ty.never) {
            true => self.cx.ty.never,
            false => self.cx.error_union(&errs)?,
        };
        let marks = self.env.locals.len();
        for (i, &(v, e, _)) in parts.iter().enumerate() {
            let v = if v == unit { undefined } else { v };
            self.env.locals.push((value_name(i), v));
            self.env.locals.push((error_name(i), e));
        }
        self.env.locals.push((ERROR_NAME.into(), err));
        let diags = self.cx.diags.len();
        let h = self.tuple_with_temps(method, elems, &parts, vec![], span);
        self.env.locals.truncate(marks);
        if self.cx.diags.len() == diags && !self.cx.ty.has_error(h.ty) {
            self.tuple_trials.insert(key, h.ty);
        }
        Some(h)
    }

    /// `Promise.<method>(pair)` of a tuple that is no literal: the call over the literal of its
    /// elements, each read once, in order, as JavaScript's iterator reads them. `None`: another
    /// argument.
    pub(super) fn promise_all_of_tuple(
        &mut self,
        method: &str,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let [arg] = args else { return None };
        if matches!(
            super::object_builtins::strip_parens(arg).kind,
            ast::ExprKind::Array(_) | ast::ExprKind::Spread(_)
        ) {
            return None;
        }
        let t = self.remembered_type(arg)?;
        let TyKind::Tuple(ts) = self.cx.ty.kind(t) else {
            return None;
        };
        let n = ts.len();
        if n == 0 {
            return None;
        }
        let tuple = self.expr(arg, None, Want::Borrow);
        let tuple = self.share_if_place(tuple);
        Some(
            self.with_temp("<all tuple>", tuple, arg.span, span, |s, tuple| {
                s.tuple_items(method, (tuple, n), vec![], exp, span)
            }),
        )
    }

    /// The elements of `tuple` (its length beside it) from `items.len()` on, each read into a
    /// temporary, then `Promise.<method>([…])` over them.
    fn tuple_items(
        &mut self,
        method: &str,
        (tuple, n): (&ast::Expr, usize),
        items: Vec<ast::Expr>,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let (k, at) = (items.len(), tuple.span);
        let syn = |kind| super::callback::synth(kind, at);
        if k == n {
            let call = promise_call(method, &syn(ast::ExprKind::Array(items)));
            let call = super::callback::synth(call.kind, span);
            return self.expr(&call, exp, Want::Move);
        }
        let read = syn(ast::ExprKind::Index {
            object: Box::new(tuple.clone()),
            more: vec![],
            index: Box::new(syn(ast::ExprKind::Lit(ast::Lit::Int {
                value: velt_common::U128::new(k as u128),
                suffix: None,
            }))),
            optional: false,
        });
        let h = self.expr(&read, None, Want::Move);
        self.with_temp(&format!("{TUPLE_ITEM}{k}>"), h, at, span, |s, p| {
            let mut items = items;
            items.push(p.clone());
            s.tuple_items(method, (tuple, n), items, exp, span)
        })
    }

    /// `Promise.<method>(xs)` of an array or another iterable whose elements are no promises, or
    /// may be promises among other values, or missing (`(Promise<T> | undefined)[]`): over
    /// `xs.map((x) => Promise.resolve(x))` (`[...xs]` for an iterable), as
    /// JavaScript takes each element (a promise is itself there). `None`: another argument.
    pub(super) fn promise_all_values(
        &mut self,
        method: &str,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let [arg] = args else { return None };
        // A literal's call is tried as an array first (`promise_all_tuple`).
        if matches!(arg.kind, ast::ExprKind::Spread(_)) || self.array_form_trial == Some(arg.span) {
            return None;
        }
        let at = arg.span;
        let syn = |kind| super::callback::synth(kind, at);
        let t = self.remembered_type(arg)?;
        let (xs, elem) = match self.cx.ty.array_elem(t) {
            Some(elem) => (arg.clone(), elem),
            None => {
                let spread = syn(ast::ExprKind::Spread(Box::new(arg.clone())));
                let xs = syn(ast::ExprKind::Array(vec![spread]));
                // Its span is `xs`'s: the expected type keys its answer apart.
                let key = self.cx.ty.array(self.cx.ty.error);
                let t = self.remembered_trial(&xs, key, |s| s.expr(&xs, None, Want::Move).ty)?;
                let elem = self.cx.ty.array_elem(t)?;
                (xs, elem)
            }
        };
        let core = self.present_payload(elem).unwrap_or(elem);
        let members = self.cx.union_members(core).unwrap_or_else(|| vec![core]);
        let promises = members
            .iter()
            .any(|m| self.cx.ty.promise_payload(*m).is_some());
        // What a type parameter's or a dynamic value holds may be a promise.
        let plain = !members
            .iter()
            .any(|m| self.cx.has_type_params(*m) || self.cx.dynamic(*m).is_some());
        if !(promises || plain) || self.cx.ty.promise_payload(elem).is_some() {
            return None;
        }
        let ident = |name: &str| ast::Ident {
            name: name.into(),
            span: at,
        };
        let item = "<all item>";
        let read = syn(ast::ExprKind::Ident(ident(item)));
        let arrow = syn(ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![ast::ArrowParam {
                name: ident(item),
                pattern: None,
                ty: None,
                default: None,
                optional: false,
                rest: false,
            }]
            .into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(promise_call("resolve", &read))),
            is_async: false,
        });
        let map = syn(ast::ExprKind::Member {
            object: Box::new(xs),
            prop: ident("map"),
            optional: false,
        });
        let promises = syn(ast::ExprKind::Call {
            callee: Box::new(map),
            type_args: vec![],
            args: vec![arrow],
            optional: false,
        });
        let call = super::callback::synth(promise_call(method, &promises).kind, span);
        // Its argument has the span of `xs`, whose remembered type is another.
        let outer = self.array_form_trial.replace(arg.span);
        let h = self.expr(&call, exp, Want::Move);
        self.array_form_trial = outer;
        Some(h)
    }

    /// The elements from `bound.len()` on, each checked into a temporary in order (as the array
    /// literal evaluates them), then the call over the temporaries: an element is checked on its
    /// own, not against the slot's type.
    fn tuple_with_temps(
        &mut self,
        method: &str,
        elems: &[ast::Expr],
        parts: &[(TyId, TyId, bool)],
        bound: Vec<ast::Expr>,
        span: Span,
    ) -> hir::Expr {
        let k = bound.len();
        let Some(e) = elems.get(k) else {
            let call = self.tuple_all_ast(method, &bound, parts, span);
            return self.expr(&call, None, Want::Move);
        };
        let h = self.expr(e, None, Want::Move);
        let at = e.span;
        self.with_temp(&format!("<all item {k}>"), h, at, span, |s, p| {
            let mut bound = bound;
            bound.push(p.clone());
            s.tuple_with_temps(method, elems, parts, bound, span)
        })
    }

    /// `Promise.all([c0, …] as Promise<V0 | … , E>[]).<convert>((a) => [a[0] as V0, …])`, with
    /// `ci` element `i` as a promise of its value (`Promise.resolve(x)`, or a `Promise<void>`
    /// converted to one of `undefined`).
    fn tuple_all_ast(
        &mut self,
        method: &str,
        elems: &[ast::Expr],
        parts: &[(TyId, TyId, bool)],
        span: Span,
    ) -> ast::Expr {
        let syn = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span,
        };
        let ident = |name: &str| ast::Ident {
            name: name.into(),
            span,
        };
        let named = |name: &str| ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ident(name)],
                args: vec![],
            },
            span,
        };
        let member = |object: ast::Expr, prop: &str| {
            syn(ast::ExprKind::Member {
                object: Box::new(object),
                prop: ident(prop),
                optional: false,
            })
        };
        let call = |callee: ast::Expr, args: Vec<ast::Expr>| {
            syn(ast::ExprKind::Call {
                callee: Box::new(callee),
                type_args: vec![],
                args,
                optional: false,
            })
        };
        let unit = self.cx.ty.unit;
        let converted: Vec<ast::Expr> = (elems.iter().zip(parts))
            .enumerate()
            .map(|(i, (e, &(v, _, promise)))| match (promise, v == unit) {
                // Checked as its own promise type first (no hint of the slot's union).
                (false, false) => syn(ast::ExprKind::Cast {
                    expr: Box::new(promise_call("resolve", e)),
                    ty: Box::new(ast::TypeExpr {
                        kind: ast::TypeExprKind::Named {
                            path: vec![ident("Promise")],
                            args: with_error(named(&value_name(i)), named(&error_name(i))),
                        },
                        span,
                    }),
                }),
                // `undefined` for a `Promise<void>`'s value, through the conversion.
                (_, true) => {
                    let e = match promise {
                        true => e.clone(),
                        false => promise_call("resolve", e),
                    };
                    let arrow = syn(ast::ExprKind::Arrow {
                        type_params: vec![].into(),
                        params: vec![].into(),
                        ret: Some(Box::new(named(&value_name(i)))),
                        throws: None,
                        body: ast::ArrowBody::Expr(Box::new(syn(ast::ExprKind::Lit(
                            ast::Lit::Undefined,
                        )))),
                        is_async: false,
                    });
                    call(member(e, super::promise_then::CONVERT_THEN), vec![arrow])
                }
                (true, false) => e.clone(),
            })
            .collect();
        let union = ast::TypeExpr {
            kind: ast::TypeExprKind::Union(
                (0..parts.len()).map(|i| named(&value_name(i))).collect(),
            ),
            span,
        };
        let slot = ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ident("Promise")],
                args: with_error(union.clone(), named(ERROR_NAME)),
            },
            span,
        };
        let slots = syn(ast::ExprKind::Cast {
            expr: Box::new(syn(ast::ExprKind::Array(converted))),
            ty: Box::new(ast::TypeExpr {
                kind: ast::TypeExprKind::Array(Box::new(slot)),
                span,
            }),
        });
        // `Promise.race` and `Promise.any`: the slot type is the result's value.
        let all = call(
            member(syn(ast::ExprKind::Ident(ident("Promise"))), method),
            vec![slots],
        );
        if matches!(method, "race" | "any") {
            return all;
        }
        // With both nothings in the slot's union, a value that has none is asserted to be there
        // first: no cast goes from such a union to a member.
        let nothings: Vec<_> = (parts.iter()).map(|p| self.cx.ty.nothing_of(p.0)).collect();
        let both = (nothings.iter().flatten().copied())
            .reduce(|a, b| a.join(b))
            .is_some_and(|n| n == hir::Nothing::Both);
        let present = |i: usize, read: ast::Expr| match both && nothings[i].is_none() {
            true => syn(ast::ExprKind::NonNull(Box::new(read))),
            false => read,
        };
        let a = ident("<all values>");
        // A `Promise<void>`'s value is `undefined`; a type of one value alone is that value.
        let (null, undefined) = (self.cx.ty.null_alone(), self.cx.ty.undefined());
        let only = |i: usize| match parts[i].0 {
            v if v == unit || v == undefined => Some(syn(ast::ExprKind::Lit(ast::Lit::Undefined))),
            v if v == null => Some(syn(ast::ExprKind::Lit(ast::Lit::Null))),
            _ => None,
        };
        let settled = method == "allSettled";
        let settled_ty = |value: ast::TypeExpr| ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ident("PromiseSettledResult")],
                args: with_error(value, named(ERROR_NAME)),
            },
            span,
        };
        let items = (0..parts.len())
            .map(|i| {
                if settled {
                    let read = syn(ast::ExprKind::Index {
                        object: Box::new(syn(ast::ExprKind::Ident(a.clone()))),
                        more: vec![],
                        index: Box::new(syn(ast::ExprKind::Lit(ast::Lit::Int {
                            value: velt_common::U128::new(i as u128),
                            suffix: None,
                        }))),
                        optional: false,
                    });
                    let value = only(i).unwrap_or_else(|| {
                        let read = member(syn(ast::ExprKind::Ident(ident("<r>"))), "value");
                        syn(ast::ExprKind::Cast {
                            expr: Box::new(present(i, read)),
                            ty: Box::new(named(&value_name(i))),
                        })
                    });
                    // Each arrow at its own element's span: arrows checked in a remembered
                    // trial are known by their span (`trial_memo.rs`), and theirs differ by type.
                    let f = settled_member(&union, &value_name(i), value, elems[i].span);
                    return call(f, vec![read]);
                }
                if let Some(value) = only(i) {
                    return value;
                }
                let read = syn(ast::ExprKind::Index {
                    object: Box::new(syn(ast::ExprKind::Ident(a.clone()))),
                    more: vec![],
                    index: Box::new(syn(ast::ExprKind::Lit(ast::Lit::Int {
                        value: velt_common::U128::new(i as u128),
                        suffix: None,
                    }))),
                    optional: false,
                });
                syn(ast::ExprKind::Cast {
                    expr: Box::new(present(i, read)),
                    ty: Box::new(named(&value_name(i))),
                })
            })
            .collect();
        let tuple = ast::TypeExpr {
            kind: ast::TypeExprKind::Tuple {
                elems: (0..parts.len())
                    .map(|i| match settled {
                        true => settled_ty(named(&value_name(i))),
                        false => named(&value_name(i)),
                    })
                    .collect(),
                readonly: false,
            },
            span,
        };
        let slot_value = match settled {
            true => settled_ty(union.clone()),
            false => union.clone(),
        };
        let unpack = syn(ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![ast::ArrowParam {
                name: a,
                pattern: None,
                ty: Some(Box::new(ast::TypeExpr {
                    kind: ast::TypeExprKind::Array(Box::new(slot_value)),
                    span,
                })),
                default: None,
                optional: false,
                rest: false,
            }]
            .into(),
            ret: Some(Box::new(tuple)),
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(syn(ast::ExprKind::Array(items)))),
            is_async: false,
        });
        call(member(all, super::promise_then::CONVERT_THEN), vec![unpack])
    }
}

/// `Promise.resolve(e)`, at `e`'s span.
pub(super) fn promise_call(method: &str, e: &ast::Expr) -> ast::Expr {
    let span = e.span;
    let syn = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    };
    let ident = |name: &str| ast::Ident {
        name: name.into(),
        span,
    };
    let callee = syn(ast::ExprKind::Member {
        object: Box::new(syn(ast::ExprKind::Ident(ident("Promise")))),
        prop: ident(method),
        optional: false,
    });
    syn(ast::ExprKind::Call {
        callee: Box::new(callee),
        type_args: vec![],
        args: vec![e.clone()],
        optional: false,
    })
}

/// `((r: PromiseSettledResult<U, E>): PromiseSettledResult<Vi, E> => r.status === "fulfilled" ?
/// { status: "fulfilled", value } : { status: "rejected", reason: r.reason })`: one settled result
/// of the slot type as element `i`'s, `value` reading `r.value` as `Vi`.
fn settled_member(
    union: &ast::TypeExpr,
    value_name: &str,
    value: ast::Expr,
    span: Span,
) -> ast::Expr {
    let syn = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    };
    let ident = |name: &str| ast::Ident {
        name: name.into(),
        span,
    };
    let named = |name: &str| ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ident(name)],
            args: vec![],
        },
        span,
    };
    let settled = |v: ast::TypeExpr| ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ident("PromiseSettledResult")],
            args: with_error(v, named(ERROR_NAME)),
        },
        span,
    };
    let r = || syn(ast::ExprKind::Ident(ident("<r>")));
    let text = |t: &str| syn(ast::ExprKind::Lit(ast::Lit::Str(t.into())));
    let read = |prop: &str| {
        syn(ast::ExprKind::Member {
            object: Box::new(r()),
            prop: ident(prop),
            optional: false,
        })
    };
    let cond = syn(ast::ExprKind::Binary {
        op: ast::BinaryOp::StrictEq,
        lhs: Box::new(read("status")),
        rhs: Box::new(text("fulfilled")),
    });
    let fulfilled = syn(ast::ExprKind::Object(vec![
        ast::ObjectProp::KeyValue(ident("status"), text("fulfilled")),
        ast::ObjectProp::KeyValue(ident("value"), value),
    ]));
    let rejected = syn(ast::ExprKind::Object(vec![
        ast::ObjectProp::KeyValue(ident("status"), text("rejected")),
        ast::ObjectProp::KeyValue(ident("reason"), read("reason")),
    ]));
    let body = syn(ast::ExprKind::Cond {
        cond: Box::new(cond),
        then: Box::new(fulfilled),
        els: Box::new(rejected),
    });
    syn(ast::ExprKind::Paren(Box::new(syn(ast::ExprKind::Arrow {
        type_params: vec![].into(),
        params: vec![ast::ArrowParam {
            name: ident("<r>"),
            pattern: None,
            ty: Some(Box::new(settled(union.clone()))),
            default: None,
            optional: false,
            rest: false,
        }]
        .into(),
        ret: Some(Box::new(settled(named(value_name)))),
        throws: None,
        body: ast::ArrowBody::Expr(Box::new(body)),
        is_async: false,
    }))))
}
