//! `new f(args)` of an `any` `f` (#3975), as JavaScript runs it: `f`, then the arguments, are
//! evaluated; then a class of the program whose object `f` holds is constructed with them, and
//! any other value throws Node's `TypeError` (`f is not a constructor`, the hook `anyNew`).
//!
//! The classes are found as `x === C` finds them (`ctor_objects.rs`): each class declared at
//! the top level of a module of the program (not the standard library's) is one test of the
//! value against its object, at each such `new`. The arguments are passed to the class's
//! constructor as `any`s are to any call, converted to its parameters' types, once each is tested
//! to fit its parameter when the program runs (ctor_any_fits.rs: `typeof`, `===` of a literal,
//! `instanceof` of a class, `Array.isArray` and each element's test, one member's test of a
//! union), so that a conversion never stops the program, except that of a number to an integer
//! type that doesn't hold it, which stops as a write through `any` does (`Frame::keep_ints`, #5420).
//! A class that can't be constructed with
//! them (an argument that doesn't fit, a parameter type without such a test, such as a tuple of
//! the entries of a subclass of `Map`, an abstract class, a constructor taking more arguments
//! than given) throws a `TypeError` saying it is not supported yet (the hook `anyNewClass`,
//! #4041). With a
//! spread (`new k(a, ...xs)`), the arguments are one array, whose elements the constructor takes
//! in order, one per parameter, the rest for a rest parameter; what the array is short of are
//! arguments not given (a default applies), by its length when the program runs. A variable
//! that hides a class by its name (`f(Date: any) { new Date(5) }`) is tested against that class
//! first, before the arguments are evaluated, and that class is constructed as the name would
//! construct it, with the arguments as written (`new Map([["a", 1]])`), so the class it held
//! before keeps being constructed. Not constructed (not supported yet, #4041): another standard
//! library class (`Map`) and a `function` held as `any`, which throw `anyNew`'s `TypeError` as
//! any other function does.

use velt_common::Span;
use velt_syntax::ast;

use super::callback::synth;
use super::ctor_values::member_chain;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, DefId, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::units::asked::Question;

impl FnCx<'_, '_> {
    /// The value after `new` when it is an `any` (`new fv()`, `new o.ob()`): a variable (one a
    /// nested function declaration captures too, `nested_closures/scan.rs`) or module constant
    /// (a script's top-level variable a function reads, `velt_syntax` `script_names.rs`), or a
    /// member path whose root or end is one. `None` for anything else.
    pub(super) fn dynamic_ctor_named(&mut self, ty: &ast::TypeExpr) -> Option<ast::Expr> {
        let ast::TypeExprKind::Named { path, args } = &ty.kind else {
            return None;
        };
        let ([root, members @ ..], true) = (path.as_slice(), args.is_empty()) else {
            return None;
        };
        let root_ty = match self.peek_local_ty(&root.name) {
            Some(t) => t,
            None => self.constant_ty(root)?,
        };
        let t = match members {
            [] => root_ty,
            _ if self.cx.dynamic(root_ty).is_some() => root_ty,
            _ => self.value_path_ty(root, members)?,
        };
        self.cx.dynamic(t)?;
        Some(member_chain(root, members))
    }

    /// The class a variable named `name` hides where a type is named (`Date` in
    /// `f(Date: any) { new Date(5) }`), if any.
    pub(super) fn hidden_class(&mut self, ty: &ast::TypeExpr) -> Option<DefId> {
        let ast::TypeExprKind::Named { path, .. } = &ty.kind else {
            return None;
        };
        let [name] = path.as_slice() else {
            return None;
        };
        let mark = self.cx.diags.len();
        let item = self.lookup_type_path(std::slice::from_ref(name));
        self.cx.diags.truncate(mark);
        let Some(crate::ctx::Item::Def(d)) = item else {
            return None;
        };
        self.cx.adt(d).filter(|a| a.kind == AdtKind::Class)?;
        (!self.declared_in_fn(d)).then_some(d)
    }

    /// `new f(args)` of an `any` `f` (module docs).
    pub(super) fn new_through_any(
        &mut self,
        f: &ast::Expr,
        args: &[ast::Expr],
        hidden: Option<DefId>,
        span: Span,
    ) -> hir::Expr {
        let v = self.expr(f, None, Want::Borrow);
        let any = v.ty;
        // As written (`a.constructor`), else as Node names the value.
        let text = path_text(f).unwrap_or_else(|| self.callee_text(&v));
        let spread = args
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)));
        let v = self.share_if_place(v);
        let held = self.new_local("<new>", v.ty, false, v.span, crate::body::LocalKind::Temp);
        let outer = vec![let_stmt(held, v, span)];
        // The hidden class, constructed with the arguments as written (module docs).
        let hidden = hidden.and_then(|d| Some((d, self.construct_typed(d, args, any, span)?)));
        // The arguments, held in temporaries the constructor calls read by name.
        let mut stmts = vec![];
        self.push_scope();
        let mut reads = vec![];
        let mut temps = vec![];
        for (i, a) in (self.dynamic_args(args, any, false).unwrap_or_default())
            .into_iter()
            .enumerate()
        {
            let t = self.new_local("<arg>", a.ty, false, a.span, crate::body::LocalKind::Temp);
            stmts.push(let_stmt(t, a, span));
            let name = format!("<new@{}:{i}>", span.lo);
            if let Some(scope) = self.f.scopes.last_mut() {
                scope.names.insert(name.clone(), t);
            }
            reads.push(synth(ast::ExprKind::Ident(ast::Ident { name, span }), span));
            temps.push(t);
        }
        let fv = self.mk(hir::ExprKind::Local(held, hir::UseMode::Borrow), any, span);
        let text = self.str_lit(&text, span);
        let mut h = hooks::any_new(ty::Any::of(fv), ty::Str::of(text)).emit(self, any, span);
        let mut classes = self.constructed_classes();
        classes.retain(|&c| hidden.as_ref().is_none_or(|(d, _)| *d != c));
        for c in classes.into_iter().rev() {
            let Some(test) = self.held_is_class(held, c, any, span) else {
                continue;
            };
            let made = match spread {
                true => self.construct_spread(c, &reads[0], any, span),
                false => self.construct_any(c, &reads, &temps, any, span),
            };
            let kind = H::If {
                cond: Box::new(test),
                then: Box::new(made),
                els: Box::new(h),
            };
            h = self.mk(kind, any, span);
        }
        self.pop_scope();
        let mut h = self.with_temps_value(stmts, h);
        if let Some((d, made)) = hidden {
            if let Some(test) = self.held_is_class(held, d, any, span) {
                let kind = H::If {
                    cond: Box::new(test),
                    then: Box::new(made),
                    els: Box::new(h),
                };
                h = self.mk(kind, any, span);
            }
        }
        self.with_temps_value(outer, h)
    }

    /// `held === C`: whether the `any` in `held` is class `c`'s object.
    fn held_is_class(
        &mut self,
        held: hir::LocalId,
        c: DefId,
        any: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let obj = self.class_object(c, Want::Borrow, span)?;
        let obj = self.coerce(obj, any);
        let x = self.mk(hir::ExprKind::Local(held, hir::UseMode::Borrow), any, span);
        let b = self.cx.ty.bool_;
        Some(self.intrinsic(Intrinsic::AnyStrictEq, vec![x, obj], b, span))
    }

    /// `new C(args)` of class `c` with `args` as written, as an `any`, when that checks (type
    /// arguments inferred, else `any` for each).
    fn construct_typed(
        &mut self,
        c: DefId,
        args: &[ast::Expr],
        any: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        // Type arguments inferred from the arguments, else `any` for each (`new Map()`: a
        // `Map<any, any>`, as JavaScript's holds anything).
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        for slots in [vec![None; n], vec![Some(any); n]] {
            let new = |s: &mut Self| s.new_class(c, slots.clone(), (span, None), args, None, span);
            if self.attempt(|s| drop(new(s))) {
                // The arguments, all `any`s, convert as writes through `any` do (module docs).
                let outer = std::mem::replace(&mut self.f.keep_ints, true);
                let h = new(self);
                self.f.keep_ints = outer;
                // A type argument inferred from nothing the arguments give (an `any[]` spread's
                // element for a generic class's `T[]`) is no type: try the next slots.
                if self.has_error_type(&h) {
                    continue;
                }
                return Some(self.coerce(h, any));
            }
            if n == 0 {
                break;
            }
        }
        None
    }

    /// Does `h` or a part of it have an error type (no type)?
    fn has_error_type(&self, h: &hir::Expr) -> bool {
        let mut bad = false;
        crate::visit_ref::exprs_in(h, &mut |x| bad |= self.cx.ty.has_error(x.ty));
        bad
    }

    /// The classes `new` of an `any` constructs (module docs), in declaration order.
    fn constructed_classes(&self) -> Vec<DefId> {
        (self.cx.types_asked(Question::Classes).into_iter())
            .filter(|&d| {
                self.cx
                    .adt(d)
                    .is_some_and(|a| a.kind == AdtKind::Class && !self.cx.scopes[a.module].is_std)
                    && !self.declared_in_fn(d)
            })
            .collect()
    }

    /// `new C(...reads)` of class `c`, as an `any` (`any`), the arguments past the last its
    /// constructor takes left out, as JavaScript ignores them; `anyNewClass`'s `TypeError` when
    /// that doesn't check, or, when the program runs, when an argument (in `temps`) doesn't fit
    /// its parameter (module docs, ctor_any_fits.rs).
    fn construct_any(
        &mut self,
        c: DefId,
        reads: &[ast::Expr],
        temps: &[hir::LocalId],
        any: TyId,
        span: Span,
    ) -> hir::Expr {
        let taken = match self.cx.adt(c).and_then(|a| a.ctor) {
            Some(f) if crate::body::defaults::has_rest(self.cx, f) => reads.len(),
            Some(f) => self.cx.fn_info(f).params.len(),
            None => 0,
        };
        let k = taken.min(reads.len());
        let Some(fits) = self.args_fit(c, &temps[..k], span) else {
            return self.not_constructed(c, any, span);
        };
        let Some(made) = self.construct_typed(c, &reads[..k], any, span) else {
            return self.not_constructed(c, any, span);
        };
        self.when_fits(fits, made, c, any, span)
    }

    /// `fits ? made : anyNewClass(c)`, or `made` when nothing is tested.
    fn when_fits(
        &mut self,
        fits: hir::Expr,
        made: hir::Expr,
        c: DefId,
        any: TyId,
        span: Span,
    ) -> hir::Expr {
        if matches!(fits.kind, H::Lit(hir::Lit::Bool(true))) {
            return made;
        }
        let els = self.not_constructed(c, any, span);
        let kind = H::If {
            cond: Box::new(fits),
            then: Box::new(made),
            els: Box::new(els),
        };
        self.mk(kind, any, span)
    }

    /// The test that the `any`s in `temps`, passed to class `c`'s constructor in order (a rest
    /// parameter taking those past the others), each fit their parameter (ctor_any_fits.rs);
    /// `None` when a parameter's type has no such test.
    fn args_fit(&mut self, c: DefId, temps: &[hir::LocalId], span: Span) -> Option<hir::Expr> {
        let params = self.ctor_params(c);
        let mut tests = vec![];
        for (i, &t) in temps.iter().enumerate() {
            let p = self.param_at(&params, i)?;
            let test = self.any_fits(t, p, span)?;
            if !matches!(test.kind, H::Lit(hir::Lit::Bool(true))) {
                tests.push(test);
            }
        }
        let b = self.cx.ty.bool_;
        let mut it = tests.into_iter();
        let Some(first) = it.next() else {
            return Some(self.mk(H::Lit(hir::Lit::Bool(true)), b, span));
        };
        Some(it.fold(first, |lhs, rhs| {
            self.mk(
                H::Logical {
                    op: hir::LogicOp::And,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                b,
                span,
            )
        }))
    }

    /// The parameter types of class `c`'s constructor in the class's terms (an inherited
    /// constructor takes what its base class gets), and whether the last is a rest parameter.
    fn ctor_params(&mut self, c: DefId) -> (Vec<TyId>, bool) {
        let Some(f) = self.cx.adt(c).and_then(|a| a.ctor) else {
            return (vec![], false);
        };
        let rest = crate::body::defaults::has_rest(self.cx, f);
        let generics = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let self_ty = crate::collect::self_type(self.cx, c, generics);
        let owner = self.cx.fn_info(f).owner.unwrap_or(c);
        let owner_ty = self.ancestor(self_ty, owner);
        let oargs = match self.cx.ty.kind(owner_ty) {
            TyKind::Adt(_, a) => a.clone(),
            _ => vec![],
        };
        let params: Vec<TyId> = self.cx.fn_info(f).params.iter().map(|p| p.ty).collect();
        let params = params.iter().map(|&t| self.cx.subst(t, &oargs)).collect();
        (params, rest)
    }

    /// The type of the `i`th argument's parameter: the rest parameter's element past the
    /// others. `None` past the last parameter.
    fn param_at(&self, (params, rest): &(Vec<TyId>, bool), i: usize) -> Option<TyId> {
        let fixed = params.len() - usize::from(*rest);
        if i < fixed {
            return Some(params[i]);
        }
        match (rest, params.last().map(|&t| self.cx.ty.kind(t))) {
            (true, Some(TyKind::Array(e))) => Some(*e),
            _ => None,
        }
    }

    /// `anyNewClass`'s `TypeError` for class `c` (module docs).
    fn not_constructed(&mut self, c: DefId, any: TyId, span: Span) -> hir::Expr {
        let name = self.cx.adt(c).map_or(String::new(), |a| a.name.clone());
        let name = self.str_lit(&name, span);
        hooks::any_new_class(ty::Str::of(name)).emit(self, any, span)
    }

    /// `new C(...arr)` of class `c` with the `any[]` `arr` (module docs): `arr.at(i)` for each
    /// parameter of its constructor the array holds, and `...arr.slice(n)` for a rest parameter.
    fn construct_spread(&mut self, c: DefId, arr: &ast::Expr, any: TyId, span: Span) -> hir::Expr {
        let (fixed, rest) = match self.cx.adt(c).and_then(|a| a.ctor) {
            Some(f) => {
                let rest = crate::body::defaults::has_rest(self.cx, f);
                (self.cx.fn_info(f).params.len() - usize::from(rest), rest)
            }
            None => (0, false),
        };
        let call = |m: &str, i: usize| {
            let callee = synth(
                ast::ExprKind::Member {
                    object: Box::new(arr.clone()),
                    prop: ast::Ident {
                        name: m.into(),
                        span,
                    },
                    optional: false,
                },
                span,
            );
            let i = ast::Lit::Int {
                value: velt_common::U128::new(i as u128),
                suffix: None,
            };
            let kind = ast::ExprKind::Call {
                callee: Box::new(callee),
                type_args: vec![],
                args: vec![synth(ast::ExprKind::Lit(i), span)],
                optional: false,
            };
            synth(kind, span)
        };
        let len = synth(
            ast::ExprKind::Member {
                object: Box::new(arr.clone()),
                prop: ast::Ident {
                    name: "length".into(),
                    span,
                },
                optional: false,
            },
            span,
        );
        // One construction per length the array may have up to `fixed`, the longest first.
        let mut h: Option<hir::Expr> = None;
        for k in 0..=fixed {
            // The parameters past the array's end are left out (a default applies), else as
            // many as need it get `undefined` (an `any` parameter takes it; a `number` one is
            // refused, so the class is not constructed).
            let mut made = None;
            for m in 0..=fixed - k {
                let mut reads: Vec<ast::Expr> = (0..k).map(|i| call("at", i)).collect();
                let undefined = synth(ast::ExprKind::Lit(ast::Lit::Undefined), span);
                reads.extend(std::iter::repeat_n(undefined, m));
                if k == fixed && rest {
                    reads.push(synth(
                        ast::ExprKind::Spread(Box::new(call("slice", fixed))),
                        span,
                    ));
                }
                made = self.construct_typed(c, &reads, any, span);
                if let Some(h) = made.take() {
                    // Each element passed, tested against its parameter (ctor_any_fits.rs).
                    made = Some(
                        match self.new_spread_fits(c, arr, k, k == fixed && rest, span) {
                            Some(fits) => self.when_fits(fits, h, c, any, span),
                            None => self.not_constructed(c, any, span),
                        },
                    );
                    break;
                }
            }
            let made = match made {
                Some(h) => h,
                None => self.not_constructed(c, any, span),
            };
            h = Some(match h {
                None => made,
                Some(shorter) => {
                    let k = ast::Lit::Int {
                        value: velt_common::U128::new(k as u128),
                        suffix: None,
                    };
                    let at_least = synth(
                        ast::ExprKind::Binary {
                            op: ast::BinaryOp::GtEq,
                            lhs: Box::new(len.clone()),
                            rhs: Box::new(synth(ast::ExprKind::Lit(k), span)),
                        },
                        span,
                    );
                    let b = self.cx.ty.bool_;
                    let cond = self.expr(&at_least, Some(b), Want::Move);
                    let kind = H::If {
                        cond: Box::new(cond),
                        then: Box::new(made),
                        els: Box::new(shorter),
                    };
                    self.mk(kind, any, span)
                }
            });
        }
        h.expect("ICE: one construction at least")
    }
}

impl FnCx<'_, '_> {
    /// The test that the first `k` elements of the `any[]` `arr` fit class `c`'s first `k`
    /// parameters, and, `rest`, those past them its rest parameter's elements
    /// (ctor_any_fits.rs); `None` when a parameter's type has no such test.
    fn new_spread_fits(
        &mut self,
        c: DefId,
        arr: &ast::Expr,
        k: usize,
        rest: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let params = self.ctor_params(c);
        let mut tests = vec![];
        for i in 0..k {
            let p = self.param_at(&params, i)?;
            let index = ast::Lit::Int {
                value: velt_common::U128::new(i as u128),
                suffix: None,
            };
            let read = synth(
                ast::ExprKind::Index {
                    object: Box::new(arr.clone()),
                    index: Box::new(synth(ast::ExprKind::Lit(index), span)),
                    more: vec![],
                    optional: false,
                },
                span,
            );
            let v = self.expr(&read, None, Want::Borrow);
            let v = self.share_if_place(v);
            let e = self.new_local("<elem>", v.ty, false, span, crate::body::LocalKind::Temp);
            tests.push(self.fit_with(e, v, p, span)?);
        }
        if rest {
            let p = self.param_at(&params, k)?;
            let a = self.expr(arr, None, Want::Borrow);
            let a = self.share_if_place(a);
            let any = self.any_ty()?;
            let a = self.coerce(a, any);
            let held = self.new_local("<rest>", any, false, span, crate::body::LocalKind::Temp);
            let test = self.fit_elements_from(held, p, k, span)?;
            tests.push(self.fit_let(held, a, test, span));
        }
        Some(self.fit_all(tests, span))
    }
}

/// `f` as written, when it is a name or a member path (`a.constructor`).
fn path_text(f: &ast::Expr) -> Option<String> {
    match &f.kind {
        ast::ExprKind::Ident(id) => Some(id.name.clone()),
        ast::ExprKind::Member { object, prop, .. } => {
            Some(format!("{}.{}", path_text(object)?, prop.name))
        }
        _ => None,
    }
}

fn let_stmt(local: hir::LocalId, init: hir::Expr, span: Span) -> hir::Stmt {
    hir::Stmt {
        kind: hir::StmtKind::Let {
            local,
            init: Some(init),
        },
        span,
    }
}
