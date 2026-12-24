//! JS array constructors: `new Array<T>(n).fill(v)` (n copies of `v`) and
//! `Array.from({ length: n }, (_, i) => f(i))`, rewritten to the prelude's `arrayFilled` /
//! `arrayFromLength` (one allocation each). A bare `new Array<T>(n)` would hold `n` holes
//! (`undefined`), which Velt has no value for, so it asks for `.fill(v)`; likewise the element
//! argument of `Array.from`'s callback is always `undefined` and must go unused. `Array(n)` is
//! `new Array(n)`.
//! `Array.from(iterable[, (v, i) => ...])` over anything `for...of` takes is a loop pushing
//! each value (`body/consume.rs`).

use velt_common::Span;
use velt_syntax::ast;

use super::ctor_objects::{arrow_param, ident_expr};
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// `new Array<T>(n).fill(v)` as `arrayFilled<T>(n, v)`, if `object.prop(args)` is that.
    pub(super) fn array_fill_new(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        if let Some(made) = self.array_of_length(object, prop, args, span) {
            return Some(self.expr(&made, exp, Want::Move));
        }
        let (type_args, n) = new_array(object)?;
        if prop.name != "fill" || args.len() != 1 || self.own_array(object, span) {
            return None;
        }
        // `new Array(...args)` with a tuple: one element is the argument (`args[0]`, the tuple
        // evaluated once); any other count makes an array of those elements, as in JS, which
        // `fill` replaces (`arrayOne(args, arrayFilled(count, v))`). Any other spread stays
        // the call's arguments (an error unless it is a tuple).
        let elem;
        let n = match &n.kind {
            ast::ExprKind::Spread(inner) => {
                let count = self
                    .trial_type(inner)
                    .and_then(|t| match self.cx.ty.kind(t) {
                        hir::TyKind::Tuple(elems) => Some(elems.len()),
                        _ => None,
                    });
                match count {
                    Some(1) => {}
                    Some(k) => {
                        let (k, v) = (int_lit(k as u128, span), args[0].clone());
                        let filled = hooks::array_filled(type_args, ty::F64::of(k), ty::Gen::of(v));
                        let filled = ty::Gen::of(filled.ast(span));
                        let call = hooks::array_one(vec![], ty::Gen::of((**inner).clone()), filled);
                        return Some(call.check_exp(self, exp, span));
                    }
                    None => {
                        let (n, v) = (ty::F64::of(n.clone()), ty::Gen::of(args[0].clone()));
                        let call = hooks::array_filled(type_args, n, v);
                        return Some(call.check_exp(self, exp, span));
                    }
                }
                elem = first_of(inner);
                &elem
            }
            _ => n,
        };
        let call = match self.trial_type(n).map(|t| (t, self.length_kind(t))) {
            // As in JS, an `n` that is no number makes an array of that one element.
            Some((_, LengthKind::Other)) => {
                return Some(self.array_of_one(&type_args, n, &args[0], exp, span));
            }
            Some((_, LengthKind::Enum(def))) => {
                return Some(self.array_filled_enum(&type_args, n, def, &args[0], exp, span));
            }
            Some((t, LengthKind::Unsupported)) => {
                self.cx.error(
                    velt_common::Diagnostic::error(
                        format!(
                            "`new Array(n)` with an `n` of type `{}`: converting such a value to a length is not supported yet",
                            self.cx.display(t)
                        ),
                        n.span,
                    )
                    .with_note("give `n` the type `number` (or one enum) first"),
                );
                self.check_args_loose(std::slice::from_ref(n));
                self.check_args_loose(args);
                return Some(self.error_expr(span));
            }
            Some((t, LengthKind::Mixed)) => {
                self.cx.error(
                    velt_common::Diagnostic::error(
                        format!(
                            "`new Array(n)` with an `n` of type `{}`, which may or may not be a number: JS decides at run time between `n` elements and an array of the one element `n`, and Velt needs to know which",
                            self.cx.display(t)
                        ),
                        n.span,
                    )
                    .with_note(
                        "narrow `n` first: `typeof n === \"number\" ? new Array<T>(n).fill(v) : [v]`",
                    ),
                );
                self.check_args_loose(std::slice::from_ref(n));
                self.check_args_loose(args);
                return Some(self.error_expr(span));
            }
            // A length of any numeric type (or `any`) as a `number`: the prelude checks it the
            // way JS does (a whole number from 0 up, within the array length limit). An `n`
            // with errors reports them here.
            _ => {
                let (n, v) = (ty::F64::of(as_number(n)), ty::Gen::of(args[0].clone()));
                hooks::array_filled(type_args, n, v)
            }
        };
        Some(call.check_exp(self, exp, span))
    }

    /// `Array(n).keys()` and `[...Array(n)].map((_, i) => e)`, with `new` or not: the empty slots
    /// are never read, so they are `Array.from({ length: n }, (_, i) => i).keys()` and
    /// `Array.from({ length: n }, (_, i) => e)`.
    fn array_of_length(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<ast::Expr> {
        let (made, callback) = match (prop.name.as_str(), args) {
            ("keys", []) => (object, None),
            ("map", [f]) => (spread_alone(object)?, Some(f)),
            _ => return None,
        };
        let (_, n) = new_array(made)?;
        if self.own_array(made, span) {
            return None;
        }
        let length = self.trial_type(n)?;
        if self.length_kind(length) != LengthKind::Number {
            return None;
        }
        let index = || ast::ExprKind::Arrow {
            type_params: vec![],
            params: ["_", "i"].map(|p| arrow_param(p, false, span)).into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(ident_expr("i", span))),
            is_async: false,
        };
        let callback = callback.map_or_else(|| synth(index(), span), |f| f.clone());
        let name = |n: &str| ast::Ident {
            name: n.into(),
            span,
        };
        let length = ast::ObjectProp::KeyValue(name("length"), n.clone());
        let length = synth(ast::ExprKind::Object(vec![length]), span);
        let call = |object: ast::Expr, prop: &str, args: Vec<ast::Expr>| {
            let member = ast::ExprKind::Member {
                object: Box::new(object),
                prop: name(prop),
                optional: false,
            };
            let call = ast::ExprKind::Call {
                callee: Box::new(synth(member, span)),
                type_args: vec![],
                args,
                optional: false,
            };
            synth(call, span)
        };
        let from = call(ident_expr("Array", span), "from", vec![length, callback]);
        Some(match prop.name == "keys" {
            true => call(from, "keys", vec![]),
            false => from,
        })
    }

    /// Does the module declare an `Array` of its own, called at `e`?
    fn own_array(&mut self, e: &ast::Expr, span: Span) -> bool {
        matches!(&e.kind, ast::ExprKind::Call { .. })
            && self.cx.lookup_item_at(self.module, "Array", span).is_some()
    }

    /// `new Array<T>(e).fill(v)` with `e` a value of the numeric enum `def`: its number is the
    /// length (`arrayFilled(<the member's number>, v)`), as in JS.
    fn array_filled_enum(
        &mut self,
        type_args: &[ast::TypeExpr],
        e: &ast::Expr,
        def: hir::DefId,
        v: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let elem_exp = match type_args {
            [t] => Some(self.resolve(t)),
            _ => exp.and_then(|t| match self.cx.ty.kind(t) {
                hir::TyKind::Array(elem) => Some(*elem),
                _ => None,
            }),
        };
        let eh = self.expr(e, None, Want::Move);
        let f64_ = self.cx.ty.f64;
        let n = self.enum_to_dynamic(eh, def, f64_);
        let vh = self.expr(v, elem_exp, Want::Move);
        let vh = match elem_exp {
            Some(t) => self.coerce(vh, t),
            None => vh,
        };
        let elem = vh.ty;
        let ty = self.cx.ty.intern(hir::TyKind::Array(elem));
        let call = hooks::array_filled([elem], ty::F64::of(n), ty::Gen::of(vh));
        (call.plain(self.cx, ty, span))
            .unwrap_or_else(|| panic!("ICE: std without the hook `arrayFilled`"))
    }

    /// `new Array<T>(x).fill(v)` with an `x` that is no number: as in JS, `x` is evaluated and
    /// the array holds the one element `v` (`arrayOne(x, [v])`, the literal typed `T[]`).
    fn array_of_one(
        &mut self,
        type_args: &[ast::TypeExpr],
        x: &ast::Expr,
        v: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let lit_exp = match type_args {
            [t] => {
                let elem = self.resolve(t);
                Some(self.cx.ty.intern(hir::TyKind::Array(elem)))
            }
            _ => exp,
        };
        let xh = self.expr(x, None, Want::Move);
        let lit = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Array(vec![v.clone()]),
            span,
        };
        let arr = self.expr(&lit, lit_exp, Want::Move);
        let ty = arr.ty;
        let call = hooks::array_one([xh.ty, ty], ty::Gen::of(xh), ty::Gen::of(arr));
        (call.plain(self.cx, ty, span))
            .unwrap_or_else(|| panic!("ICE: std without the hook `arrayOne`"))
    }

    /// `new Array<T>(n)` not followed by `.fill(v)`: an error.
    pub(super) fn bare_new_array(&mut self, class: &ast::TypeExpr, span: Span) -> bool {
        let user_class = self.cx.lookup_item_at(self.module, "Array", span).is_some();
        if !is_array_name(class) || user_class {
            return false;
        }
        self.cx.error(
            velt_common::Diagnostic::error(
                "`new Array(n)` would hold `n` empty slots, which Velt has no value for",
                span,
            )
            .with_note(
                "write `new Array<T>(n).fill(value)` or `Array.from({ length: n }, (_, i) => ...)`",
            ),
        );
        true
    }

    /// `Array.from({ length: n }, (_, i) => e)` as `arrayFromLength(n, (i) => e)`.
    pub(super) fn array_from(
        &mut self,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let (Some(n), Some(f)) = (args.first().and_then(length_of), args.get(1)) else {
            if let (1 | 2, Some(src)) = (args.len(), args.first()) {
                if length_of(src).is_none() {
                    if let Some(h) = self.array_from_iterable(src, args.get(1), span) {
                        return h;
                    }
                    self.cx.error(
                        velt_common::Diagnostic::error(
                            "`Array.from` takes an iterable or `{ length: n }`",
                            src.span,
                        )
                        .with_note("pass an array, a string, a `Map`, a generator or a value with a `[Symbol.iterator]()` method, or write `Array.from({ length: n }, (_, i) => ...)`"),
                    );
                    return self.error_expr(span);
                }
            }
            self.cx.err(
                "`Array.from` supports `Array.from(iterable[, (value, i) => ...])` and `Array.from({ length: n }, (_, i) => ...)`",
                span,
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        let Some(f) = index_only(f) else {
            self.cx.err(
                "the first argument of `Array.from`'s callback is always `undefined`: name it `_` (`(_, i) => ...`)",
                f.span,
            );
            return self.error_expr(span);
        };
        let call = hooks::array_from_length(vec![], ty::I64::of(n.clone()), ty::Func::of(f));
        call.check_exp(self, exp, span)
    }
}

/// What `new Array(n)` makes of an `n` of some type, as JS decides at run time: `n` elements
/// (a number, or a value whose type is only known at run time), one element (any other value),
/// or either (a union of both kinds).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LengthKind {
    Number,
    /// A numeric enum's value: its member's number.
    Enum(hir::DefId),
    Other,
    Mixed,
    /// A length Velt cannot convert to a `number` yet (a type parameter bounded by `number`,
    /// a union holding an enum).
    Unsupported,
}

impl LengthKind {
    fn join(self, other: LengthKind) -> LengthKind {
        use LengthKind::*;
        match (self, other) {
            (a, b) if a == b => a,
            (Unsupported, _) | (_, Unsupported) => Unsupported,
            (Other | Mixed, _) | (_, Other | Mixed) => Mixed,
            // Numbers of different kinds (a number type and an enum, or two enums).
            _ => Unsupported,
        }
    }
}

impl FnCx<'_, '_> {
    fn length_kind(&mut self, t: TyId) -> LengthKind {
        if self.cx.dynamic(t).is_some() {
            return LengthKind::Number;
        }
        match self.cx.ty.kind(t).clone() {
            hir::TyKind::Op(..) | hir::TyKind::Error | hir::TyKind::Never => {
                return LengthKind::Number
            }
            // A type parameter bounded by a number type would be a length, but its values do
            // not convert to `number` yet; one bounded by a type that is surely no number
            // (`T extends string`) makes one element; an unbounded one may be either.
            hir::TyKind::Param(i) => {
                let bound = self.cx.constraint_of(i);
                return match bound.map(|c| self.length_kind(c)) {
                    Some(LengthKind::Number | LengthKind::Enum(_)) => LengthKind::Unsupported,
                    Some(LengthKind::Other) => LengthKind::Other,
                    _ => LengthKind::Mixed,
                };
            }
            hir::TyKind::Option(inner, _) => {
                return self.length_kind(inner).join(LengthKind::Other);
            }
            _ => {}
        }
        // An enum: its members' values are numbers or strings (both in a heterogeneous one).
        if let hir::TyKind::Adt(d, _) = self.cx.ty.kind(t).clone() {
            let values = self.cx.enum_info(d).filter(|e| !e.is_union).map(|e| {
                let strings = e.variants.iter().filter(|v| v.str_value.is_some()).count();
                (strings, e.variants.len() - strings)
            });
            match values {
                Some((0, _)) => return LengthKind::Enum(d),
                Some((_, 0)) => return LengthKind::Other,
                Some(_) => return LengthKind::Mixed,
                None => {}
            }
        }
        if let Some(members) = self.cx.union_members(t) {
            let mut kinds = members.into_iter().map(|m| self.length_kind(m));
            let first = kinds.next().unwrap_or(LengthKind::Other);
            return kinds.fold(first, LengthKind::join);
        }
        if self.cx.typeof_tag(t) == "number" {
            LengthKind::Number
        } else {
            LengthKind::Other
        }
    }
}

/// The integer literal `value`.
fn int_lit(value: u128, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Lit(ast::Lit::Int {
            value,
            suffix: None,
        }),
        span,
    }
}

/// `e[0]`.
fn first_of(e: &ast::Expr) -> ast::Expr {
    let zero = int_lit(0, e.span);
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Index {
            object: Box::new(e.clone()),
            index: Box::new(zero),
            optional: false,
            more: Vec::new(),
        },
        span: e.span,
    }
}

/// `e as number`.
fn as_number(e: &ast::Expr) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Cast {
            expr: Box::new(e.clone()),
            ty: ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![ast::Ident {
                        name: "number".to_string(),
                        span: e.span,
                    }],
                    args: vec![],
                },
                span: e.span,
            },
        },
        span: e.span,
    }
}

/// `new Array<T>(n)`: (type args, n).
fn new_array(e: &ast::Expr) -> Option<(Vec<ast::TypeExpr>, &ast::Expr)> {
    match &e.kind {
        ast::ExprKind::New { class, args } if is_array_name(class) && args.len() == 1 => {
            match &class.kind {
                ast::TypeExprKind::Named { args: targs, .. } => Some((targs.clone(), &args[0])),
                _ => None,
            }
        }
        // `Array<T>(n)` without `new` is the same in JavaScript.
        ast::ExprKind::Call {
            callee,
            type_args,
            args,
            optional: false,
        } if args.len() == 1 && is_array_callee(callee) => Some((type_args.clone(), &args[0])),
        ast::ExprKind::Paren(inner) => new_array(inner),
        _ => None,
    }
}

/// `x` of `[...x]`.
fn spread_alone(e: &ast::Expr) -> Option<&ast::Expr> {
    match &e.kind {
        ast::ExprKind::Paren(inner) => spread_alone(inner),
        ast::ExprKind::Array(items) => match items.as_slice() {
            [ast::Expr {
                kind: ast::ExprKind::Spread(x),
                ..
            }] => Some(x),
            _ => None,
        },
        _ => None,
    }
}

/// `Array`, called.
fn is_array_callee(e: &ast::Expr) -> bool {
    matches!(&e.kind, ast::ExprKind::Ident(id) if id.name == "Array")
}

/// `Array`, or `globalThis.Array` (#4369).
fn is_array_name(t: &ast::TypeExpr) -> bool {
    let ast::TypeExprKind::Named { path, .. } = &t.kind else {
        return false;
    };
    match path.as_slice() {
        [name] => name.name == "Array",
        [ns, name] => ns.name == "globalThis" && name.name == "Array",
        _ => false,
    }
}

/// `n` in `{ length: n }`.
fn length_of(e: &ast::Expr) -> Option<&ast::Expr> {
    match &e.kind {
        ast::ExprKind::Object(props) => match props.as_slice() {
            [ast::ObjectProp::KeyValue(k, v)] if k.name == "length" => Some(v),
            _ => None,
        },
        _ => None,
    }
}

/// `(_, i) => e` as `(i) => e` (the element parameter must be named `_…`).
fn index_only(f: &ast::Expr) -> Option<ast::Expr> {
    let ast::ExprKind::Arrow {
        type_params,
        params,
        ret,
        throws,
        body,
        is_async,
    } = &f.kind
    else {
        return None;
    };
    // `() => 0`: a callback that takes neither argument (adapted to the index callback).
    if params.is_empty() {
        return Some(f.clone());
    }
    let [elem, index] = params.as_slice() else {
        return None;
    };
    if !elem.name.name.starts_with('_') {
        return None;
    }
    Some(ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Arrow {
            type_params: type_params.clone(),
            params: vec![index.clone()],
            ret: ret.clone(),
            throws: throws.clone(),
            body: body.clone(),
            is_async: *is_async,
        },
        span: f.span,
    })
}
