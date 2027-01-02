//! Async C functions (#2187 step 6, docs/internals/design/c-ffi.md "Async"): `declare c("lib")
//! async function f(a: A, b: B): R;` is two declarations.
//!
//! - **The import**, `f` made synchronous: the C function as any `declare c` declares it (its
//!   symbol, its header check, its listing), bound under a name no source can spell
//!   ([`import_name`]), so only the function below calls it.
//! - **The function**, `f` itself: `unsafe function f(a: A, b: B): Promise<R> { return
//!   __nativeCall("lib", __nativeThreads("lib"), () => <import>(a, b)); }`, where `__nativeCall`
//!   is std's `nativeCall` (std/ffi/native_call.velt) and `__nativeThreads` the pool's size the
//!   manifests set (`Intrinsic::NativeThreads`, folded by lowering), which the parser imports
//!   into a module declaring an async C function (velt_syntax `native_call_imports`). The
//!   closure owns the arguments (moved in, as any closure handed to another thread), runs the
//!   call on the library's pool and drops them when C is done; dropped unrun when the waiting
//!   task goes away first.
//!
//! What crosses is checked on the import ([`super::c_sig`]): only what may be moved into a call
//! that outlives the caller's statement (no `StrBytes`, borrowed array, `Out` or `Ref`, no `...`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::hir::{IntTy, TyId, TyKind};

use super::declare::{bind_hidden, new_def};
use super::ItemDefs;
use crate::ctx::{Ctx, Item};

/// velt/ffi's `Completion<R>` (std/ffi/completion.velt).
const COMPLETION: &str = velt_common::std_item!(ffi_completion, "Completion");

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
    let function = leak(wrapper(item, sig, &hidden, false));
    super::declare::declare_item(cx, m, function, items);
    // The wrapper a call given a `NativeHandle` for a pointer parameter calls (#4977).
    if sig
        .params
        .iter()
        .any(|p| velt_syntax::held_ptr_param(&p.ty).is_some())
    {
        let handles = leak(wrapper(item, sig, &hidden, true));
        super::declare::declare_item(cx, m, handles, items);
    }
}

/// The name the wrapper of async C function `name` that takes handles is bound under in its
/// module (#4977): one no source can spell. Its pointer parameters are velt/ffi's `HeldPtr<T>`
/// (std/ffi/held_ptr.velt), which a call converts its pointer arguments to
/// (`body/expr/native_handle_args.rs`).
pub(crate) fn handles_name(name: &str) -> String {
    format!("{name} (C handles)")
}

/// The item `unsafe function f(params): Promise<R> { return __nativeCall("lib",
/// __nativeThreads("lib"), () => <import>(params)); }`, everything at the declaration's spans.
/// With `handles`, the wrapper that takes handles ([`handles_name`]): each pointer parameter `p`
/// is a `HeldPtr<T>`, the call passes `p.ptr` (or `p.ptrOrNull`) and returns `p.done(<the
/// call>)`, so the handle is left as soon as C returns, and when the closure is dropped unrun.
fn wrapper(item: &ast::Item, sig: &ast::FnSig, import: &ast::Ident, handles: bool) -> ast::Item {
    let span = sig.span;
    let at = sig.name.span;
    let ident = |name: &str, span: Span| ast::Ident {
        name: name.to_string(),
        span,
    };
    // The function's own signature; the closure's call is made from the declaration's.
    let out = &match handles {
        true => held_sig(sig),
        false => sig.clone(),
    };
    if let Some(done) = completion(sig) {
        return completed(item, (sig, out), import, done, handles);
    }
    let result = match &sig.ret {
        Some(t) => t.clone(),
        None => named("void", vec![], at),
    };
    // In the wrapper that takes handles, the calls through which the result passes name it
    // (`done<R>`, `__nativeCall<R>`): under its `await` nothing else says what it is, and a
    // union result infers no narrower type.
    let result_arg = || match handles {
        true => vec![result.clone()],
        false => vec![],
    };
    let library = sig.c.as_ref().map_or(String::new(), |c| c.library.clone());
    let lib_span = sig.c.as_ref().map_or(at, |c| c.span);
    // So a lease's buffer stays lent until C is done (`held_args`).
    let (mut holds, args, released) = held_args(&sig.params, handles);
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
                type_args: result_arg(),
                args: vec![c_call],
                optional: false,
            },
            at,
        );
    }
    let closure = synth(
        ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![].into(),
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
            type_args: result_arg(),
            args: vec![
                synth(ast::ExprKind::Lit(ast::Lit::Str(library.clone())), lib_span),
                // The pool's size as the manifests set it, which lowering folds to a constant.
                synth(
                    ast::ExprKind::Call {
                        callee: Box::new(synth(
                            ast::ExprKind::Ident(ident(velt_syntax::NATIVE_THREADS_FN, at)),
                            at,
                        )),
                        type_args: vec![],
                        args: vec![synth(ast::ExprKind::Lit(ast::Lit::Str(library)), lib_span)],
                        optional: false,
                    },
                    lib_span,
                ),
                closure,
            ],
            optional: false,
        },
        at,
    );
    let ret_span = sig.ret.as_ref().map_or(at, |t| t.span);
    // The wrapper that takes handles keeps a second hold of each (`HeldPtr.kept`), left after
    // its `await`, on its own thread: `return <kept>.done(await __nativeCall(...))`. That leave is
    // the last, so a handle disposed meanwhile is released there, before the caller goes on, not
    // on the pool's thread (where its release could not reach module state).
    let returned = match handles {
        false => pool_call,
        true => {
            let mut r = synth(ast::ExprKind::Await(Box::new(pool_call)), at);
            for p in sig
                .params
                .iter()
                .filter(|p| velt_syntax::held_ptr_param(&p.ty).is_some())
            {
                let kept = ident(&format!("{} (kept)", p.name.name), p.name.span);
                let of = synth(ast::ExprKind::Ident(p.name.clone()), p.name.span);
                let method = |object, name: &str| {
                    synth(
                        ast::ExprKind::Member {
                            object: Box::new(object),
                            prop: ident(name, p.name.span),
                            optional: false,
                        },
                        p.name.span,
                    )
                };
                let kept_call = call_expr(method(of, "kept"), vec![]);
                holds.push(const_stmt(&kept, kept_call));
                let held = synth(ast::ExprKind::Ident(kept), p.name.span);
                r = synth(
                    ast::ExprKind::Call {
                        callee: Box::new(method(held, "done")),
                        type_args: vec![result.clone()],
                        args: vec![r],
                        optional: false,
                    },
                    p.name.span,
                );
            }
            r
        }
    };
    holds.push(ast::Stmt {
        kind: ast::StmtKind::Return(Some(returned)),
        span,
    });
    let body = ast::Block { stmts: holds, span };
    ast::Item {
        kind: ast::ItemKind::Function(ast::FnDecl {
            sig: ast::FnSig {
                ret: Some(named("Promise", vec![result], ret_span)),
                throws: None,
                is_async: handles,
                is_unsafe: true,
                decorators: vec![],
                c: None,
                ..out.clone()
            },
            body: body.into(),
            overloads: vec![],
        }),
        // The wrapper that takes handles is called only through `handles_name`.
        exported: item.exported && !handles,
        span: item.span,
    }
}

/// The arguments of a call of the C function with parameters `params`, where an argument C keeps
/// is held for the call (`velt_syntax::CALL_HOLDS`): `const <held> = __holdLease(p)` (in the
/// statements returned, before the call is made), and the call's closure, which owns the hold,
/// passes `<held>.lease`. With each hold and the method that gives it back.
fn held_args(
    params: &[ast::Param],
    handles: bool,
) -> (
    Vec<ast::Stmt>,
    Vec<ast::Expr>,
    Vec<(ast::Ident, &'static str)>,
) {
    let ident = |name: &str, span: Span| ast::Ident {
        name: name.to_string(),
        span,
    };
    let mut holds = vec![];
    let mut released = vec![];
    let args = (params.iter())
        .map(|p| {
            let arg = synth(ast::ExprKind::Ident(p.name.clone()), p.name.span);
            // A `HeldPtr<T>` of the wrapper that takes handles: already held by the caller.
            let held = velt_syntax::held_ptr_param(&p.ty).filter(|_| handles);
            if let Some((_, nullable)) = held {
                released.push((p.name.clone(), "done"));
                let field = if nullable { "ptrOrNull" } else { "ptr" };
                return synth(
                    ast::ExprKind::Member {
                        object: Box::new(arg),
                        prop: ident(field, p.name.span),
                        optional: false,
                    },
                    p.name.span,
                );
            }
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
    (holds, args, released)
}

/// The last parameter of async C function `sig` when it is its completion, written
/// `Completion<R>` (velt/ffi's): the C function completes its call later, through velt.h.
pub(crate) fn completion(sig: &ast::FnSig) -> Option<&ast::Param> {
    sig.params
        .last()
        .filter(|p| !p.rest && completion_result(&p.ty).is_some())
}

/// `R` of a type written `Completion<R>` (or through a namespace, `ffi.Completion<R>`).
pub(crate) fn completion_result(t: &ast::TypeExpr) -> Option<&ast::TypeExpr> {
    match &t.kind {
        ast::TypeExprKind::Named { path, args }
            if args.len() == 1 && path.last().is_some_and(|n| n.name == "Completion") =>
        {
            args.first()
        }
        _ => None,
    }
}

/// What an owned result written `t` is, for its call (std/ffi/native_complete.velt): 2 for
/// `string` (its bytes are checked as UTF-8), 1 for `u8[]`, else 0.
pub(crate) fn owned_kind(t: &ast::TypeExpr) -> u8 {
    match &t.kind {
        ast::TypeExprKind::Named { path, args }
            if args.is_empty() && matches!(path.as_slice(), [n] if n.name == "string") =>
        {
            2
        }
        ast::TypeExprKind::Array(e) => match &e.kind {
            ast::TypeExprKind::Named { path, args }
                if args.is_empty() && matches!(path.as_slice(), [n] if n.name == "u8") =>
            {
                1
            }
            _ => 0,
        },
        _ => 0,
    }
}

/// The item `unsafe function f(params): __CompletionPromise<R> { return __nativeComplete<R>("f",
/// <owned_kind(R)>, (done: Completion<R>) => <import>(params, done)); }` of async C function `sig`
/// whose last parameter `done` is its completion (velt/ffi's `nativeComplete`, imported by the
/// parser: velt_syntax `native_complete_imports`). The C call runs on the calling thread and
/// returns at once; the closure keeps the arguments until C completes the call. A lease is held
/// for the call as a pool's call holds it (`held_args`): the closure owns the hold, which
/// `nativeComplete` drops once C completed the call and the waiting call left, before the caller
/// goes on, so the buffer stays lent while C may write it.
fn completed(
    item: &ast::Item,
    (sig, out): (&ast::FnSig, &ast::FnSig),
    import: &ast::Ident,
    done: &ast::Param,
    handles: bool,
) -> ast::Item {
    let span = sig.span;
    let at = sig.name.span;
    let result = completion_result(&done.ty)
        .cloned()
        .unwrap_or_else(|| named("void", vec![], at));
    let params: Vec<ast::Param> = out.params[..out.params.len() - 1].to_vec();
    let (mut holds, args, _) = held_args(&sig.params, handles);
    let c_call = synth(
        ast::ExprKind::Call {
            callee: Box::new(synth(ast::ExprKind::Ident(import.clone()), at)),
            type_args: vec![],
            args,
            optional: false,
        },
        at,
    );
    let closure = synth(
        ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![ast::ArrowParam {
                name: done.name.clone(),
                pattern: None,
                ty: Some(Box::new(done.ty.clone())),
                default: None,
                optional: false,
                rest: false,
            }]
            .into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(c_call)),
            is_async: false,
        },
        at,
    );
    let call = synth(
        ast::ExprKind::Call {
            callee: Box::new(synth(
                ast::ExprKind::Ident(ast::Ident {
                    name: velt_syntax::NATIVE_COMPLETE_FN.to_string(),
                    span: at,
                }),
                at,
            )),
            type_args: vec![result.clone()],
            args: vec![
                synth(ast::ExprKind::Lit(ast::Lit::Str(sig.name.name.clone())), at),
                synth(
                    ast::ExprKind::Lit(ast::Lit::Int {
                        value: velt_common::U128::new(owned_kind(&result).into()),
                        suffix: None,
                    }),
                    at,
                ),
                closure,
            ],
            optional: false,
        },
        at,
    );
    holds.push(ast::Stmt {
        kind: ast::StmtKind::Return(Some(call)),
        span,
    });
    let body = ast::Block { stmts: holds, span };
    ast::Item {
        kind: ast::ItemKind::Function(ast::FnDecl {
            sig: ast::FnSig {
                params,
                ret: Some(named(
                    velt_syntax::COMPLETION_PROMISE,
                    vec![result],
                    done.ty.span,
                )),
                throws: None,
                is_async: false,
                is_unsafe: true,
                decorators: vec![],
                c: None,
                ..out.clone()
            },
            body: body.into(),
            overloads: vec![],
        }),
        // The wrapper that takes handles is called only through `handles_name`.
        exported: item.exported && !handles,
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
        kind: ast::StmtKind::Var(Box::new(ast::VarDecl {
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
        })),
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

/// `callee(args)`, at `callee`'s span.
fn call_expr(callee: ast::Expr, args: Vec<ast::Expr>) -> ast::Expr {
    let span = callee.span;
    synth(
        ast::ExprKind::Call {
            callee: Box::new(callee),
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

/// `sig` as the wrapper that takes handles declares it ([`handles_name`]): each parameter
/// written `Ptr<T>` or `Ptr<T> | null` is a `__HeldPtr<T>` (velt_syntax `HELD_PTR_CLASS`,
/// imported by the parser).
fn held_sig(sig: &ast::FnSig) -> ast::FnSig {
    let mut sig = sig.clone();
    sig.name = ast::Ident {
        name: handles_name(&sig.name.name),
        span: sig.name.span,
    };
    for p in &mut sig.params {
        if let Some((pointee, _)) = velt_syntax::held_ptr_param(&p.ty) {
            p.ty = named(
                velt_syntax::HELD_PTR_CLASS,
                vec![pointee.clone()],
                p.ty.span,
            );
        }
    }
    sig
}

/// Declarations borrow their syntax for the whole check and the modules' syntax can't grow, so
/// the items are kept for good: a few hundred bytes per async C function in a program.
fn leak(item: ast::Item) -> &'static ast::Item {
    Box::leak(Box::new(item))
}

/// `R` of type `t` when it is velt/ffi's `Completion<R>`.
fn completion_of(cx: &Ctx, t: TyId) -> Option<TyId> {
    match cx.ty.kind(t) {
        TyKind::Adt(d, args) if cx.adt(*d).is_some_and(|a| a.qual_name == COMPLETION) => {
            args.first().copied()
        }
        _ => None,
    }
}

/// Checks the `Completion<R>` parameters of C function `sig` (named `name`, parameter types
/// `params`, result `ret`): only an async C function's last parameter is one, the function then
/// returns `void` (its result is `R`), and `R` is what crosses from C as a result, `void`, or an
/// owned `u8[]` or `string`, written so (its call adopts the buffer: `owned_kind`).
pub(super) fn check_completions(
    cx: &mut Ctx,
    name: &str,
    sig: &ast::FnSig,
    params: &[TyId],
    ret: TyId,
) {
    let is_async = cx.c_async_fns.contains(&sig.name.span);
    let last = sig.params.len().saturating_sub(1);
    for (i, (p, &t)) in sig.params.iter().zip(params).enumerate() {
        // The declaration was written as two by the type as written (`completion`): its last
        // parameter is a completion only when it is written `Completion<R>` and that is velt/ffi's.
        let written = completion_result(&p.ty).is_some();
        let ffi = completion_of(cx, t).is_some();
        if is_async && i == last && written != ffi {
            let message = match written {
                true => format!("parameter `{}` of async C function `{name}`: this `Completion` is not velt/ffi's", p.name.name),
                false => format!("parameter `{}` of async C function `{name}`: write its completion's type as `Completion<R>`, not through an alias", p.name.name),
            };
            cx.error(
                Diagnostic::error(message, p.ty.span).with_note(
                    "an async C function's last parameter is its completion when it is written `Completion<R>`, imported from \"velt/ffi\"",
                ),
            );
            continue;
        }
        let Some(r) = completion_of(cx, t) else {
            continue;
        };
        if !is_async || i != last {
            cx.error(
                Diagnostic::error(
                    format!("parameter `{}` of C function `{name}`: a `Completion<R>` is the last parameter of an async C function", p.name.name),
                    p.ty.span,
                )
                .with_note(format!("`declare c(\"lib\") async function {name}(…, done: Completion<R>): void;` is called without it, as a `Promise<R>` that native code completes through velt.h")),
            );
            continue;
        }
        if !matches!(cx.ty.kind(ret), TyKind::Unit) {
            let at = sig.ret.as_ref().map_or(sig.name.span, |t| t.span);
            let shown = cx.display(ret);
            cx.error(
                Diagnostic::error(
                    format!("async C function `{name}` takes a `Completion<R>`, so it returns `void`, not `{shown}`"),
                    at,
                )
                .with_note("the C function returns at once; its result is `R`, which native code completes the call with (`velt_complete`)"),
            );
        }
        let written = completion_result(&p.ty);
        let at = written.map_or(p.ty.span, |w| w.span);
        let owned = match cx.ty.kind(r) {
            TyKind::Str => Some(("string", 2)),
            TyKind::Array(e) if matches!(cx.ty.kind(*e), TyKind::Int(IntTy::U8)) => {
                Some(("u8[]", 1))
            }
            _ => None,
        };
        if let Some((word, kind)) = owned {
            if written.map(owned_kind) != Some(kind) {
                cx.error(
                    Diagnostic::error(
                        format!("write the result of `{name}`'s `Completion` as `{word}`"),
                        at,
                    )
                    .with_note("an owned result's bytes are taken from the block native code made (a string's checked as UTF-8), which its call knows from the type as written"),
                );
            }
            continue;
        }
        let ok = matches!(cx.ty.kind(r), TyKind::Unit)
            || cx.is_c_struct_ty(r)
            || super::c_sig::crossing_ty(cx, r).is_some();
        if !ok {
            let shown = cx.display(r);
            cx.error(
                Diagnostic::error(
                    format!("`{name}` can't be completed with `{shown}`: it cannot cross from C"),
                    at,
                )
                .with_note("a completion's result is what a C function returns (a number, `bool`, `Ptr<T>`, a C struct), `void`, or an owned `u8[]` or `string` made with `velt_alloc`"),
            );
        }
    }
}
