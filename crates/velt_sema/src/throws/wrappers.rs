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
//! errors. So where a function may give back a wrapper as the type parameter of one of its
//! parameters (`f: T`, `f?: T`, `o: { fn: T }`), `T` is the argument's type with the errors of a
//! call through `any` (`any_calls`), as a function held as `any` and converted to a function type
//! written in the program has them. In a program whose calls through `any` throw nothing it stays
//! the argument's type. So does one bounded by a function type without a type parameter or an `any`
//! in it (`T extends (n: number) => string`): it is its bound, as which the body calls it.
//!
//! A function may give back a wrapper if it casts a value to `T`, returns a value held as `any`, or
//! names a function that may ([`Wrapped::of`]: `outer(f) { return limited(f); }`). What a call
//! reaches through a value or an interface of the program isn't known: there any of its functions
//! may be it. One of std (`new Set()`) gives back none. All this is told by the source alone, before any body is checked, so a call's type doesn't
//! depend on which body was checked first. Too many only widens what a `catch` takes.

use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_common::{FileId, Span};
use velt_syntax::ast::{self, ExprKind as E, TypeExprKind as K};
use velt_syntax::visit::{self, Visit};

use crate::body::expr::args::Callable;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::types;

/// The parameters (by name's span) whose type names a type parameter that their function may give
/// a wrapper back as, and those of every other function of the program.
#[derive(Default)]
pub(crate) struct Wrapped {
    marked: FxHashSet<Span>,
    others: FxHashSet<Span>,
    /// The files of std, whose functions give back no wrapper of the program's.
    std: FxHashSet<FileId>,
}

/// A function with a type parameter `T` in the type of its parameters `params`.
struct Generic<'a> {
    name: &'a str,
    params: Vec<Span>,
    wraps: bool,
    body: Body<'a>,
}

/// What the program's source has of functions and of other names for them.
#[derive(Default)]
struct Found<'a> {
    generics: Vec<Generic<'a>>,
    /// `const other = name`, `{ other: name }`, `import { name as other }`.
    aliases: Vec<(&'a str, &'a str)>,
    others: FxHashSet<Span>,
}

/// What a function's body does that may give back a wrapper as its type parameter `param`.
struct Body<'a> {
    param: &'a str,
    casts: bool,
    /// The locals declared `any`, and what is returned by name.
    anys: FxHashSet<&'a str>,
    returned: FxHashSet<&'a str>,
    /// Every name in it, called or not.
    names: FxHashSet<&'a str>,
}

/// The name that is all of the type `t`.
fn plain_name(t: &ast::TypeExpr) -> Option<&str> {
    match &t.kind {
        K::Named { path, args } if args.is_empty() && path.len() == 1 => Some(&path[0].name),
        _ => None,
    }
}

/// Is `name` anywhere in type `t`?
fn mentions(t: &ast::TypeExpr, name: &str) -> bool {
    struct Mentions<'n>(&'n str, bool);
    impl<'a> Visit<'a> for Mentions<'_> {
        fn ty(&mut self, t: &'a ast::TypeExpr) {
            self.1 |= plain_name(t) == Some(self.0);
        }
    }
    let mut found = Mentions(name, false);
    visit::walk_type_expr(t, &mut found);
    found.1
}

/// The name a value is read by: `f`, or the last of `a.b.f`.
fn read_name(e: &ast::Expr) -> Option<&str> {
    match &e.kind {
        E::Ident(i) => Some(&i.name),
        E::Member { prop, .. } => Some(&prop.name),
        _ => None,
    }
}

impl<'a> Visit<'a> for Body<'a> {
    fn expr(&mut self, e: &'a ast::Expr) {
        if let E::Cast { ty, .. } = &e.kind {
            self.casts |= plain_name(ty) == Some(self.param);
        }
        self.names.extend(read_name(e));
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        let any = (v.ty.as_ref()).is_some_and(|t| plain_name(t) == Some("any"));
        if let (true, ast::PatternKind::Ident(i)) = (any, &v.pattern.kind) {
            self.anys.insert(&i.name);
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::Return(Some(e)) = &s.kind {
            match &e.kind {
                E::Cast { ty, .. } => self.casts |= plain_name(ty) == Some("any"),
                _ => self.returned.extend(read_name(e)),
            }
        }
    }
}

/// A function as written: a declared one, a method or a generic arrow.
struct Written<'a> {
    name: &'a str,
    type_params: &'a [ast::GenericParam],
    params: Vec<(Span, &'a ast::TypeExpr)>,
    ret: Option<&'a ast::TypeExpr>,
}

impl<'a> Written<'a> {
    fn declared(sig: &'a ast::FnSig) -> Self {
        Written {
            name: &sig.name.name,
            type_params: &sig.generics,
            params: sig.params.iter().map(|p| (p.name.span, &p.ty)).collect(),
            ret: sig.ret.as_ref(),
        }
    }

    /// Its type parameters in the types of its parameters, each with those parameters and what the
    /// body does, which `walk` visits.
    fn generics(&self, walk: &dyn Fn(&mut Body<'a>)) -> Vec<Generic<'a>> {
        let one = |g: &'a ast::GenericParam| {
            let param = g.name.name.as_str();
            let of = self.params.iter().filter(|p| mentions(p.1, param));
            let params: Vec<Span> = of.map(|p| p.0).collect();
            let gives = self.ret.is_none_or(|t| mentions(t, param));
            if params.is_empty() || !gives {
                return None;
            }
            let mut body = Body {
                param,
                casts: false,
                anys: Default::default(),
                returned: Default::default(),
                names: Default::default(),
            };
            walk(&mut body);
            Some(Generic {
                name: self.name,
                params,
                wraps: body.casts || !body.anys.is_disjoint(&body.returned),
                body,
            })
        };
        self.type_params.iter().filter_map(one).collect()
    }
}

/// What the function of `sig` and `body` does that decides whether it may give back a wrapper
/// (module docs), to compare it before and after an edit.
pub(crate) fn gives_wrappers(sig: &ast::FnSig, body: &ast::Block) -> (bool, Vec<String>) {
    let found = Written::declared(sig).generics(&|v| visit::walk_block(body, v));
    let mut names: Vec<String> = (found.iter())
        .flat_map(|g| g.body.names.iter().map(|n| n.to_string()))
        .collect();
    names.sort_unstable();
    names.dedup();
    (found.iter().any(|g| g.wraps), names)
}

impl<'a> Found<'a> {
    fn alias(&mut self, name: &'a str, of: &'a ast::Expr) {
        self.aliases.extend(read_name(of).map(|of| (name, of)));
        self.arrow(name, of);
    }

    /// `e`, if it is a generic arrow (a method of an object literal is one), whose name is `name`.
    fn arrow(&mut self, name: &'a str, e: &'a ast::Expr) {
        let E::Arrow {
            type_params,
            params,
            ret,
            body,
            ..
        } = &e.kind
        else {
            return;
        };
        let typed = params
            .iter()
            .filter_map(|p| Some((p.name.span, p.ty.as_ref()?)));
        let written = Written {
            name,
            type_params,
            params: typed.collect(),
            ret: ret.as_ref(),
        };
        self.others.extend(written.params.iter().map(|p| p.0));
        self.generics.extend(written.generics(&|v| match body {
            ast::ArrowBody::Expr(e) => visit::walk_expr(e, v),
            ast::ArrowBody::Block(b) => visit::walk_block(b, v),
        }));
    }
}

impl<'a> Visit<'a> for Found<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Import(i) = &item.kind {
            let renamed = (i.names.iter()).filter_map(|n| Some((n.alias.as_ref()?, &n.name)));
            self.aliases
                .extend(renamed.map(|(a, n)| (a.name.as_str(), n.name.as_str())));
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        self.others.extend(sig.params.iter().map(|p| p.name.span));
        let of = Written::declared(sig).generics(&|v| visit::walk_block(body, v));
        self.generics.extend(of);
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (ast::PatternKind::Ident(i), Some(init)) = (&v.pattern.kind, &v.init) {
            self.alias(&i.name, init);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.arrow("", e);
        if let E::Object(props) = &e.kind {
            for p in props {
                if let ast::ObjectProp::KeyValue(k, v) = p {
                    self.alias(&k.name, v);
                }
            }
        }
    }
}

impl Wrapped {
    /// The functions that may give back a wrapper: those that make one, and those that name one of
    /// these, by any of its names.
    fn of(found: Found, std: FxHashSet<FileId>) -> Self {
        let mut marked = FxHashSet::default();
        let mut names: FxHashSet<&str> = FxHashSet::default();
        let mut left = found.generics;
        loop {
            let (now, still): (Vec<_>, Vec<_>) =
                (left.into_iter()).partition(|g| g.wraps || !names.is_disjoint(&g.body.names));
            let before = names.len();
            for g in &now {
                marked.extend(&g.params);
                names.insert(g.name);
            }
            for (other, name) in &found.aliases {
                if names.contains(name) {
                    names.insert(other);
                }
            }
            left = still;
            if now.is_empty() && names.len() == before {
                break;
            }
        }
        Wrapped {
            others: &found.others - &marked,
            marked,
            std,
        }
    }

    /// May the call of a function with the parameter whose name is at `param` give back a wrapper?
    fn may(&self, param: Span) -> bool {
        let unknown = !self.others.contains(&param) && !self.std.contains(&param.file);
        self.marked.contains(&param) || !self.marked.is_empty() && unknown
    }
}

impl Ctx<'_> {
    /// What the source of the program's own functions tells of the wrappers they give back.
    fn wrapped_params(&mut self) -> Rc<Wrapped> {
        if let Some(found) = &self.wrapped_params {
            return found.clone();
        }
        let mut found = Found::default();
        for m in self.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut found);
        }
        let std = self.modules.iter().filter(|m| m.is_std).map(|m| m.file);
        let found = Rc::new(Wrapped::of(found, std.collect()));
        self.wrapped_params = Some(found.clone());
        found
    }
}

impl FnCx<'_, '_> {
    /// The type arguments `args` of a call of `c`, those that a wrapper is given back as with what it
    /// may throw (module docs).
    pub(crate) fn wrapper_errors(&mut self, c: &Callable, args: Vec<TyId>) -> Vec<TyId> {
        let mut slots: Vec<Option<TyId>> = args.iter().copied().map(Some).collect();
        self.wrapper_slots(c, &mut slots);
        (slots.into_iter().zip(args))
            .map(|(s, a)| s.unwrap_or(a))
            .collect()
    }

    /// [`Self::wrapper_errors`] of the type arguments known so far, for an argument whose own type
    /// comes from theirs.
    pub(crate) fn wrapper_slots(&mut self, c: &Callable, args: &mut [Option<TyId>]) {
        if !(args.iter().flatten()).any(|&t| matches!(self.cx.ty.kind(t), TyKind::FnPtr { .. })) {
            return;
        }
        let mut given = vec![];
        types::collect_params(&self.cx.ty, c.ret, &mut given);
        for p in &c.params {
            let mut named = vec![];
            types::collect_params(&self.cx.ty, p.ty, &mut named);
            for k in named.into_iter().filter(|k| given.contains(k)) {
                let t = args.get(k as usize).copied().flatten();
                if let Some(t) = t.and_then(|t| self.wrapper_type(c, p.span, k as usize, t)) {
                    args[k as usize] = Some(t);
                }
            }
        }
    }

    /// The type `t` of type parameter `k` of `c`, in the type of its parameter whose name is at
    /// `param`, with the errors of a wrapper: `None` where it stays as it is.
    fn wrapper_type(&mut self, c: &Callable, param: Span, k: usize, t: TyId) -> Option<TyId> {
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.cx.ty.kind(t).clone()
        else {
            return None;
        };
        let bound = c.constraints.get(k).copied().flatten();
        if bound.is_some_and(|b| self.cx.exact_fn_bound(b))
            || !self.cx.wrapped_params().may(param)
            || !self.cx.any_calls_now()
        {
            return None;
        }
        let throws = self.cx.any_type()?;
        // The promise of an async wrapper rejects with its errors.
        let ret = self.open_promise_error(ret);
        Some(self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        }))
    }
}
