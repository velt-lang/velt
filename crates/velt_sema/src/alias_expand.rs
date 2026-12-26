//! Type aliases expanded where they are used: an alias's body at its arguments, deferred
//! (`TyOp::Alias`) while a form in it needs an argument that is still a type parameter (#934),
//! and the type parameters of the functions around an alias declared in a generic body (#350).

use velt_common::Span;
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::TyId;
use crate::resolve::TyEnv;
use crate::type_defaults::DefaultsOf;

impl Ctx<'_> {
    /// The arguments for the enclosing functions' type parameters an alias declared in a
    /// generic body takes (`AliasInfo::outer`), at a use in `env`; `None` where one isn't known.
    pub(crate) fn outer_alias_args(&mut self, a: u32, env: &TyEnv) -> Option<Vec<TyId>> {
        let outer = self.aliases[a as usize].outer.clone();
        let mut out = vec![];
        for n in &outer {
            let i = env.params.iter().rposition(|p| p == n)?;
            let p = self.ty.param(i as u32);
            out.push(match env.args.is_empty() {
                true => p,
                false => self.subst(p, &env.args),
            });
        }
        Some(out)
    }

    /// Alias `a` written at `t` with the resolved type arguments `args`.
    pub(crate) fn alias_written(&mut self, a: u32, args: Vec<TyId>, t: &ast::TypeExpr) -> TyId {
        let body = self.aliases[a as usize].decl.ty.span;
        self.fn_sites.alias_written.insert(t.span, body);
        let ty = self.alias_expanded(a, args, t, body);
        // A file with only imported aliases has no site of its own: what is stored into a type
        // written there goes to the sites in the alias's body.
        if self.fn_sites.by_file.contains_key(&body.file) {
            self.fn_sites.by_file.entry(t.span.file).or_default();
        }
        ty
    }

    /// [`Self::alias_written`] of an alias whose type is written at `body`.
    fn alias_expanded(&mut self, a: u32, args: Vec<TyId>, t: &ast::TypeExpr, body: Span) -> TyId {
        // Its C pointers' pointees are checked at the outermost use, where the type arguments
        // were chosen: an alias in another alias's body, or a conditional one, is expanded
        // with them, and its own span is in the alias's file. An alias without type arguments
        // expands the same everywhere: checked once, at its declaration (#3094).
        let outermost = self.type_level.alias_site.is_none();
        if !outermost {
            return self.expand_alias(a, args, t);
        }
        // Where the type arguments a pointee in the expansion names were chosen: this use, or,
        // for an alias without them, its declaration (`type RC = C<string>`).
        let at = match args.is_empty() {
            true => body,
            false => t.span,
        };
        let site = self.type_level.ptr_site.replace(at);
        let refusals = self.type_level.ptr_refusals;
        let ty = self.expand_alias(a, args, t);
        self.type_level.ptr_site = site;
        // A pointee the expansion refused is reported; others are found in the type it made.
        let check = match at == body {
            true => !std::mem::replace(&mut self.aliases[a as usize].pointees_checked, true),
            false => true,
        };
        if check && self.type_level.ptr_refusals == refusals {
            self.alias_pointees(ty, at);
        }
        ty
    }

    /// Alias `a` with the type arguments `args`, mentioned at `t`. Mentioned again in the outermost
    /// alias it is the same type, and its mistakes are reported (`type_level::Mentioned`).
    pub(crate) fn expand_alias(&mut self, a: u32, args: Vec<TyId>, t: &ast::TypeExpr) -> TyId {
        if self.aliases[a as usize].expanding {
            self.type_level.mentioned.open += 1;
            return self.expand_mention(a, args, t);
        }
        let given = [
            self.type_level.deferring > 0,
            self.fn_sites.async_ret,
            self.fn_sites.generator_ret,
        ];
        let key = (a, args, given);
        if let Some(&ty) = self.type_level.mentioned.types.get(&key) {
            return ty;
        }
        let open = self.type_level.mentioned.open;
        let ty = self.expand_mention(a, key.1.clone(), t);
        let info = &self.aliases[a as usize];
        // A wrong number of type arguments is reported at each mention.
        let given_all = key.1.len() == info.outer.len() + info.decl.generics.len();
        let known = open == self.type_level.mentioned.open && (given_all || ty != self.ty.error);
        if known && self.type_level.alias_site.is_some() {
            self.type_level.mentioned.types.insert(key, ty);
        }
        ty
    }

    fn expand_mention(&mut self, a: u32, mut args: Vec<TyId>, t: &ast::TypeExpr) -> TyId {
        let info = &self.aliases[a as usize];
        let (module, decl) = (info.module, info.decl);
        let outer: Vec<TyId> = args.drain(..info.outer.len().min(args.len())).collect();
        if self.aliases[a as usize].expanding {
            self.type_level.expanded.self_uses += 1;
            // With its defaults (`type D<T = number> = string | T | D[]`).
            let own = self.with_defaults(DefaultsOf::Alias(a), module, &decl.generics, args);
            let full = [outer, own].concat();
            if let Some(own) = self.recursive_union_ref(a, &full, t.span) {
                return own;
            }
            let d =
                crate::recursive_aliases::self_reference(&self.alias_blocked, &decl.name, t.span);
            self.error(d);
            return self.ty.error;
        }
        let mut args = self.with_defaults(DefaultsOf::Alias(a), module, &decl.generics, args);
        let (name, takes) = (&decl.name.name, decl.generics.len());
        if self.scopes[module].is_std && self.errors_left_out(name, takes, &args, t) {
            args.truncate(takes);
        }
        if args.len() != takes {
            self.arity_error(&decl.name.name, decl.generics.len(), args.len(), t);
            return self.ty.error;
        }
        self.error_param_args(DefaultsOf::Alias(a), &decl.name.name, &mut args, t);
        let args = [outer, args].concat();
        if let Some(own) = self.recursive_union(a, args.clone(), t.span) {
            return own;
        }
        self.alias_once(a, args, t.span)
    }

    /// [`Self::alias_body`], resolved once where the alias is the same type wherever it is
    /// written: an alias that names another twice, which names a third twice, … doubled the
    /// work at each (#5969). Not one that reported something (at each use), that waits for a
    /// type parameter, that meets itself, or that is part of a recursive union without members
    /// yet. `Kind | string` is another type where enums are kept (`union_keeping_enums`).
    fn alias_once(&mut self, a: u32, args: Vec<TyId>, span: Span) -> TyId {
        let state = &mut self.type_level;
        if state.expanded.modules != self.modules.len() {
            state.expanded.modules = self.modules.len();
            state.expanded.types.clear();
        }
        let same = state.expanded.recursions == 0
            && state.callable_params.is_empty()
            && !self.checking_unused_aliases
            && !args.iter().any(|&x| self.has_type_params(x));
        if !same {
            return self.alias_body(a, args, span);
        }
        let key = (a, self.type_level.keeps_enums, args.clone());
        if let Some((t, sites)) = self.type_level.expanded.types.get(&key) {
            self.fn_sites.add_resolved(sites);
            return *t;
        }
        let (reported, met) = (self.diags.len(), self.type_level.expanded.self_uses);
        let open = std::mem::replace(&mut self.type_level.open_union, false);
        let (t, sites) = self.resolving_sites(|cx| cx.alias_body(a, args, span));
        let lost = std::mem::replace(&mut self.type_level.open_union, open);
        self.type_level.open_union |= lost;
        let as_anywhere = !lost
            && self.diags.len() == reported
            && self.type_level.expanded.self_uses == met
            && !self.has_type_params(t)
            && !self.ty.has_error(t);
        if as_anywhere {
            self.type_level.expanded.types.insert(key, (t, sites));
        }
        t
    }

    /// The body of alias `a` (with as many `args` as it has parameters) at `args`, used at
    /// `span`. A conditional, mapped, indexed access or template literal type in it that needs
    /// an argument that is still a type parameter makes it the deferred `TyKind::Op` (#934).
    pub(crate) fn alias_body(&mut self, a: u32, args: Vec<TyId>, span: Span) -> TyId {
        crate::check_work::add_alias_body();
        let info = &self.aliases[a as usize];
        let decl = info.decl;
        let module = info.module;
        let own = decl.generics.iter().map(|g| g.name.name.clone());
        let names: Vec<String> = info.outer.iter().cloned().chain(own).collect();
        self.aliases[a as usize].used = true;
        self.aliases[a as usize].expanding = true;
        let mut env = TyEnv::new(module, &names);
        env.args = args.clone();
        let outermost = self.type_level.alias_site.is_none();
        if outermost {
            self.type_level.alias_site = Some(span);
        }
        let defer = !self.checking_unused_aliases && args.iter().any(|x| self.has_type_params(*x));
        if defer {
            self.type_level.deferring += 1;
        }
        let outer_stuck = std::mem::replace(&mut self.type_level.stuck, false);
        let reported = self.diags.len();
        self.decl_spelling += 1;
        let mut body = self.resolve_type(&decl.ty, &env);
        let mut stuck = std::mem::replace(&mut self.type_level.stuck, outer_stuck);
        let calls = call_parts(&decl.ty);
        if stuck && defer && !calls.is_empty() {
            // `((props: F<T>) => R) & { __setup: S<T> }` (a function with properties, #921):
            // only its call signature's parameter types wait for the arguments, so a generic
            // body can build and use the value (`const f = fn as A<T>; f.__setup = …`).
            self.forget_reported(reported);
            self.type_level.stuck = false;
            let outer = std::mem::replace(&mut self.type_level.callable_params, calls);
            body = self.resolve_type(&decl.ty, &env);
            self.type_level.callable_params = outer;
            stuck = std::mem::replace(&mut self.type_level.stuck, outer_stuck);
        }
        if stuck && defer && has_function(&decl.ty) {
            // `Partial<S> | ((s: S) => Partial<S>)`: each form waits on its own, as where the union
            // is written in place, so a generic body can tell the function from the rest (#6530).
            self.forget_reported(reported);
            let outer = std::mem::replace(&mut self.type_level.deferring, 0);
            env.args.clear();
            body = self.resolve_type(&decl.ty, &env);
            self.type_level.deferring = outer;
            stuck = std::mem::replace(&mut self.type_level.stuck, outer_stuck);
            stuck |= self.diags.len() > reported;
        }
        self.decl_spelling -= 1;
        if defer {
            self.type_level.deferring -= 1;
        }
        if outermost {
            self.type_level.alias_site = None;
            self.type_level.mentioned.types.clear();
        }
        self.aliases[a as usize].expanding = false;
        if stuck {
            // Evaluated again, and reported, once the arguments are known.
            self.forget_reported(reported);
            return self.deferred_alias(a, args, span);
        }
        let top = matches!(self.scopes[module].items.get(&decl.name.name), Some(crate::ctx::Item::Alias(x)) if *x == a);
        if names.is_empty() && top {
            self.gen
                .binding
                .alias_homes
                .entry(body)
                .or_insert_with(|| (module, decl.name.name.clone(), false));
        }
        if names.is_empty() && self.is_structural(body) {
            // `type Shape = { ... } | { ... }`: messages call the union `Shape`.
            self.alias_names
                .entry(body)
                .or_insert_with(|| decl.name.name.clone());
        }
        if self.mixes_nothings(body, &args) {
            self.err(
                "this alias keeps a `P | null` of a type argument that allows `undefined`, whose `undefined` it could not tell from its own `null` yet (#930)",
                span,
            );
            return self.ty.error;
        }
        let t = self.subst(body, &args);
        self.reduce_known_intersection(t)
    }

    /// Takes back the diagnostics after the first `reported`, and the expansions, some of which
    /// reported them.
    fn forget_reported(&mut self, reported: usize) {
        self.diags.truncate(reported);
        self.type_level.mentioned.types.clear();
    }
}

/// Is `t` a union with a function type among its members?
fn has_function(t: &ast::TypeExpr) -> bool {
    let ast::TypeExprKind::Union(members) = &t.kind else {
        return false;
    };
    (members.iter()).any(|m| matches!(m.kind, ast::TypeExprKind::Function { .. }))
}

/// The spans of the function types among the parts of `t` when it is an intersection of them
/// with other parts (a callable object type: `((p: P) => R) & { x: X }`); empty otherwise.
fn call_parts(t: &ast::TypeExpr) -> Vec<Span> {
    let ast::TypeExprKind::Intersection(parts) = &t.kind else {
        return vec![];
    };
    let calls: Vec<Span> = (parts.iter())
        .filter(|p| matches!(p.kind, ast::TypeExprKind::Function { .. }))
        .map(|p| p.span)
        .collect();
    match calls.len() < parts.len() {
        true => calls,
        false => vec![],
    }
}

/// Resolve every type alias that nothing expanded, so its errors are reported too
/// (`type X = Nope;` used nowhere is still an error, as in TypeScript). Aliases that are used
/// were checked at their uses.
pub(crate) fn check_unused_aliases(cx: &mut Ctx) {
    cx.checking_unused_aliases = true;
    for a in 0..cx.aliases.len() {
        if cx.aliases[a].used {
            continue;
        }
        let (module, decl) = (cx.aliases[a].module, cx.aliases[a].decl);
        // A recursive union alias is checked as its union (`crate::recursive_unions`).
        if decl.generics.is_empty()
            && cx.aliases[a].outer.is_empty()
            && cx
                .recursive_union(a as u32, vec![], decl.name.span)
                .is_some()
        {
            continue;
        }
        let mut names: Vec<String> = decl.generics.iter().map(|g| g.name.name.clone()).collect();
        cx.aliases[a].used = true;
        cx.aliases[a].expanding = true;
        // An alias of a generic function type that nothing uses as a type is fine: constants
        // of it are generic functions (`generic_arrows::typed`). Its function type is checked
        // with the type parameters in scope; a use elsewhere reports the form.
        let ty = match &decl.ty.kind {
            ast::TypeExprKind::GenericFunction { type_params, ty } => {
                names.extend(type_params.iter().map(|g| g.name.name.clone()));
                &**ty
            }
            _ => &decl.ty,
        };
        cx.resolve_type(ty, &TyEnv::new(module, &names));
        cx.aliases[a].expanding = false;
    }
    cx.checking_unused_aliases = false;
}
