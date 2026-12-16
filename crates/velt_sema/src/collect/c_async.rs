//! Async C functions (#2187 step 6, docs/internals/design/c-ffi.md "Async"): `declare c("lib")
//! async function f(a: A, b: B): R;` is two declarations.
//!
//! - **The import**, `f` made synchronous: the C function as any `declare c` declares it (its
//!   symbol, its header check, its listing), bound under a name no source can spell
//!   ([`import_name`]), so only the function below calls it.
//! - **The function**, `f` itself: `unsafe function f(a: A, b: B): Promise<R> { return
//!   __nativeCall("lib", () => <import>(a, b)); }`, where `__nativeCall` is std's `nativeCall`
//!   (std/ffi/native_call.velt), which the parser imports into a module declaring an async C
//!   function (velt_syntax `native_call_import`). The closure owns the arguments (moved in, as
//!   any closure handed to another thread), runs the call on the library's pool and drops them
//!   when C is done; dropped unrun when the waiting task goes away first.
//!
//! What crosses is checked on the import ([`super::c_sig`]): only what may be moved into a call
//! that outlives the caller's statement (no `StrBytes`, borrowed array, `Out` or `Ref`, no `...`).

use velt_common::Span;
use velt_syntax::ast;

use super::declare::{bind_hidden, new_def};
use super::ItemDefs;
use crate::ctx::{Ctx, Item};

/// The name the import of async C function `name` is bound under in its module: one no source
/// can spell (it has a space).
pub(crate) fn import_name(name: &str) -> String {
    format!("{name} (C import)")
}

/// Declares async C function `sig` (item `item` of module `m`): its import and its function.
pub(super) fn declare<'m>(
    cx: &mut Ctx<'m>,
    m: usize,
    item: &'m ast::Item,
    sig: &'m ast::FnSig,
    items: &mut ItemDefs,
) {
    cx.c_async_fns.insert(sig.name.span);
    let import = leak(ast::Item {
        kind: ast::ItemKind::ExternFn(ast::FnSig {
            is_async: false,
            ..sig.clone()
        }),
        exported: false,
        span: item.span,
    });
    let hidden = ast::Ident {
        name: import_name(&sig.name.name),
        span: sig.name.span,
    };
    let qual = cx.qualify(m, &sig.name.name);
    if let Some((_, it)) = new_def(cx, m, import, qual) {
        if let Item::Def(id) = it {
            items.push(id);
        }
        bind_hidden(cx, m, &hidden, it);
    }
    let function = leak(wrapper(item, sig, &hidden));
    super::declare::declare_item(cx, m, function, items);
}

/// The item `unsafe function f(params): Promise<R> { return __nativeCall("lib", () =>
/// <import>(params)); }`, everything at the declaration's spans.
fn wrapper(item: &ast::Item, sig: &ast::FnSig, import: &ast::Ident) -> ast::Item {
    let span = sig.span;
    let at = sig.name.span;
    let ident = |name: &str, span: Span| ast::Ident {
        name: name.to_string(),
        span,
    };
    let library = sig.c.as_ref().map_or(String::new(), |c| c.library.clone());
    let lib_span = sig.c.as_ref().map_or(at, |c| c.span);
    // An argument C keeps is held for the call (`velt_syntax::CALL_HOLDS`): `const <held> =
    // __holdLease(p)` before the call goes to the pool, and the closure, which owns the hold,
    // passes `<held>.lease`. So a lease's buffer stays lent until C is done.
    let mut holds = vec![];
    let mut released = vec![];
    let args = (sig.params.iter())
        .map(|p| {
            let arg = synth(ast::ExprKind::Ident(p.name.clone()), p.name.span);
            let Some(hold) = velt_syntax::call_hold(&p.ty) else {
                return arg;
            };
            let held = ident(&format!("{} (held)", p.name.name), p.name.span);
            released.push((held.clone(), hold.release));
            holds.push(const_stmt(
                &held,
                call(ident(hold.local, p.name.span), vec![arg]),
            ));
            synth(
                ast::ExprKind::Member {
                    object: Box::new(synth(ast::ExprKind::Ident(held), p.name.span)),
                    prop: ident(hold.field, p.name.span),
                    optional: false,
                },
                p.name.span,
            )
        })
        .collect();
    let mut c_call = match sig.params.iter().any(borrowed) {
        // The import's check reports the parameter (`c_sig::async_params`); the closure makes no
        // call, so nothing else is said about it.
        true => panic_call(at),
        false => synth(
            ast::ExprKind::Call {
                callee: Box::new(synth(ast::ExprKind::Ident(import.clone()), at)),
                type_args: vec![],
                args,
                optional: false,
            },
            at,
        ),
    };
    // Each hold is released as soon as C returns, inside the closure (`held.done(<the call>)`):
    // the pool gives the result, waking the task, before it drops the closure, and the task may
    // use the buffer again at once.
    for (held, release) in released.into_iter().rev() {
        let at = held.span;
        let method = synth(
            ast::ExprKind::Member {
                object: Box::new(synth(ast::ExprKind::Ident(held), at)),
                prop: ident(release, at),
                optional: false,
            },
            at,
        );
        c_call = synth(
            ast::ExprKind::Call {
                callee: Box::new(method),
                type_args: vec![],
                args: vec![c_call],
                optional: false,
            },
            at,
        );
    }
    let closure = synth(
        ast::ExprKind::Arrow {
            type_params: vec![],
            params: vec![],
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(c_call)),
            is_async: false,
        },
        at,
    );
    let pool_call = synth(
        ast::ExprKind::Call {
            callee: Box::new(synth(
                ast::ExprKind::Ident(ident(ast::NATIVE_CALL_FN, at)),
                at,
            )),
            type_args: vec![],
            args: vec![
                synth(ast::ExprKind::Lit(ast::Lit::Str(library)), lib_span),
                closure,
            ],
            optional: false,
        },
        at,
    );
    let result = match &sig.ret {
        Some(t) => t.clone(),
        None => named("void", vec![], at),
    };
    let ret_span = sig.ret.as_ref().map_or(at, |t| t.span);
    holds.push(ast::Stmt {
        kind: ast::StmtKind::Return(Some(pool_call)),
        span,
    });
    let body = ast::Block { stmts: holds, span };
    ast::Item {
        kind: ast::ItemKind::Function(ast::FnDecl {
            sig: ast::FnSig {
                ret: Some(named("Promise", vec![result], ret_span)),
                throws: None,
                is_async: false,
                is_unsafe: true,
                decorators: vec![],
                c: None,
                ..sig.clone()
            },
            body,
            overloads: vec![],
        }),
        exported: item.exported,
        span: item.span,
    }
}

/// Is parameter `p` written as something an async call can't take, which the import's check
/// reports: C's `...`, an array, or velt/ffi's `StrBytes`, `Out` or `Ref`? (One written through
/// an alias is reported there too, and its uses below may be reported again.)
fn borrowed(p: &ast::Param) -> bool {
    p.rest
        || match &p.ty.kind {
            ast::TypeExprKind::Array(_) => true,
            ast::TypeExprKind::Named { path, .. } => path.last().is_some_and(|n| {
                matches!(
                    n.name.as_str(),
                    "ReadonlyArray" | "Array" | "StrBytes" | "Out" | "Ref"
                )
            }),
            _ => false,
        }
}

/// `const name = init;` at `init`'s span.
fn const_stmt(name: &ast::Ident, init: ast::Expr) -> ast::Stmt {
    let span = init.span;
    ast::Stmt {
        kind: ast::StmtKind::Var(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern: ast::Pattern {
                id: ast::NodeId(u32::MAX),
                kind: ast::PatternKind::Ident(name.clone()),
                span,
            },
            ty: None,
            init: Some(init),
            span,
            c_const: false,
            c_global: None,
        }),
        span,
    }
}

/// `callee(args)` at `callee`'s span.
fn call(callee: ast::Ident, args: Vec<ast::Expr>) -> ast::Expr {
    let span = callee.span;
    synth(
        ast::ExprKind::Call {
            callee: Box::new(synth(ast::ExprKind::Ident(callee), span)),
            type_args: vec![],
            args,
            optional: false,
        },
        span,
    )
}

/// `panic("")`, a closure body that makes no call.
fn panic_call(at: Span) -> ast::Expr {
    let callee = synth(
        ast::ExprKind::Ident(ast::Ident {
            name: "panic".to_string(),
            span: at,
        }),
        at,
    );
    synth(
        ast::ExprKind::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args: vec![synth(ast::ExprKind::Lit(ast::Lit::Str(String::new())), at)],
            optional: false,
        },
        at,
    )
}

/// The type `name<args>` at `span`.
fn named(name: &str, args: Vec<ast::TypeExpr>, span: Span) -> ast::TypeExpr {
    ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: name.to_string(),
                span,
            }],
            args,
        },
        span,
    }
}

/// `kind` as a synthesized expression at `span`.
fn synth(kind: ast::ExprKind, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

/// Declarations borrow their syntax for the whole check and the modules' syntax can't grow, so
/// the two items are kept for good: a few hundred bytes per async C function in a program.
fn leak(item: ast::Item) -> &'static ast::Item {
    Box::leak(Box::new(item))
}
