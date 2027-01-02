//! `this` in a class field's initializer (`next = this.first + 1`, `onClick = () => this.count++`,
//! #329). An initializer runs once its class's base is constructed, before the constructor's
//! body (velt_vir `lower/ctor_init.rs`), in code of whoever makes the object, where `this` is no
//! local. Before checking, one that uses `this` or `super` becomes a hidden method of the class,
//! called on the object being made:
//!
//! ```text
//! onClick = () => this.count++;   →   onClick = this.#init onClick();
//!                                     #init onClick() { return () => this.count++; }
//! ```
//!
//! So a closure in it captures `this`, throws and is typed as one a method returns. Its name is one
//! no source can spell, private to the class (a subclass's field of the same name has its own).
//! The call is the initializer as a whole ([`call_of`]): checked with a `this` of its own
//! (`FnCx::field_init`), which lowering gives the object.
//!
//! What an initializer reads of `this` right away must be initialized by then ([`early_reads`]).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use crate::ast_walk::children;
use crate::ast_walk_mut::{walk_class, MutWalk};
use crate::body::{FnCx, LocalKind, Want};
use crate::ctx::Ctx;
use crate::hir::{self, DefId, TyId};
use crate::to_rewrite::Looks;
use crate::SourceModule;

/// What the name of a hidden method starts with, before the field's (module docs).
const PREFIX: &str = "#init ";

/// The program with its initializers that use `this` made methods (`None`: there are none).
pub(crate) fn rewrite(modules: &[SourceModule], looks: &Looks) -> Option<Vec<SourceModule>> {
    let look = looks.of("look: init_this", modules);
    // Std has none: they were an error before.
    let done = crate::kept_scans::each("init_this", modules, |i, m| {
        let mut f = Finds(false);
        if !m.is_std && look[i].init_this {
            visit::walk_module(&m.ast, &mut f);
        }
        (f.0).then(|| m.changed(|items| items.iter_mut().for_each(|i| Rw.item(i))))
    });
    crate::kept_scans::rewritten(modules, done.iter().map(|m| m.as_ref().as_ref()))
}

/// Does some class have an initializer that uses `this`?
struct Finds(bool);

impl<'a> Visit<'a> for Finds {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Class(t) = &item.kind {
            self.0 |= t.fields.iter().any(moves);
        }
    }
}

struct Rw;

impl MutWalk for Rw {
    fn class(&mut self, t: &mut ast::TypeDecl) {
        // Classes in the initializers first, while they are there.
        walk_class(self, t);
        let mut methods = vec![];
        for f in t.fields.iter_mut().filter(|f| moves(f)) {
            let Some(init) = f.default.take() else {
                continue;
            };
            let at = init.span;
            let written = f.ty.span.lo < at.lo;
            if !written {
                // The type the parser read from `new C(this)`: the call's.
                f.ty = ast::TypeExpr {
                    kind: ast::TypeExprKind::Query(vec![]),
                    span: at,
                };
            }
            let name = ast::Ident {
                name: format!("{PREFIX}{}", f.name.name),
                span: f.name.span,
            };
            f.default = Some(call(&name, at));
            methods.push(method(name, written.then(|| f.ty.clone()), init));
        }
        t.methods.extend(methods);
    }
}

/// Is `f` an instance field whose initializer uses `this` or `super`?
pub(crate) fn moves(f: &ast::Field) -> bool {
    !f.is_static && f.default.as_ref().is_some_and(uses_this)
}

fn uses_this(e: &ast::Expr) -> bool {
    let mut any = Any(false);
    visit::walk_expr(e, &mut any);
    if !any.0 {
        return false;
    }
    // A `this` of a function, an object's method or a class in there is another one.
    let mut own = Own(false);
    own.expr(&mut e.clone());
    own.0
}

/// May there be a `this` or `super` in an expression, whosever? In the default of an arrow's
/// parameter, which this walk doesn't enter, there may.
struct Any(bool);

impl<'a> Visit<'a> for Any {
    fn expr(&mut self, e: &'a ast::Expr) {
        self.0 |= match &e.kind {
            E::This | E::Super => true,
            E::Arrow { params, .. } => {
                (params.iter()).any(|p| p.default.is_some() || p.pattern.is_some())
            }
            _ => false,
        };
    }
}

/// Is there one of the class the expression is in?
struct Own(bool);

impl MutWalk for Own {
    fn class(&mut self, _: &mut ast::TypeDecl) {}

    fn func(&mut self, _: &mut ast::FnDecl) {}

    fn expr(&mut self, e: &mut ast::Expr) {
        self.0 |= matches!(e.kind, E::This | E::Super);
        crate::ast_walk_mut::walk_expr(self, e);
    }
}

/// `this.name()` at `span`.
fn call(name: &ast::Ident, span: Span) -> ast::Expr {
    let mk = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    };
    let callee = mk(E::Member {
        object: Box::new(mk(E::This)),
        prop: name.clone(),
        optional: false,
    });
    mk(E::Call {
        callee: Box::new(callee),
        type_args: vec![],
        args: vec![],
        optional: false,
    })
}

/// `name(): ret { return init; }`
fn method(name: ast::Ident, ret: Option<ast::TypeExpr>, init: ast::Expr) -> ast::Method {
    let span = init.span;
    let decl = ast::FnDecl {
        sig: ast::FnSig {
            name,
            generics: vec![],
            params: vec![],
            ret,
            throws: None,
            is_async: false,
            is_unsafe: false,
            is_decorator: false,
            decorators: vec![],
            generator: None,
            host: None,
            c: None,
            is_generator: false,
            this_param: None,
            span,
        },
        body: ast::Block {
            stmts: vec![ast::Stmt {
                kind: ast::StmtKind::Return(Some(init)),
                span,
            }],
            span,
        }
        .into(),
        overloads: vec![],
    };
    ast::Method {
        decl,
        is_static: false,
        is_private: true,
        is_protected: false,
        is_getter: false,
        is_setter: false,
        is_override: false,
        is_abstract: false,
        is_property: false,
    }
}

/// The hidden method initializer `e` calls, when it is one the rewrite made.
pub(crate) fn call_of(e: &ast::Expr) -> Option<&str> {
    let E::Call { callee, .. } = &e.kind else {
        return None;
    };
    match &callee.kind {
        E::Member { prop, .. } => Some(&prop.name).filter(|n| n.starts_with(PREFIX)),
        _ => None,
    }
    .map(|n| n.as_str())
}

/// Is function `name` a hidden method that an initializer which uses `this` became (module docs)?
pub fn is_init_method(name: &str) -> bool {
    name.contains(PREFIX)
}

/// In initializer `e` checked with a `this` ([`FnCx::field_init`]), as lowered: that local and
/// its type. `name_of` gives a function's name.
pub fn this_of(e: &hir::Expr, name_of: &dyn Fn(DefId) -> String) -> Option<(hir::LocalId, TyId)> {
    let mut found = None;
    crate::visit::exprs_in(&mut e.clone(), &mut |x| {
        let hir::ExprKind::Call { callee, args } = &x.kind else {
            return;
        };
        if let (hir::Callee::Def(d, _), [this]) = (callee, &args[..]) {
            if let hir::ExprKind::Local(l, _) = this.kind {
                if found.is_none() && is_init_method(&name_of(*d)) {
                    found = Some((l, this.ty));
                }
            }
        }
    });
    found
}

impl FnCx<'_, '_> {
    /// Initializer `e` of the field of class `d` named at `at`, as a `want` (`None`: as the type
    /// it has, for a field without one, `crate::field_inference`). The call of a hidden method (module docs)
    /// has a `this`: the first local, which lowering makes the object.
    pub(crate) fn field_init(
        &mut self,
        d: DefId,
        at: Span,
        e: &ast::Expr,
        want: Option<TyId>,
    ) -> hir::Expr {
        if call_of(e).is_some() {
            let n = self.cx.adt(d).map_or(0, |a| a.generics.len());
            let ty = crate::collect::self_type(self.cx, d, n);
            let l = self.new_local("this", ty, false, e.span, LocalKind::This);
            self.f.scopes[0].names.insert("this".into(), l);
            if want.is_some() {
                early_reads(self.cx, d, at, e);
                escapes(self.cx, d, at);
            }
        }
        match want {
            Some(t) => self.expr_coerce(e, t, Want::Move),
            None => {
                let field = self.cx.adt(d).into_iter().flat_map(|a| &a.fields);
                let readonly = field.filter(|g| g.span == at).any(|g| g.readonly);
                self.untyped_global_init(e, !readonly)
            }
        }
    }
}

/// The initializer of the field of class `d` named at `name` lets `this` out while the fields after it and those
/// the constructor assigns hold no value: a read of one is tested (`crate::ctor_reads`), here and
/// in the subclasses, whose own fields are initialized later.
fn escapes(cx: &mut Ctx, d: DefId, name: Span) {
    let Some(a) = cx.adt(d) else { return };
    let start = a.own_fields_start;
    let at = (a.fields.iter()).position(|g| g.span == name);
    let unassigned = (a.fields.iter().enumerate().skip(start))
        .filter(|(i, g)| !g.has_default || at.is_none_or(|at| *i >= at))
        .map(|(i, _)| i as u32)
        .collect();
    cx.ctor_this_calls.push(crate::ctor_reads::ThisCall {
        class: d,
        target: crate::ctor_reads::Target::Ctor(d),
        unassigned,
        escapes: true,
    });
}

/// Reports what initializer `e` of the field of class `d` named at `name` (made a method) reads of `this`, not
/// in a function it creates, before it has a value: a field declared after it (TS2729), or one
/// only the constructor assigns (TS2565).
pub(crate) fn early_reads(cx: &mut Ctx, d: DefId, name: Span, e: &ast::Expr) {
    let Some(decl) = cx.adt(d).and_then(|a| a.decl.get()) else {
        return;
    };
    let method = call_of(e).and_then(|n| decl.methods.iter().find(|m| m.decl.sig.name.name == n));
    let Some(ast::StmtKind::Return(Some(init))) = method
        .and_then(|m| m.decl.body.stmts.first())
        .map(|s| &s.kind)
    else {
        return;
    };
    let mut reads = vec![];
    now(init, &mut reads);
    let own: Vec<&ast::Field> = decl.fields.iter().filter(|g| !g.is_static).collect();
    let at = own.iter().position(|g| g.name.span == name);
    for read in reads {
        let Some(i) = own.iter().position(|g| g.name.name == read.name) else {
            continue;
        };
        let g = own[i];
        let unset = match &g.default {
            Some(_) => at.is_some_and(|at| i >= at),
            None => !g.optional && !g.declared_only && !takes_undefined(cx, d, &g.name),
        };
        if !unset {
            continue;
        }
        let why = match g.default {
            Some(_) => "the initializers run in the order the fields are declared",
            None => "only the constructor assigns it, after the initializers ran",
        };
        cx.error(
            Diagnostic::error(
                format!(
                    "field `this.{}` is read before it is initialized",
                    read.name
                ),
                read.span,
            )
            .with_label(g.name.span, "declared here")
            .with_note(why),
        );
    }
}

/// Does the type of field `name` of class `d` take `undefined`, which it holds until assigned?
fn takes_undefined(cx: &Ctx, d: DefId, name: &ast::Ident) -> bool {
    let field = cx.adt(d).into_iter().flat_map(|a| &a.fields);
    let ty = field.filter(|g| g.span == name.span).map(|g| g.ty).next();
    ty.is_none_or(|t| {
        cx.dynamic(t).is_some() || cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined())
    })
}

/// The properties of `this` that evaluating `e` reads (no function in it runs).
fn now<'a>(e: &'a ast::Expr, out: &mut Vec<&'a ast::Ident>) {
    match &e.kind {
        E::Arrow { .. } | E::Function(_) => return,
        E::Member { object, prop, .. } if matches!(object.kind, E::This) => out.push(prop),
        E::Assign { target, value, op } if op.is_none() => {
            if !matches!(&target.kind, E::Member { object, .. } if matches!(object.kind, E::This)) {
                now(target, out);
            }
            return now(value, out);
        }
        _ => {}
    }
    children(e, &mut |c| now(c, out));
}
