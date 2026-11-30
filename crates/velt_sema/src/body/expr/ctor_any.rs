//! `new f(args)` of an `any` `f` (#3975), as JavaScript runs it: `f`, then the arguments, are
//! evaluated; then a class of the program whose object `f` holds is constructed with them, and
//! any other value throws Node's `TypeError` (`f is not a constructor`, the hook `anyNew`).
//!
//! The classes are found as `x === C` finds them (`ctor_objects.rs`): each class declared at
//! the top level of a module of the program (not the standard library's) is one test of the
//! value against its object, at each such `new`. The arguments are passed to the class's
//! constructor as `any`s are to any call, converted to its parameters' types: only when each of
//! those types takes an `any` (`any` and `unknown`, a primitive, a literal or a type parameter,
//! optional or not, and a rest parameter of them). A class that can't be constructed with them
//! (a parameter of another type, such as the entries of a subclass of `Map`, an abstract class,
//! a constructor taking more arguments than given) throws a `TypeError` saying it is not
//! supported yet (the hook `anyNewClass`). With a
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
                false => self.construct_any(c, &reads, any, span),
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
                let h = new(self);
                return Some(self.coerce(h, any));
            }
            if n == 0 {
                break;
            }
        }
        None
    }

    /// The classes `new` of an `any` constructs (module docs), in declaration order.
    fn constructed_classes(&self) -> Vec<DefId> {
        (0..self.cx.info.len() as u32)
            .map(DefId)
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
    /// that doesn't check (module docs).
    fn construct_any(&mut self, c: DefId, reads: &[ast::Expr], any: TyId, span: Span) -> hir::Expr {
        let taken = match self.cx.adt(c).and_then(|a| a.ctor) {
            Some(f) if crate::body::defaults::has_rest(self.cx, f) => reads.len(),
            Some(f) => self.cx.fn_info(f).params.len(),
            None => 0,
        };
        let reads = &reads[..taken.min(reads.len())];
        if !self.takes_anys(c, reads.len()) {
            return self.not_constructed(c, any, span);
        }
        match self.construct_typed(c, reads, any, span) {
            Some(h) => h,
            None => self.not_constructed(c, any, span),
        }
    }

    /// Can the first `n` parameters of class `c`'s constructor (its rest parameter included) each
    /// take an `any` argument, converted when the program runs without stopping it on a value of
    /// the right shape? `any` and `unknown`, a primitive, a literal, a type parameter of the class
    /// (an `any` then), or `undefined` or `null` with one of those, and a rest parameter of them.
    /// The rest (a tuple, an array, a class: `new Map(entries)` of a subclass of `Map`) is not
    /// constructed (module docs).
    fn takes_anys(&mut self, c: DefId, n: usize) -> bool {
        let Some(f) = self.cx.adt(c).and_then(|a| a.ctor) else {
            return true;
        };
        let rest = crate::body::defaults::has_rest(self.cx, f);
        // In the class's terms: an inherited constructor takes what its base class gets.
        let generics = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let self_ty = crate::collect::self_type(self.cx, c, generics);
        let owner = self.cx.fn_info(f).owner.unwrap_or(c);
        let owner_ty = self.ancestor(self_ty, owner);
        let oargs = match self.cx.ty.kind(owner_ty) {
            TyKind::Adt(_, a) => a.clone(),
            _ => vec![],
        };
        let params: Vec<TyId> = self.cx.fn_info(f).params.iter().map(|p| p.ty).collect();
        let fixed = params.len() - usize::from(rest);
        params.iter().enumerate().all(|(i, &t)| {
            let t = self.cx.subst(t, &oargs);
            match (i < fixed, i < n) {
                (true, false) => true,
                (true, true) => self.takes_any(t, false),
                (false, _) => self.takes_any(t, true),
            }
        })
    }

    /// [`Self::takes_anys`] of one parameter type `t` (`rest`: a rest parameter's array).
    fn takes_any(&self, t: TyId, rest: bool) -> bool {
        if self.cx.dynamic(t).is_some() {
            return true;
        }
        match self.cx.ty.kind(t) {
            TyKind::Array(e) if rest => self.takes_any(*e, false),
            TyKind::Option(inner, _) if !rest => self.takes_any(*inner, false),
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Literal(_)
            | TyKind::Param(_) => !rest,
            _ => false,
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
                value: i as u128,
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
                if made.is_some() {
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
                        value: k as u128,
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
