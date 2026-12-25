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
//! may be it. One of std (`new Set()`) gives back none. All this is told by the source alone, before
//! any body is checked, so a call's type doesn't depend on which body was checked first. Too many
//! only widens what a `catch` takes. What the source doesn't show, the check of the bodies finds by
//! the types ([`found`]).

mod found;

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};
use velt_syntax::ast::{self, ExprKind as E, TypeExprKind as K};
use velt_syntax::visit::{self, Visit};

use crate::body::expr::args::Callable;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::types;

pub(crate) use found::Wraps;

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
    /// The locals that are `any`, and what is returned by name.
    anys: FxHashSet<&'a str>,
    returned: FxHashSet<&'a str>,
    /// The functions inside it, whose `return`s and locals are their own.
    inner: Vec<Span>,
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

/// The expressions one of which `e` is the value of: `r` and `f` of `(on ? r! : f)`.
fn given(e: &ast::Expr) -> Vec<&ast::Expr> {
    let (mut left, mut found) = (vec![e], vec![]);
    while let Some(e) = left.pop() {
        match &e.kind {
            E::Paren(e) | E::NonNull(e) => left.push(e),
            E::Cond { then, els, .. } => left.extend([&**then, &**els]),
            E::Binary {
                op: ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                lhs,
                rhs,
            } => left.extend([&**lhs, &**rhs]),
            _ => found.push(e),
        }
    }
    found
}

/// Is `e` written `… as any`?
fn as_any(e: &ast::Expr) -> bool {
    matches!(&e.kind, E::Cast { ty, .. } if plain_name(ty) == Some("any"))
}

impl Body<'_> {
    fn own(&self, at: Span) -> bool {
        !(self.inner.iter()).any(|f| f.lo <= at.lo && at.hi <= f.hi)
    }
}

impl<'a> Visit<'a> for Body<'a> {
    fn function(&mut self, _: &'a ast::FnSig, body: &'a ast::Block) {
        self.inner.push(body.span);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if matches!(e.kind, E::Arrow { .. }) {
            self.inner.push(e.span);
        }
        if let E::Cast { ty, .. } = &e.kind {
            self.casts |= plain_name(ty) == Some(self.param);
        }
        self.names.extend(read_name(e));
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        let any = match (&v.ty, &v.init) {
            (Some(t), _) => plain_name(t) == Some("any"),
            (None, Some(e)) => given(e).into_iter().any(as_any),
            _ => false,
        };
        let any = any && self.own(v.span);
        if let (true, ast::PatternKind::Ident(i)) = (any, &v.pattern.kind) {
            self.anys.insert(&i.name);
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let (true, ast::StmtKind::Return(Some(e))) = (self.own(s.span), &s.kind) {
            for e in given(e) {
                self.casts |= as_any(e);
                self.returned.extend(read_name(e));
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
                inner: vec![],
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
            ret: ret.as_deref(),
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
        // What a name being one of a wrapper's makes one: the functions that name it, and its other
        // names. Each is looked at once, so a chain of functions costs its length.
        let mut named: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        let mut other_names: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
        let mut left = vec![];
        for (i, g) in found.generics.iter().enumerate() {
            for &name in &g.body.names {
                named.entry(name).or_default().push(i);
            }
            if g.wraps {
                left.push(i);
            }
        }
        for (other, name) in &found.aliases {
            other_names.entry(name).or_default().push(other);
        }
        let mut marked = FxHashSet::default();
        let mut wraps = vec![false; found.generics.len()];
        let mut names: FxHashSet<&str> = FxHashSet::default();
        while let Some(i) = left.pop() {
            if std::mem::replace(&mut wraps[i], true) {
                continue;
            }
            marked.extend(&found.generics[i].params);
            let mut of = vec![found.generics[i].name];
            while let Some(name) = of.pop() {
                if names.insert(name) {
                    left.extend(named.get(name).into_iter().flatten());
                    of.extend(other_names.get(name).into_iter().flatten());
                }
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
        self.marked.contains(&param) || !self.marked.is_empty() && !self.knows(param)
    }

    /// Is `param` a parameter of a function of the program, or of std?
    fn knows(&self, param: Span) -> bool {
        self.marked.contains(&param) || self.others.contains(&param) || self.of_std(param)
    }

    /// Is it one of std, whose functions give back no wrapper of the program's?
    fn of_std(&self, param: Span) -> bool {
        self.std.contains(&param.file)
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
    /// Gives the type arguments of the call of `c` at `call` known so far (`args`) that a wrapper is
    /// given back as what it may throw (module docs). True when one changed.
    pub(crate) fn wrapper_errors(
        &mut self,
        c: &Callable,
        args: &mut [Option<TyId>],
        call: Span,
    ) -> bool {
        let mut changed = false;
        // A body's own type parameter too: it may give back what the call gives back.
        let of = |t: TyId| {
            matches!(self.cx.ty.kind(t), TyKind::FnPtr { .. }) || self.cx.has_type_params(t)
        };
        if !args.iter().flatten().any(|&t| of(t)) {
            return false;
        }
        let off = self.cx.fn_sites.seeds.wrappers_off.contains(&call);
        let mut given = vec![];
        types::collect_params(&self.cx.ty, c.ret, &mut given);
        for p in &c.params {
            let mut named = vec![];
            types::collect_params(&self.cx.ty, p.ty, &mut named);
            for k in named.into_iter().filter(|k| given.contains(k)) {
                let k = k as usize;
                let Some(old) = args.get(k).copied().flatten() else {
                    continue;
                };
                self.note_wrapper_passed(p.span, old);
                if off {
                    continue;
                }
                let new = self.wrapper_type(c, p.span, k, old);
                if let Some(t) = new.filter(|t| *t != old) {
                    self.cx.fn_sites.wraps.widened.push((call, t));
                    changed = true;
                    args[k] = Some(t);
                }
            }
        }
        changed
    }

    /// May a call of `c` give back a wrapper as the type of an argument (module docs)?
    pub(crate) fn may_wrap(&mut self, c: &Callable) -> bool {
        c.params.iter().any(|p| self.cx.wraps_so_far(p.span))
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
            || !self.cx.may_wrap(param)
            || !self.cx.any_calls_now()
        {
            return None;
        }
        let throws = self.cx.any_type()?;
        // An async wrapper rejects with what it throws.
        let ret = match self.cx.rejection_error(ret) {
            Some(_) => self.cx.with_rejection_error(ret, throws),
            None => ret,
        };
        Some(self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        }))
    }
}
