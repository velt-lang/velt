//! The errors of a wrapper given back as the type of the function it wraps (#6528):
//!
//! ```ts
//! function limited<T extends (...a: any[]) => any>(f: T): T {
//!   return ((...a: any[]) => { if (++n > 1) throw new RangeError("limit"); return f(...a); }) as T;
//! }
//! const g = limited((s: string) => s);
//! try { g("a"); g("b"); } catch (e) { … }
//! ```
//!
//! What the wrapper throws of its own is no part of what `f` throws, which is all that the type of
//! the argument says: the `catch` would miss the `RangeError`. TypeScript's type says nothing about
//! errors. So where a function casts a value to the type parameter of one of its parameters, `T` is
//! the argument's type with the errors of a call through `any` (`any_calls`), as a function held as
//! `any` and converted to a function type written in the program has them. In a program whose calls
//! through `any` throw nothing it stays the argument's type. So does one bounded by a function type
//! without a type parameter or an `any` in it (`T extends (n: number) => string`): it is its bound,
//! as which the body calls it.

use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, TypeExprKind as K};
use velt_syntax::visit::{self, Visit};

use crate::body::expr::args::Callable;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// The parameters (by name's span) of a type parameter's type that their function casts to.
#[derive(Default)]
struct Wrapped(FxHashSet<Span>);

/// Is a value cast to the type parameter `name` met?
struct CastsTo<'a> {
    name: &'a str,
    found: bool,
}

/// The name that is all of the type `t`.
fn plain_name(t: &ast::TypeExpr) -> Option<&str> {
    match &t.kind {
        K::Named { path, args } if args.is_empty() && path.len() == 1 => Some(&path[0].name),
        _ => None,
    }
}

impl<'a> Visit<'a> for CastsTo<'_> {
    fn expr(&mut self, e: &'a ast::Expr) {
        if let E::Cast { ty, .. } = &e.kind {
            self.found |= plain_name(ty) == Some(self.name);
        }
    }
}

/// Does the function of `sig` and `body` cast a value to the type parameter of one of its
/// parameters?
pub(crate) fn casts_to_params(sig: &ast::FnSig, body: &ast::Block) -> bool {
    let mut found = Wrapped::default();
    found.function(sig, body);
    !found.0.is_empty()
}

impl<'a> Visit<'a> for Wrapped {
    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        for g in &sig.generics {
            let of = |p: &&ast::Param| plain_name(&p.ty) == Some(&g.name.name);
            let mut params = sig.params.iter().filter(of).peekable();
            if params.peek().is_none() {
                continue;
            }
            let mut casts = CastsTo {
                name: &g.name.name,
                found: false,
            };
            visit::walk_block(body, &mut casts);
            if casts.found {
                self.0.extend(params.map(|p| p.name.span));
            }
        }
    }
}

impl Ctx<'_> {
    /// The parameters whose function casts to their type parameter, of the program's own functions.
    fn wrapped_params(&mut self) -> Rc<FxHashSet<Span>> {
        if let Some(found) = &self.wrapped_params {
            return found.clone();
        }
        let mut found = Wrapped::default();
        for m in self.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut found);
        }
        let found = Rc::new(found.0);
        self.wrapped_params = Some(found.clone());
        found
    }
}

impl FnCx<'_, '_> {
    /// The type arguments `args` of a call of `c`, those that a wrapper is given back as with what it
    /// may throw (module docs).
    pub(crate) fn wrapper_errors(&mut self, c: &Callable, mut args: Vec<TyId>) -> Vec<TyId> {
        for p in &c.params {
            let TyKind::Param(k) = *self.cx.ty.kind(p.ty) else {
                continue;
            };
            let Some(&t) = args.get(k as usize) else {
                continue;
            };
            let TyKind::FnPtr {
                params, ret, rest, ..
            } = self.cx.ty.kind(t).clone()
            else {
                continue;
            };
            let bound = c.constraints.get(k as usize).copied().flatten();
            if bound.is_some_and(|b| self.cx.exact_fn_bound(b)) {
                continue;
            }
            if !self.cx.wrapped_params().contains(&p.span) || !self.cx.any_calls_now() {
                continue;
            }
            let Some(throws) = self.cx.any_type() else {
                continue;
            };
            args[k as usize] = self.cx.ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            });
        }
        args
    }
}
