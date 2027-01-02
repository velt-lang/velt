//! Type-level forms written in a generic definition (not in an alias) that need its type
//! parameters (#350): `{ [K in keyof M]: Topic<M[K]> }` in a generic function's signature,
//! `T[K]`, `keyof T`, `Partial<T>`. Such a form is the deferred `TyOp::Inline` over the
//! definition's type parameters, evaluated again at every instantiation with the arguments
//! known, as a generic alias's body is (`Ctx::alias_body`). Two forms that are one by position
//! ([`super::positional`]) are one type over their own parameters: `{} as { [K in keyof M]: V }` is the
//! declared return type, and `A[B]` of a generic function is the `T[K]` its caller has once `T` and `K`
//! are put in.

use rustc_hash::FxHashMap;

use velt_common::Span;
use velt_syntax::ast;

use super::positional::{Numbers, Positional};
use crate::ctx::Ctx;
use crate::hir::{Mentions, TyId, TyKind, TyOp};
use crate::resolve::TyEnv;

/// The module of a form that is the same in each.
const ANY_MODULE: usize = usize::MAX;

/// One form, as written where it was found first.
#[derive(Clone)]
pub(crate) struct Form {
    module: usize,
    params: Vec<String>,
    this_ty: Option<TyId>,
    ty: ast::TypeExpr,
    /// The requirement of a read `x[k]` (`Intrinsic::KeyRead`): `T[K]` where `K` must be one
    /// key, never a value's type.
    read: bool,
    /// The requirement of a write `x[k] = v` (`Intrinsic::KeyWrite`): as `read`, and the
    /// object type `T` is at each instantiation has a field assigned (`Program::assigned_objects`).
    write: bool,
    /// The type of a `...rest` of a type parameter's value (`FnCx::parameter_rest`), an `Omit<T, K>`:
    /// its objects list their keys as the value they are the rest of does.
    rest: bool,
}

/// The forms, and each one's id by where it is written and how.
#[derive(Clone, Default)]
pub(crate) struct Forms {
    pub(crate) forms: Vec<Form>,
    ids: FxHashMap<(usize, Vec<String>, String), u32>,
    /// The requirement of each read or write `x[k]`, by the types of `x` and `k` and where it
    /// is (`crate::inst_sites`).
    pub(crate) reads: FxHashMap<(TyId, TyId, Span), TyId>,
    /// The object types written through a key at some instantiation (`Form::write`).
    pub(crate) written: rustc_hash::FxHashSet<crate::hir::DefId>,
}

impl Forms {
    fn add(&mut self, key: (usize, Vec<String>, String), form: Form) -> u32 {
        let id = self.forms.len() as u32;
        self.forms.push(form);
        self.ids.insert(key, id);
        id
    }

    /// Form `i` as written.
    pub(crate) fn form_ty(&self, i: u32) -> &ast::TypeExpr {
        &self.forms[i as usize].ty
    }

    /// Form `i` as written, and its type parameters.
    pub(crate) fn written(&self, i: u32) -> (&ast::TypeExpr, Vec<String>) {
        let form = &self.forms[i as usize];
        (&form.ty, form.params.clone())
    }

    /// Is form `i` the type of a `...rest` of a type parameter's value?
    pub(crate) fn is_rest(&self, i: u32) -> bool {
        self.forms[i as usize].rest
    }

    /// Form `i` as written with `args`, each as it is shown, in place of its parameters.
    pub(crate) fn shown(&self, i: u32, args: &[String]) -> String {
        let form = &self.forms[i as usize];
        let slots: Vec<String> = (0..args.len()).map(super::shown::slot).collect();
        let text = type_text(&form.with(slots.iter().map(|a| Some(a.as_str()))));
        super::shown::fill(&text, &bound_in(&form.ty), args)
    }
}

impl Form {
    /// The form with the type `args` names in place of each parameter (`None`: with that as it is).
    fn with<'a>(&self, args: impl Iterator<Item = Option<&'a str>>) -> ast::TypeExpr {
        let named = |name: &str| {
            let span = self.ty.span;
            let name = name.to_string();
            let path = vec![ast::Ident { name, span }];
            let args = vec![];
            let kind = ast::TypeExprKind::Named { path, args };
            ast::TypeExpr { kind, span }
        };
        let map: Vec<(String, ast::TypeExpr)> = (self.params.iter().zip(args))
            .filter_map(|(p, a)| Some((p.clone(), named(a?))))
            .collect();
        crate::generic_arrows::subst_names(&self.ty, &map)
    }
}

impl Ctx<'_> {
    /// Is `t` a deferred `keyof X`, written in place or as an alias (`type Key<M> = keyof M`)?
    pub(crate) fn is_keyof_form(&self, t: TyId) -> bool {
        let form = match self.ty.kind(t) {
            TyKind::Op(TyOp::Inline(i), _) => self.type_level.inline.form_ty(*i),
            TyKind::Op(TyOp::Alias(a), _) => &self.aliases[*a as usize].decl.ty,
            _ => return false,
        };
        matches!(form.kind, ast::TypeExprKind::KeyOf(_))
    }

    /// Is `t` a deferred conditional type each of whose branches is `null`, `undefined` or `void`
    /// (`type Asked<T> = [T] extends [string] ? null : undefined`)? Whatever `T` is, no object is a
    /// value of it.
    pub(crate) fn only_nothings(&self, t: TyId) -> bool {
        fn nothing(t: &ast::TypeExpr) -> bool {
            use ast::TypeExprKind as T;
            match &t.kind {
                T::Conditional(c) => nothing(&c.then) && nothing(&c.else_),
                T::Null | T::Undefined | T::Void => true,
                _ => false,
            }
        }
        match self.ty.kind(t) {
            TyKind::Op(TyOp::Inline(i), _) => nothing(self.type_level.inline.form_ty(*i)),
            TyKind::Op(TyOp::Alias(a), _) => nothing(&self.aliases[*a as usize].decl.ty),
            _ => false,
        }
    }

    /// A deferred type as written: `PropsAccessor<TProps>` (`names`: as for `display_in`).
    pub(crate) fn display_op(&self, o: TyOp, args: &[TyId], names: &[String]) -> String {
        if let TyOp::ErrSite(_) = o {
            return "never".to_string(); // As written: it throws nothing (`throws::vars`).
        }
        let part = |k: u32| args.get(k as usize).map(|p| self.ty.kind(*p));
        let args: Vec<String> = args.iter().map(|t| self.display_in(*t, names)).collect();
        if let TyOp::TupleRest(k) = o {
            let array = matches!(part(k), Some(TyKind::Array(_)));
            return crate::tuple_rest::shown(&args, k, array);
        }
        let TyOp::Alias(a) = o else {
            if let TyOp::Inline(i) = o {
                return self.type_level.inline.shown(i, &args);
            }
            return args.join(crate::generic_spread::op_sep(o));
        };
        format!(
            "{}<{}>",
            self.aliases[a as usize].decl.name.name,
            args.join(", ")
        )
    }

    /// A digest of deferred form `o` as it is written and where: the number of an alias or a form
    /// depends on what the program loaded before it. `None` for an operator that has none.
    pub(crate) fn op_written(&self, o: TyOp) -> Option<u128> {
        let text = match o {
            // One declared in two modules is one form where its body says all of it
            // ([`Self::canonical_alias`]): it has no module and no letters of its own.
            TyOp::Alias(a) => match self.closed_shape(a) {
                Some((n, body)) => format!("closed {n} {body}"),
                None => {
                    let info = &self.aliases[a as usize];
                    let own: Vec<&str> = (info.decl.generics.iter())
                        .map(|g| g.name.name.as_str())
                        .collect();
                    let module = self.qualify(info.module, "");
                    let body = shape_key(&info.decl.ty);
                    let bodies = self.declared_in_bodies(info.module, &info.decl.ty, &own);
                    format!("{module:?} {:?} {own:?} {body}{bodies}", info.outer)
                }
            },
            TyOp::Inline(i) => {
                let f = &self.type_level.inline.forms[i as usize];
                let this = f.this_ty.map(|t| self.canon_digest(t));
                if let (false, Some((module, form))) =
                    (f.read, self.known_by_position(f.module, &f.ty, &f.params))
                {
                    let module = match module {
                        ANY_MODULE => String::new(),
                        m => self.qualify(m, ""),
                    };
                    return Some(crate::canon_key::fnv128(&format!(
                        "by position {module:?} {}",
                        form.text
                    )));
                }
                let module = self.qualify(f.module, "");
                let own: Vec<&str> = f.params.iter().map(String::as_str).collect();
                let bodies = self.declared_in_bodies(f.module, &f.ty, &own);
                let body = shape_key(&f.ty);
                let (params, read, write) = (&f.params, f.read, f.write);
                format!("in {module:?} {params:?} {this:?} {read} {write} {body}{bodies}")
            }
            _ => return None,
        };
        Some(crate::canon_key::fnv128(&text))
    }

    /// The alias a deferred application of alias `a` is known by: two aliases with as many
    /// parameters and one body, by position, naming only those and built-in types are one type
    /// while deferred (a helper type declared in two modules), as TypeScript relates generic
    /// mapped and conditional types by what they are, not by their alias.
    pub(crate) fn canonical_alias(&mut self, a: u32) -> u32 {
        if let Some(&c) = self.type_level.alias_canon.get(&a) {
            return c;
        }
        let c = match self.closed_shape(a) {
            Some(key) => *self.type_level.alias_shapes.entry(key).or_insert(a),
            None => a,
        };
        self.type_level.alias_canon.insert(a, c);
        c
    }

    /// How many parameters alias `a` has, and its body with them by position, where it names only
    /// those and built-in types: `type A<T>` and `type B<U>` with one body are one.
    fn closed_shape(&self, a: u32) -> Option<(usize, String)> {
        let info = &self.aliases[a as usize];
        let decl = info.decl;
        if !info.outer.is_empty() {
            return None;
        }
        let params: Vec<&str> = decl.generics.iter().map(|g| g.name.name.as_str()).collect();
        let body = Positional::of(&decl.ty, &params, Numbers::Declared)?;
        body.closed.then_some((params.len(), body.text))
    }

    /// How form `t` is known, written in module `module` with the type parameters `params`: by position,
    /// in whatever module where it names nothing of its own, with the parameters it names.
    fn known_by_position(
        &self,
        module: usize,
        t: &ast::TypeExpr,
        params: &[String],
    ) -> Option<(usize, Positional)> {
        let params: Vec<&str> = params.iter().map(String::as_str).collect();
        let mut form = Positional::of(t, &params, Numbers::Named)?;
        let module = if form.closed { ANY_MODULE } else { module };
        if !form.closed {
            form.text
                .push_str(&self.declared_in_bodies(module, t, &params));
        }
        Some((module, form))
    }

    /// The full names of the types declared in function bodies that form `t` names, written in `module`
    /// with the type parameters `params`: two functions may each declare a `Row`, so its name says no
    /// more than which text it is.
    fn declared_in_bodies(&self, module: usize, t: &ast::TypeExpr, params: &[&str]) -> String {
        if !self.nested.iter().any(|n| n.module == module) {
            return String::new();
        }
        let mut found = String::new();
        let mut look = |t: &ast::TypeExpr| {
            let ast::TypeExprKind::Named { path, .. } = &t.kind else {
                return;
            };
            let [one] = &path[..] else { return };
            if params.contains(&one.name.as_str()) {
                return;
            }
            if let Some(q) = self.nested_type_name(module, &one.name, t.span) {
                found.push_str(" where ");
                found.push_str(q);
            }
        };
        each_type(t, &mut look);
        found
    }

    /// Does `t` hold a deferred type (`TyKind::Op`)?
    pub(crate) fn mentions_op(&self, t: TyId) -> bool {
        if !self.ty.table.may_mention(t, Mentions::OP) {
            return false;
        }
        let mut found = false;
        self.ty
            .visit(t, &mut |k| found |= matches!(k, TyKind::Op(..)));
        found
    }

    /// Does `t` hold a type that other types decide (a `TyKind::Op` other than an error-set
    /// variable, which no type argument fixes)? A check with error-set variables orders a call's
    /// arguments by it as one without them does (`arg_order`).
    pub(crate) fn mentions_deferred(&self, t: TyId) -> bool {
        if !self.ty.table.may_mention(t, Mentions::OP) {
            return false;
        }
        let mut found = false;
        self.ty.visit(t, &mut |k| {
            found |= matches!(k, TyKind::Op(op, _) if !matches!(op, TyOp::ErrSite(_)))
        });
        found
    }

    /// Can a form written in `env` be deferred: in a generic definition, outside an alias and
    /// any form being evaluated?
    pub(crate) fn inline_deferrable(&self, env: &TyEnv) -> bool {
        self.type_level.deferring == 0
            && !self.checking_unused_aliases
            && !env.params.is_empty()
            && env.args.is_empty()
            && env.locals.is_empty()
            && env.unknowns.is_empty()
    }

    /// The form `t`, resolved by `resolve` in `env` (see [`Self::inline_deferrable`]); the
    /// deferred `TyOp::Inline` when it needs a type parameter of `env`.
    pub(crate) fn resolve_inline(
        &mut self,
        t: &ast::TypeExpr,
        env: &TyEnv,
        resolve: impl FnOnce(&mut Self) -> TyId,
    ) -> TyId {
        self.type_level.deferring += 1;
        let outer_stuck = std::mem::replace(&mut self.type_level.stuck, false);
        let reported = self.diags.len();
        let r = resolve(self);
        let stuck = std::mem::replace(&mut self.type_level.stuck, outer_stuck);
        self.type_level.deferring -= 1;
        if !stuck {
            return r;
        }
        // Evaluated again, and reported, once the arguments are known.
        self.diags.truncate(reported);
        self.inline_op(t, env, None)
    }

    /// Parameter type `t` of a callable alias's call signature, resolved in the alias's `env`
    /// (`Ctx::alias_body`): when it needs an argument that is still a type parameter, the form
    /// deferred on its own (`TyOp::Inline` over the alias's parameters).
    pub(crate) fn resolve_param_form(&mut self, t: &ast::TypeExpr, env: &TyEnv) -> TyId {
        let outer_stuck = std::mem::replace(&mut self.type_level.stuck, false);
        let reported = self.diags.len();
        let r = self.resolve_type(t, env);
        let stuck = std::mem::replace(&mut self.type_level.stuck, outer_stuck);
        if !stuck {
            return r;
        }
        self.diags.truncate(reported);
        self.inline_op(t, env, None)
    }

    /// The requirement that the read (or `write`) `x[k]` of the form `t` (`T[K]`) names one
    /// key at every instantiation (`Form::read`), written at `span`.
    pub(crate) fn key_read_requirement(
        &mut self,
        t: &ast::TypeExpr,
        env: &TyEnv,
        write: bool,
        span: Span,
    ) -> TyId {
        let op = self.inline_op(t, env, Some(write));
        self.type_level.op_sites.insert(op, span);
        op
    }

    /// Form `f` at `args`, type parameters of the definition whose are `params`, as written there. `None`
    /// where it can't be: at another type.
    pub(crate) fn inline_form_in(
        &self,
        f: u32,
        args: &[TyId],
        params: &[String],
    ) -> Option<ast::TypeExpr> {
        let form = &self.type_level.inline.forms[f as usize];
        let at = args.iter().map(|a| match self.ty.kind(*a) {
            TyKind::Param(i) => params.get(*i as usize).map(String::as_str),
            _ => None,
        });
        let written = form.with(at);
        let own: Vec<&str> = form.params.iter().map(String::as_str).collect();
        let here: Vec<&str> = params.iter().map(String::as_str).collect();
        // (Not where a name the form binds would take the place of one.)
        let text = |t, params: &[&str]| Some(Positional::of(t, params, Numbers::Named)?.text);
        (text(&written, &here) == text(&form.ty, &own)).then_some(written)
    }

    /// The deferred form `t` of `env` (a read's requirement when `access` is, a write's when
    /// it is `Some(true)`).
    fn inline_op(&mut self, t: &ast::TypeExpr, env: &TyEnv, access: Option<bool>) -> TyId {
        // The parameters the form names; the others are `void`, so the form is known as soon
        // as the ones it needs are (`K extends keyof T` once `T` is inferred).
        let mut named = vec![];
        names_in(t, &mut named);
        // An alias declared in the body names them unseen (`AliasInfo::outer`).
        let all = named.contains(&"*")
            || (self.aliases.iter())
                .any(|a| !a.outer.is_empty() && named.contains(&a.decl.name.name.as_str()));
        // By its place, if nothing but its own text says what it is.
        let by_position = match access.is_none() && !all {
            true => self.known_by_position(env.module, t, &env.params),
            false => None,
        };
        if let Some((module, form)) = by_position {
            let key = (module, vec![], form.text);
            let id = match self.type_level.inline.ids.get(&key) {
                Some(&id) => id,
                None => {
                    let params = form.named.iter().map(|&i| env.params[i].clone()).collect();
                    let new = Form {
                        module: env.module,
                        params,
                        this_ty: None,
                        ty: t.clone(),
                        read: false,
                        write: false,
                        rest: false,
                    };
                    self.type_level.inline.add(key, new)
                }
            };
            let args = (form.named.iter()).map(|&i| self.ty.param(i as u32));
            let args = args.collect();
            let op = self.ty.intern(TyKind::Op(TyOp::Inline(id), args));
            self.type_level.op_sites.entry(op).or_insert(t.span);
            return op;
        }
        let needs = |p: &String| all || named.contains(&p.as_str());
        // Without the parameters after the last one it names: `keyof M` in a class and in the
        // signature of its method `on<K extends keyof M>` are one form.
        let count = match access {
            Some(_) => env.params.len(),
            None => env.params.iter().rposition(needs).map_or(0, |i| i + 1),
        };
        let params = &env.params[..count];
        // A read's requirement is its own (reported where the read is); other forms written
        // alike in one definition are one type.
        let (read, write) = (access.is_some(), access == Some(true));
        let site = access.map(|w| (w, t.span));
        let here: Vec<&str> = params.iter().map(String::as_str).collect();
        let key = (
            env.module,
            params.to_vec(),
            format!(
                "{site:?}{}{}",
                shape_key(t),
                self.declared_in_bodies(env.module, t, &here)
            ),
        );
        let id = match self.type_level.inline.ids.get(&key) {
            Some(&id) => id,
            None => {
                let new = Form {
                    module: env.module,
                    params: params.to_vec(),
                    this_ty: env.this_ty,
                    ty: t.clone(),
                    read,
                    write,
                    rest: false,
                };
                self.type_level.inline.add(key, new)
            }
        };
        let args = (params.iter().enumerate())
            .map(|(i, p)| match needs(p) {
                true => self.ty.param(i as u32),
                false => self.ty.unit,
            })
            .collect();
        let op = self.ty.intern(TyKind::Op(TyOp::Inline(id), args));
        self.type_level.op_sites.entry(op).or_insert(t.span);
        op
    }

    /// Form `i` at the known type arguments `args`, used at `span`.
    pub(crate) fn reduce_inline(&mut self, i: u32, args: Vec<TyId>, span: Span) -> TyId {
        let f = &self.type_level.inline.forms[i as usize];
        let ty = f.ty.clone();
        let (read, write, this_ty) = (f.read, f.write, f.this_ty);
        let mut env = TyEnv::new(f.module, &f.params);
        env.this_ty = this_ty.map(|t| self.subst(t, &args));
        env.args = args.clone();
        let outermost = self.type_level.alias_site.is_none();
        if outermost {
            self.type_level.alias_site = Some(span);
        }
        let mut body = self.resolve_type(&ty, &env);
        if read && !self.ty.has_error(body) {
            body = self.one_key(&ty, &env, body, span);
        }
        if let (true, ast::TypeExprKind::Indexed { object, .. }) = (write, &ty.kind) {
            let o = self.resolve_type(object, &env);
            let o = self.subst(o, &args);
            if let TyKind::Adt(d, _) = *self.ty.kind(o) {
                self.type_level.inline.written.insert(d);
            }
        }
        if outermost {
            self.type_level.alias_site = None;
            self.type_level.mentioned.types.clear();
        }
        let t = self.subst(body, &args);
        let t = self.reduce_known_intersection(t);
        self.note_rest_order(i, &args, t);
        t
    }

    /// Form `i` is the type of a `...rest` of a type parameter's value, from now on.
    pub(crate) fn rest_form(&mut self, i: u32) {
        let form = &mut self.type_level.inline.forms[i as usize];
        if std::mem::replace(&mut form.rest, true) {
            return;
        }
        // Where it was reduced before, as the result of a function that was called.
        let mut reduced = vec![];
        for (&op, &t) in &self.type_level.reduced {
            match self.ty.kind(op) {
                TyKind::Op(TyOp::Inline(k), args) if *k == i => reduced.push((op, args.clone(), t)),
                _ => {}
            }
        }
        reduced.sort_by_key(|r| r.0);
        for (_, args, t) in reduced {
            self.note_rest_order(i, &args, t);
        }
    }

    /// The objects of `t`, which form `i` is at `args`, list their keys as those they are the rest of
    /// do. Noted where the type is made: the code generated for `JSON.stringify` reads it.
    fn note_rest_order(&mut self, i: u32, args: &[TyId], t: TyId) {
        let f = &self.type_level.inline.forms[i as usize];
        let (ast::TypeExprKind::Named { args: of, .. }, true) = (&f.ty.kind, f.rest) else {
            return;
        };
        let Some(whole) = of.first().cloned() else {
            return;
        };
        let mut env = TyEnv::new(f.module, &f.params);
        env.args = args.to_vec();
        let from = self.resolve_type(&whole, &env);
        let from = self.subst(from, args);
        self.note_parts_order(&[from], t);
    }

    /// `body`, the type of a read `x[k]` (form `form`, `T[K]`, at known arguments), when `K` is
    /// one key, or keys whose fields have one type (a switch on the key reads them); else
    /// `Error`, reported at `span`.
    fn one_key(&mut self, form: &ast::TypeExpr, env: &TyEnv, body: TyId, span: Span) -> TyId {
        let ast::TypeExprKind::Indexed { object, key } = &form.kind else {
            return body;
        };
        let k = self.resolve_type(key, env);
        let k = self.subst(k, &env.args);
        let members = self.union_members(k).unwrap_or_else(|| vec![k]);
        if members.len() == 1 {
            return body;
        }
        let o = self.resolve_type(object, env);
        let o = self.subst(o, &env.args);
        // On an `any` (a proxy, say), each key is read through `any` (velt_vir key_any.rs).
        if matches!(self.dynamic(o), Some(crate::any::Dynamic::Any)) {
            return body;
        }
        let fields = self.public_fields(o);
        let mut tys = vec![];
        for m in &members {
            let Some(crate::hir::LitValue::Str(name)) = self.lit_value(*m) else {
                return body;
            };
            match fields.iter().find(|f| f.name == name) {
                Some(f) => tys.push(self.canon(f.ty)),
                None => tys.push(self.ty.error),
            }
        }
        // Keys whose fields have different types: `T[K]` is the union of them, a read is the
        // field the key names as that union, and a write checks the value's member against the
        // field at run time (docs/internals/design/deferred-types.md "Values of deferred types
        // in a generic body").
        if tys.iter().all(|&t| t != self.ty.error) {
            return body;
        }
        let shown = self.display(k);
        self.error(
            velt_common::Diagnostic::error(
                format!("this generic function reads or writes `x[k]` with the key type `{shown}` at this instantiation, which names an optional field; that is not supported yet (#350)"),
                span,
            )
            .with_note("the keys must name required fields (or pass one key, a string literal)"),
        );
        self.ty.error
    }
}

/// The single names `t` mentions (type parameters among them, perhaps shadowed).
pub(crate) fn names_in<'t>(t: &'t ast::TypeExpr, out: &mut Vec<&'t str>) {
    let mut add = |x: &'t ast::TypeExpr| names_in(x, out);
    use ast::TypeExprKind as K;
    match &t.kind {
        K::Named { path, args } => {
            if let [one] = &path[..] {
                out.push(&one.name);
            }
            for a in args {
                names_in(a, out);
            }
        }
        K::Array(e)
        | K::KeyOf(e)
        | K::TupleRest(e)
        | K::TupleOptional(e)
        | K::Construct { ty: e, .. } => add(e),
        K::Tuple { elems: ts, .. } | K::Union(ts) | K::Intersection(ts) => ts.iter().for_each(add),
        K::Indexed { object, key } => {
            add(object);
            add(key);
        }
        K::Function {
            params,
            ret,
            throws,
            ..
        } => {
            params.iter().for_each(&mut add);
            add(ret);
            if let Some(t) = throws {
                add(t);
            }
        }
        K::GenericFunction { ty, .. } => add(ty),
        K::Object(fs) => fs.iter().for_each(|f| names_in(&f.ty, out)),
        K::IndexSig { fields, value, .. } => {
            fields.iter().for_each(|f| names_in(&f.ty, out));
            names_in(value, out);
        }
        K::Conditional(c) => {
            for x in [&c.check, &c.extends, &c.then, &c.else_] {
                names_in(x, out);
            }
        }
        K::Mapped(m) => {
            names_in(&m.source, out);
            names_in(&m.value, out);
            if let Some(n) = &m.name {
                names_in(n, out);
            }
        }
        K::TemplateLiteral { types, .. } => types.iter().for_each(add),
        K::Predicate { ty: Some(t), .. } => add(t),
        // `typeof x`, call signatures: every parameter, to be safe.
        K::Query(_) | K::Callable { .. } => out.push("*"),
        _ => {}
    }
}

/// `t` and each type in it.
fn each_type<'t>(t: &'t ast::TypeExpr, look: &mut impl FnMut(&'t ast::TypeExpr)) {
    use velt_syntax::visit::{walk_type_expr, Visit};
    struct Each<'f, F>(&'f mut F);
    impl<'t, F: FnMut(&'t ast::TypeExpr)> Visit<'t> for Each<'_, F> {
        fn ty(&mut self, t: &'t ast::TypeExpr) {
            (self.0)(t);
        }
    }
    walk_type_expr(t, &mut Each(look));
}

/// The names `t` binds itself: the keys of its mapped types, and `infer X`.
fn bound_in(t: &ast::TypeExpr) -> Vec<&str> {
    let mut out = vec![];
    each_type(t, &mut |t| match &t.kind {
        ast::TypeExprKind::Mapped(m) => out.push(m.param.name.as_str()),
        ast::TypeExprKind::Infer(n) => out.push(n.name.as_str()),
        _ => {}
    });
    out
}

/// `t` as written, without its positions: forms written alike have one key.
fn shape_key(t: &ast::TypeExpr) -> String {
    let full = format!("{:?}", t.kind);
    let mut out = String::with_capacity(full.len());
    let mut rest = full.as_str();
    while let Some(i) = rest.find("Span {") {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        match rest.find('}') {
            Some(j) => rest = &rest[j + 1..],
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// `t` written out for messages (`…` for what it doesn't spell).
pub(crate) fn type_text(t: &ast::TypeExpr) -> String {
    use ast::TypeExprKind as K;
    let list =
        |ts: &[ast::TypeExpr], sep: &str| ts.iter().map(type_text).collect::<Vec<_>>().join(sep);
    match &t.kind {
        K::Named { path, args } => {
            let name: Vec<&str> = path.iter().map(|i| i.name.as_str()).collect();
            match args.is_empty() {
                true => name.join("."),
                false => format!("{}<{}>", name.join("."), list(args, ", ")),
            }
        }
        K::Array(e) => match e.kind {
            K::Infer(_) | K::Union(_) | K::Intersection(_) => format!("({})[]", type_text(e)),
            _ => format!("{}[]", type_text(e)),
        },
        K::Union(ps) => list(ps, " | "),
        K::Intersection(ps) => list(ps, " & "),
        K::Indexed { object, key } => format!("{}[{}]", type_text(object), type_text(key)),
        K::KeyOf(e) => format!("keyof {}", type_text(e)),
        K::Literal(l) => match &l.lit {
            ast::Lit::Str(s) => format!("{s:?}"),
            _ => "…".into(),
        },
        K::Mapped(m) => {
            use ast::MappedModifier as M;
            let modifier = |m: &M, word: &str| match m {
                M::Keep => String::new(),
                M::Add => word.to_string(),
                M::Remove => format!("-{word}"),
            };
            let name = m.name.as_ref();
            format!(
                "{{ {}[{} in {}{}]{}: {} }}",
                modifier(&m.readonly, "readonly "),
                m.param.name,
                type_text(&m.source),
                name.map_or(String::new(), |n| format!(" as {}", type_text(n))),
                modifier(&m.optional, "?"),
                type_text(&m.value)
            )
        }
        K::Infer(id) => format!("infer {}", id.name),
        K::Conditional(c) => format!(
            "{} extends {} ? {} : {}",
            type_text(&c.check),
            type_text(&c.extends),
            type_text(&c.then),
            type_text(&c.else_)
        ),
        K::Null => "null".into(),
        K::Undefined => "undefined".into(),
        _ => "…".into(),
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Forms {
        forms, ids, reads, written,
    }
    Form {
        module, params, this_ty, ty, read, write, rest,
    }
}
